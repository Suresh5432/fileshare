//! Meeting phones, computers and browsers through the server (ADR 0014), as the website's
//! `apps/web-link/src/lib/nearby.js` does and with the same messages. The server introduces
//! the devices and passes on messages it cannot read. Browsers send files straight to each
//! other with WebRTC, which the apps do not have; a browser that hears so sends a one-time
//! encrypted link instead, and that is the only way the apps send here. Two apps on the
//! same Wi-Fi find each other without the server and are faster that way
//! (`SharelyClient::discover_peers`).

use super::*;
use crate::login::unhex;
use crypto::Cipher;
use crypto::meeting::{self, MeetingKeys};
use serde::Deserialize;
use serde_json::{Value, json};
use std::sync::Condvar;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::mpsc;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

/// The browsers' chunk size; they refuse another.
const CHUNK: u32 = 1024 * 1024;
/// Chunks under way at once.
const WIDTH: u32 = 4;
const OFFER_TIME: Duration = Duration::from_secs(120);
const MOST_OFFERS: usize = 5;
/// So many can be brought into a connection by one message.
const MOST_LINKED: usize = 50;
/// Someone connected who is out of sight this long has left.
const GRACE: Duration = Duration::from_secs(20);
/// How long to look for a connection by its ID.
const JOIN_TIME: Duration = Duration::from_secs(15);
const TICK: Duration = Duration::from_millis(500);
/// Files kept on the list.
const MOST_FILES: usize = 200;
const LETTERS: &[u8; 32] = b"ABCDEFGHJKLMNPQRSTUVWXYZ23456789";

/// Who finds this device through the server.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum NearbyVisibility {
    Everyone,
    Contacts,
    Friends,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum NearbyStatus {
    Joining,
    On,
    /// The server is out of reach. It is tried again.
    Lost,
    Off,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum NearbyKind {
    /// Another device of this account.
    Own,
    Contact,
    Stranger,
}

/// How far a connection with someone is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum NearbyLink {
    None,
    /// This device asked them.
    Asked,
    /// They ask this device.
    Asks,
    /// Files go both ways without asking each time.
    Connected,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct NearbyPeer {
    pub id: String,
    pub name: String,
    /// What it runs on, when the name does not say so.
    pub device: Option<String>,
    pub avatar: Option<u16>,
    pub kind: NearbyKind,
    /// The account it is signed in to, which it cannot make up.
    pub username: Option<String>,
    pub is_friend: bool,
    /// Whether it came by the code of this device, or this one by its code.
    pub by_code: bool,
    pub link: NearbyLink,
}

/// A file someone wants to send, for the user to take or not.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct NearbyOffer {
    pub id: String,
    pub peer_id: String,
    pub from: String,
    pub file_name: String,
    pub size_bytes: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum NearbyFileStatus {
    /// The other side has not answered yet, or is getting ready.
    Waiting,
    Moving,
    Done,
    Failed,
    Cancelled,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct NearbyFile {
    pub id: String,
    pub sent: bool,
    pub peer_id: String,
    pub who: String,
    pub avatar: Option<u16>,
    pub file_name: String,
    pub size_bytes: u64,
    pub done_bytes: u64,
    pub bytes_per_second: u64,
    pub status: NearbyFileStatus,
    /// Held back on this device; see `set_paused`.
    pub paused: bool,
    pub error: Option<String>,
    /// Where it is on this device.
    pub path: String,
    /// Unix seconds.
    pub at: u64,
    /// Whether it went between people who are connected.
    pub in_connection: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct NearbyState {
    /// Changes with everything else here. For `next_state`.
    pub version: u64,
    pub status: NearbyStatus,
    /// What others see this device as.
    pub me: String,
    /// Whether the server can tell who is on the same network.
    pub sees_network: bool,
    /// Whoever types or scans it finds this device from anywhere.
    pub code: Option<String>,
    /// The code as a web address, for a QR code.
    pub code_url: Option<String>,
    /// The ID of the connection this device is in.
    pub connection: Option<String>,
    pub connection_url: Option<String>,
    /// Whether a connection is being joined.
    pub joining: bool,
    pub peers: Vec<NearbyPeer>,
    pub offers: Vec<NearbyOffer>,
    /// Newest first.
    pub files: Vec<NearbyFile>,
    /// The last thing to tell the user, and its number, by which a new one is known.
    pub word: String,
    pub word_number: u64,
    pub word_is_error: bool,
}

/// What a code, typed or scanned, leads to.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum NearbyCode {
    /// Someone who receives.
    Room {
        code: String,
    },
    Connection {
        id: String,
    },
}

/// Read a code as typed, or the web address in a QR code. `None` if it is neither.
#[uniffi::export]
pub fn read_nearby_code(text: String) -> Option<NearbyCode> {
    let typed = match text.rsplit_once('#') {
        Some((before, code)) if before.trim_end_matches('/').ends_with("/l/nearby") => code,
        Some(_) => return None,
        None => &text,
    };
    let code: String = typed
        .to_uppercase()
        .chars()
        .filter(|one| !one.is_whitespace() && *one != '-')
        .collect();
    if !code.bytes().all(|one| LETTERS.contains(&one)) {
        return None;
    }
    match code.len() {
        6 => Some(NearbyCode::Room { code }),
        10 => Some(NearbyCode::Connection { id: code }),
        _ => None,
    }
}

/// A new code to receive with.
#[uniffi::export]
pub fn new_nearby_code() -> String {
    letters(6)
}

fn letters(count: usize) -> String {
    crypto::random_key()[..count]
        .iter()
        .map(|byte| char::from(LETTERS[usize::from(byte % 32)]))
        .collect()
}

fn connection_id(text: &str) -> Option<String> {
    match read_nearby_code(text.into())? {
        NearbyCode::Connection { id } => Some(id),
        NearbyCode::Room { .. } => None,
    }
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |time| time.as_secs())
}

// --- What the server says -------------------------------------------------------------

#[derive(Deserialize)]
struct Arrived {
    peer_id: String,
    token: String,
    network: bool,
}

#[derive(Debug, Clone, Deserialize)]
struct Seen {
    peer_id: String,
    name: String,
    public_key: String,
    device_id: Option<String>,
    username: Option<String>,
    avatar: Option<i16>,
    friend: Option<String>,
    by_code: bool,
}

#[derive(Deserialize)]
struct Letter {
    id: i64,
    from: String,
    body: String,
}

#[derive(Deserialize)]
struct News {
    version: String,
    peers: Vec<Seen>,
    messages: Vec<Letter>,
}

#[derive(Deserialize)]
struct NewLink {
    link_id: String,
    /// Only for one made without an account.
    token: Option<String>,
}

// --- State ----------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Link {
    None,
    Asked(Instant),
    /// They ask, and are connected with so many others.
    Asks(u64),
    /// Asked to be let into the connection they are in.
    Joins,
    Connected,
}

#[derive(Debug, Clone)]
struct Peer {
    shown: NearbyPeer,
    key: String,
    /// The device, once it is known to be one of the account's or a contact's.
    device: Option<[u8; 16]>,
    link: Link,
}

struct Offer {
    shown: NearbyOffer,
    job: mpsc::Receiver<Value>,
}

/// A file as the sender describes it.
#[derive(Clone)]
struct Described {
    key: Zeroizing<crypto::KeyBytes>,
    name: String,
}

struct Place {
    id: String,
    token: String,
    keys: MeetingKeys,
    shared: HashMap<String, Zeroizing<crypto::KeyBytes>>,
}

struct Joining {
    id: String,
    /// Who this device was in it, when it comes back.
    was: Option<String>,
    until: Instant,
    asked: HashSet<String>,
}

#[derive(Default)]
struct State {
    status: Option<NearbyStatus>,
    me: String,
    username: Option<String>,
    sees_network: bool,
    code: Option<String>,
    connection: Option<String>,
    place: Option<Place>,
    peers: Vec<Peer>,
    latest: Vec<Seen>,
    offers: Vec<Offer>,
    files: Vec<NearbyFile>,
    jobs: HashMap<String, (String, mpsc::Sender<Value>)>,
    joining: Option<Joining>,
    /// When to take no more answers from those who were asked to let this device in.
    stop_asking: Option<Instant>,
    /// Who left the connection, and is not brought back by someone who has not heard yet.
    parted: HashSet<String>,
    /// Pages that were reloaded, whose places outlive them for a moment.
    ghosts: HashSet<String>,
    /// Who was introduced before they appeared here.
    expected: HashSet<String>,
    missing: HashMap<String, Instant>,
    word: (String, u64, bool),
    /// How long files that move were held back, and since when they are now.
    pauses: HashMap<String, (Duration, Option<Instant>)>,
    version: u64,
    closed: bool,
}

/// What the state wants done with the server, in order.
enum Errand {
    Tell {
        to: String,
        message: Value,
    },
    /// Go where the connection meets, or back to this device's own room.
    Move,
}

struct Inner {
    client: Arc<SharelyClient>,
    server: Arc<sharely_net::ServerClient>,
    visibility: NearbyVisibility,
    folder: PathBuf,
    state: Mutex<State>,
    changed: Condvar,
    errands: mpsc::Sender<Errand>,
}

impl State {
    fn say(&mut self, text: impl Into<String>, is_error: bool) {
        self.word = (text.into(), self.word.1 + 1, is_error);
    }

    fn peer(&self, id: &str) -> Option<&Peer> {
        self.peers.iter().find(|peer| peer.shown.id == id)
    }

    fn set_link(&mut self, id: &str, link: Link) {
        if let Some(peer) = self.peers.iter_mut().find(|peer| peer.shown.id == id) {
            peer.link = link;
            peer.shown.link = match link {
                Link::None | Link::Joins => NearbyLink::None,
                Link::Asked(_) => NearbyLink::Asked,
                Link::Asks(_) => NearbyLink::Asks,
                Link::Connected => NearbyLink::Connected,
            };
        }
    }

    fn linked(&self) -> Vec<String> {
        self.peers
            .iter()
            .filter(|peer| peer.link == Link::Connected)
            .map(|peer| peer.shown.id.clone())
            .collect()
    }

    fn name(&self, id: &str) -> String {
        self.peer(id)
            .map_or_else(|| "A device".into(), |peer| peer.shown.name.clone())
    }

    fn connected(&mut self, id: &str, joined: bool) {
        // Another connection starts with an empty list of files.
        if self.linked().is_empty() {
            self.files.retain(|file| {
                !file.in_connection
                    || matches!(
                        file.status,
                        NearbyFileStatus::Waiting | NearbyFileStatus::Moving
                    )
            });
            self.parted.clear();
        }
        self.parted.remove(id);
        self.expected.remove(id);
        self.set_link(id, Link::Connected);
        let name = self.name(id);
        self.say(
            if joined {
                format!("{name} joined the connection.")
            } else {
                format!("You and {name} are connected. You can both send files now.")
            },
            false,
        );
    }

    /// Everyone connected with this device is connected with each other: tell them who is.
    /// `fresh` just joined, perhaps again after leaving.
    fn introduce(&self, fresh: Option<&str>) -> Vec<Errand> {
        let all = self.linked();
        all.iter()
            .map(|to| Errand::Tell {
                to: to.clone(),
                message: json!({
                    "t": "circle",
                    "connection": self.connection,
                    "fresh": fresh,
                    "ids": all.iter().filter(|id| *id != to).collect::<Vec<_>>(),
                }),
            })
            .collect()
    }

    /// Take an ID the others have. Of two the smaller one stays. True if it is new here.
    fn adopt(&mut self, id: Option<String>, errands: &mut Vec<Errand>) -> bool {
        let Some(id) = id else { return false };
        if self.connection.as_ref().is_some_and(|mine| *mine <= id) {
            return false;
        }
        self.connection = Some(id);
        errands.push(Errand::Move);
        true
    }

    /// The last one left alone has no connection any more.
    fn end_if_alone(&mut self, errands: &mut Vec<Errand>) {
        if self.connection.is_some() && self.linked().is_empty() {
            self.connection = None;
            errands.push(Errand::Move);
        }
    }

    fn stop_asking(&mut self) {
        self.stop_asking = None;
        let asked: Vec<String> = self
            .peers
            .iter()
            .filter(|peer| peer.link == Link::Joins)
            .map(|peer| peer.shown.id.clone())
            .collect();
        for id in asked {
            self.set_link(&id, Link::None);
        }
    }

    /// Ask whoever is in the room of the connection being joined.
    fn greet(&mut self, errands: &mut Vec<Errand>) {
        let Some(joining) = &mut self.joining else {
            return;
        };
        let message = json!({ "t": "join", "id": joining.id, "was": joining.was });
        let near: Vec<String> = self
            .peers
            .iter()
            .filter(|peer| peer.shown.by_code && peer.link == Link::None)
            .map(|peer| peer.shown.id.clone())
            .filter(|id| joining.asked.insert(id.clone()))
            .collect();
        for id in near {
            self.set_link(&id, Link::Joins);
            errands.push(Errand::Tell {
                to: id,
                message: message.clone(),
            });
        }
    }

    fn enter(&mut self, id: String, was: Option<String>, errands: &mut Vec<Errand>) {
        self.stop_asking();
        self.joining = Some(Joining {
            id,
            was,
            until: Instant::now() + JOIN_TIME,
            asked: HashSet::new(),
        });
        errands.push(Errand::Move);
        self.greet(errands);
    }

    /// The first answer is enough to be in, but everyone else answers too.
    fn joined(&mut self) {
        if self.joining.take().is_some() {
            self.stop_asking = Some(Instant::now() + JOIN_TIME);
        }
    }

    /// What the other side says about a connection.
    fn hear_link(&mut self, from: &str, message: &Value, errands: &mut Vec<Errand>) {
        let Some(link) = self.peer(from).map(|peer| peer.link) else {
            return;
        };
        let text = |name: &str| message[name].as_str().map(str::to_owned);
        let theirs = text("connection").and_then(|id| connection_id(&id));
        let tell = |message: Value| Errand::Tell {
            to: from.into(),
            message,
        };
        match message["t"].as_str() {
            Some("circle") => {
                // Only whoever this device agreed to connect with can bring others.
                let Some(ids) = message["ids"]
                    .as_array()
                    .filter(|_| link == Link::Connected)
                else {
                    return;
                };
                if let Some(fresh) = text("fresh") {
                    self.parted.remove(&fresh);
                }
                let me = self.place.as_ref().map(|place| place.id.clone());
                let mut more = false;
                for id in ids.iter().filter_map(Value::as_str).take(MOST_LINKED) {
                    if me.as_deref() == Some(id)
                        || self.parted.contains(id)
                        || self.ghosts.contains(id)
                    {
                        continue;
                    }
                    match self.peer(id).map(|peer| peer.link) {
                        None => {
                            self.expected.insert(id.into());
                        }
                        Some(Link::Connected) => {}
                        Some(_) => {
                            self.connected(id, true);
                            more = true;
                        }
                    }
                }
                if self.adopt(theirs, errands) || more {
                    errands.extend(self.introduce(None));
                }
            }
            Some("join") => {
                // Whoever has the ID was given it by someone in the connection.
                let id = text("id").filter(|id| {
                    self.connection.as_ref() == Some(id)
                        || self.joining.as_ref().is_some_and(|mine| mine.id == *id)
                });
                let Some(id) = id else {
                    errands.push(tell(json!({ "t": "apart" })));
                    return;
                };
                errands.push(tell(json!({ "t": "connected", "connection": id })));
                let old = text("was").filter(|was| self.linked().contains(was));
                if let Some(was) = old {
                    // The same person after a reload, so nobody joined or left.
                    self.set_link(from, Link::Connected);
                    self.peers.retain(|peer| peer.shown.id != was);
                    self.ghosts.insert(was);
                } else if link != Link::Connected {
                    self.connected(from, true);
                }
                let here = self.joining.as_ref().is_some_and(|mine| mine.id == id);
                self.adopt(Some(id), errands);
                if here {
                    self.joined();
                }
                errands.extend(self.introduce(Some(from)));
            }
            Some("connect") => match link {
                Link::Asked(_) => {
                    let id = self.connection.clone().unwrap_or_else(|| letters(10));
                    errands.push(tell(json!({ "t": "connected", "connection": id })));
                    self.connected(from, false);
                    self.adopt(Some(id), errands);
                    errands.extend(self.introduce(Some(from)));
                }
                Link::None => {
                    self.set_link(from, Link::Asks(message["others"].as_u64().unwrap_or(0)));
                    let name = self.name(from);
                    self.say(format!("{name} wants to connect with you."), false);
                }
                _ => {}
            },
            Some("connected") => {
                // Only an answer to what was asked from here.
                if !matches!(link, Link::Asked(_) | Link::Joins) {
                    return;
                }
                self.connected(from, false);
                let id = theirs.or_else(|| self.connection.is_none().then(|| letters(10)));
                self.adopt(id, errands);
                self.joined();
                errands.extend(self.introduce(Some(from)));
            }
            _ => {
                self.set_link(from, Link::None);
                let name = self.name(from);
                match link {
                    Link::Connected => {
                        self.parted.insert(from.into());
                        self.say(format!("{name} left the connection."), false);
                    }
                    Link::Asked(_) => {
                        self.say(format!("{name} did not accept the connection."), true);
                    }
                    _ => {}
                }
                self.end_if_alone(errands);
            }
        }
    }

    /// End a connection, decline one, or take back having asked.
    fn part_from(&mut self, id: &str, errands: &mut Vec<Errand>) {
        if self.peer(id).is_none_or(|peer| peer.link == Link::None) {
            return;
        }
        self.set_link(id, Link::None);
        self.parted.insert(id.into());
        errands.push(Errand::Tell {
            to: id.into(),
            message: json!({ "t": "apart" }),
        });
        self.end_if_alone(errands);
    }

    fn change(&mut self, id: &str, change: impl FnOnce(&mut NearbyFile)) {
        if let Some(file) = self.files.iter_mut().find(|file| file.id == id) {
            change(file);
        }
    }

    fn list(&mut self, file: NearbyFile, again: Option<&str>) {
        // Another try takes the place of the one that failed.
        self.files.retain(|old| Some(old.id.as_str()) != again);
        self.files.insert(0, file);
        self.files.truncate(MOST_FILES);
    }
}

/// Why a transfer ended.
enum Ended {
    Cancelled(String),
    Failed(SharelyError),
}

impl From<SharelyError> for Ended {
    fn from(error: SharelyError) -> Self {
        Self::Failed(error)
    }
}

fn failed(text: impl Into<String>) -> Ended {
    Ended::Failed(SharelyError::Operation(text.into()))
}

/// Stops the transfer when the user, or the other side, wants it to.
struct Job<'a> {
    inner: &'a Inner,
    id: String,
    peer: String,
    name: String,
    heard: mpsc::Receiver<Value>,
    kept: std::cell::RefCell<Vec<Value>>,
}

impl Job<'_> {
    fn tell(&self, mut message: Value) -> Result<(), SharelyError> {
        message["id"] = json!(self.id);
        self.inner.post(&self.peer, &message)
    }

    /// Hear what came meanwhile, for at most `wait`.
    fn listen(&self, wait: Duration) -> Result<(), Ended> {
        let mut next = match self.heard.recv_timeout(wait) {
            Ok(message) => Some(message),
            Err(mpsc::RecvTimeoutError::Timeout) => None,
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                return Err(failed("You left Nearby."));
            }
        };
        while let Some(message) = next {
            match (message["t"].as_str(), message["why"].as_str()) {
                (Some("stop"), Some("here")) => {
                    return Err(Ended::Cancelled("Cancelled.".into()));
                }
                (Some("stop"), Some("cancelled")) => {
                    return Err(Ended::Cancelled(format!(
                        "{} cancelled the transfer.",
                        self.name
                    )));
                }
                (Some("stop"), _) => {
                    return Err(failed(format!("The transfer failed on {}.", self.name)));
                }
                _ => self.kept.borrow_mut().push(message),
            }
            next = self.heard.try_recv().ok();
        }
        Ok(())
    }

    fn next(&self, types: &[&str], until: Option<Instant>) -> Result<Value, Ended> {
        loop {
            let mut kept = self.kept.borrow_mut();
            let at = kept
                .iter()
                .position(|one| one["t"].as_str().is_some_and(|t| types.contains(&t)));
            if let Some(at) = at {
                return Ok(kept.remove(at));
            }
            drop(kept);
            self.listen(TICK)?;
            let state = self.inner.state.lock().map_err(operation_error)?;
            if state.closed {
                return Err(failed("You left Nearby."));
            }
            if state.place.is_some() && state.peer(&self.peer).is_none() {
                return Err(failed(format!("{} left.", self.name)));
            }
            if until.is_some_and(|until| Instant::now() > until) {
                return Err(failed(format!("{} did not answer.", self.name)));
            }
        }
    }
}

/// Counts what is through, a few times a second.
struct Counter<'a> {
    inner: &'a Inner,
    id: &'a str,
    done: AtomicU64,
    began: Instant,
    shown: Mutex<Instant>,
}

impl<'a> Counter<'a> {
    fn new(inner: &'a Inner, id: &'a str) -> Self {
        inner.update(|state| state.change(id, |file| file.status = NearbyFileStatus::Moving));
        Self {
            inner,
            id,
            done: AtomicU64::new(0),
            began: Instant::now(),
            shown: Mutex::new(Instant::now()),
        }
    }

    fn add(&self, bytes: u64) {
        let done = self.done.fetch_add(bytes, Ordering::Relaxed) + bytes;
        let Ok(mut shown) = self.shown.lock() else {
            return;
        };
        if shown.elapsed() < Duration::from_millis(200) {
            return;
        }
        *shown = Instant::now();
        self.inner.update(|state| {
            let held = state.pauses.get(self.id).map_or(Duration::ZERO, |one| {
                one.0 + one.1.map_or(Duration::ZERO, |since| since.elapsed())
            });
            let took = self.began.elapsed().saturating_sub(held);
            let speed = done as f64 / took.as_secs_f64().max(0.001);
            state.change(self.id, |file| {
                file.done_bytes = done;
                file.bytes_per_second = if file.paused { 0 } else { speed as u64 };
            });
        });
    }
}

/// Do `work` for every chunk, several at once, until one fails or `job` ends.
fn each_chunk(
    job: &Job,
    count: std::ops::Range<u32>,
    work: impl Fn(u32) -> Result<(), SharelyError> + Sync,
) -> Result<(), Ended> {
    let next = AtomicU32::new(count.start);
    let stop = AtomicBool::new(false);
    let paused = AtomicBool::new(false);
    let failure = Mutex::new(None);
    let (finished, done) = mpsc::channel::<()>();
    let ended = std::thread::scope(|scope| {
        for _ in 0..WIDTH.min(count.end.saturating_sub(count.start)) {
            let finished = finished.clone();
            let (next, stop, paused, failure, work) = (&next, &stop, &paused, &failure, &work);
            scope.spawn(move || {
                let _finished = finished;
                while !stop.load(Ordering::Relaxed) {
                    if paused.load(Ordering::Relaxed) {
                        std::thread::sleep(Duration::from_millis(50));
                        continue;
                    }
                    let index = next.fetch_add(1, Ordering::Relaxed);
                    if index >= count.end {
                        break;
                    }
                    // A phone's connection drops now and then.
                    let result = work(index).or_else(|error| match error {
                        SharelyError::Network(_) if !stop.load(Ordering::Relaxed) => {
                            std::thread::sleep(Duration::from_secs(1));
                            work(index)
                        }
                        other => Err(other),
                    });
                    if let Err(error) = result {
                        stop.store(true, Ordering::Relaxed);
                        if let Ok(mut failure) = failure.lock() {
                            failure.get_or_insert(error);
                        }
                    }
                }
            });
        }
        drop(finished);
        loop {
            if matches!(
                done.recv_timeout(Duration::from_millis(50)),
                Err(mpsc::RecvTimeoutError::Disconnected)
            ) {
                return Ok(());
            }
            if let Ok(state) = job.inner.state.lock() {
                let held = state.pauses.get(&job.id).is_some_and(|one| one.1.is_some());
                paused.store(held, Ordering::Relaxed);
            }
            if let Err(ended) = job.listen(Duration::ZERO) {
                stop.store(true, Ordering::Relaxed);
                return Err(ended);
            }
        }
    });
    ended?;
    match failure.into_inner().map_err(operation_error)? {
        Some(error) => Err(error.into()),
        None => Ok(()),
    }
}

impl Inner {
    /// Change the state, tell whoever waits for it, and send off what follows from it.
    fn act<T>(&self, change: impl FnOnce(&mut State, &mut Vec<Errand>) -> T) -> Option<T> {
        let mut errands = Vec::new();
        let result = {
            let mut state = self.state.lock().ok()?;
            let result = change(&mut state, &mut errands);
            state.version += 1;
            for errand in errands {
                let _ = self.errands.send(errand);
            }
            result
        };
        self.changed.notify_all();
        Some(result)
    }

    fn update<T>(&self, change: impl FnOnce(&mut State) -> T) -> Option<T> {
        self.act(|state, _| change(state))
    }

    fn is_closed(&self) -> bool {
        self.state.lock().map_or(true, |state| state.closed)
    }

    /// Send a sealed message.
    fn post(&self, to: &str, message: &Value) -> Result<(), SharelyError> {
        let (token, body) = {
            let mut state = self.state.lock().map_err(operation_error)?;
            let key = state.peer(to).map(|peer| peer.key.clone());
            let place = state
                .place
                .as_mut()
                .ok_or_else(|| SharelyError::Network("You are no longer connected.".into()))?;
            let key = key.ok_or_else(|| {
                SharelyError::Operation("That device is no longer near you.".into())
            })?;
            let shared = place.shared_key(to, &key)?;
            let sealed = meeting::seal(&shared, &place.id, to, message.to_string().as_bytes());
            (place.token.clone(), hex(&sealed))
        };
        self.server
            .with_token::<Value>(
                "POST",
                "/v1/nearby/messages",
                &token,
                Some(json!({ "to": to, "body": body })),
            )
            .map(|_| ())
            .map_err(network_error)
    }

    fn run_errand(&self, errand: Errand) {
        match errand {
            Errand::Tell { to, message } => {
                // They may be changing rooms just now.
                for _ in 0..5 {
                    match self.post(&to, &message) {
                        Err(SharelyError::Operation(_)) if !self.is_closed() => {
                            std::thread::sleep(TICK);
                        }
                        _ => break,
                    }
                }
            }
            Errand::Move => {
                let Some((token, room)) = self.state.lock().ok().and_then(|state| {
                    let id = state.joining.as_ref().map(|joining| &joining.id);
                    let id = id.or(state.connection.as_ref());
                    let room = id.map(|id| id[..6].to_owned()).or(state.code.clone());
                    Some((state.place.as_ref()?.token.clone(), room))
                }) else {
                    return;
                };
                let _ = self.server.with_token::<Value>(
                    "POST",
                    "/v1/nearby/room",
                    &token,
                    Some(json!({ "room": room })),
                );
            }
        }
    }

    /// What is due by the clock.
    fn tick(&self) {
        let Ok(state) = self.state.lock() else {
            return;
        };
        let time = Instant::now();
        let late: Vec<String> = state
            .peers
            .iter()
            .filter(|peer| matches!(peer.link, Link::Asked(at) if time - at > OFFER_TIME))
            .map(|peer| peer.shown.id.clone())
            .collect();
        let lost = state.joining.as_ref().is_some_and(|one| time > one.until);
        let stop = state.stop_asking.is_some_and(|at| time > at);
        let gone = state.missing.values().any(|since| time - *since > GRACE);
        let latest = gone.then(|| state.latest.clone());
        drop(state);
        if lost || stop || !late.is_empty() {
            self.act(|state, errands| {
                if lost && let Some(joining) = state.joining.take() {
                    state.say(
                        if joining.was.is_some() {
                            "The connection ended while you were away."
                        } else {
                            "No connection with this ID was found. Ask them for the one they see now."
                        },
                        joining.was.is_none(),
                    );
                    if state.connection.is_none() {
                        errands.push(Errand::Move);
                    }
                }
                state.stop_asking();
                for id in late {
                    state.part_from(&id, errands);
                    let name = state.name(&id);
                    state.say(format!("{name} did not answer."), true);
                }
            });
        }
        if let Some(latest) = latest {
            self.show(latest);
        }
    }

    fn arrive(&self) -> Result<(Place, String, Option<String>, bool), SharelyError> {
        let account = self.client.own_user_id().is_ok();
        let username = match account {
            true => self.client.login_info()?.map(|login| login.username),
            false => None,
        };
        let known: Vec<String> = match (account, self.visibility) {
            (false, _) | (_, NearbyVisibility::Friends) => Vec::new(),
            (true, visibility) => {
                let engine = self.client.engine.lock().map_err(operation_error)?;
                let contacts = engine.contacts().map_err(operation_error)?;
                contacts
                    .iter()
                    .filter(|contact| {
                        visibility == NearbyVisibility::Everyone
                            || !people::only_from_a_group(&engine, contact)
                    })
                    .flat_map(|contact| &contact.devices)
                    .filter(|device| !device.revoked)
                    .map(|device| hex(&device.record.device_id))
                    .take(2000)
                    .collect()
            }
        };
        let keys = MeetingKeys::generate();
        let mut name =
            people::claimed_name(&self.client.device.name).unwrap_or_else(|| "A device".into());
        while name.len() > 128 {
            name.pop();
        }
        let room = {
            let state = self.state.lock().map_err(operation_error)?;
            state.code.clone()
        };
        let body = json!({
            "name": name,
            "public_key": keys.open,
            "network": self.visibility == NearbyVisibility::Everyone,
            "room": room,
            "known": known,
        });
        let arrived: Arrived = if account {
            self.client.api("POST", "/v1/nearby", Some(body))?
        } else {
            self.server
                .anonymous("POST", "/v1/nearby", Some(body))
                .map_err(network_error)?
        };
        let place = Place {
            id: arrived.peer_id,
            token: arrived.token,
            keys,
            shared: HashMap::new(),
        };
        Ok((
            place,
            username.clone().unwrap_or(name),
            username,
            arrived.network,
        ))
    }

    fn leave(&self, token: &str) {
        let _ = self
            .server
            .with_token::<Value>("DELETE", "/v1/nearby", token, None);
    }

    /// Hear the server's news until closed.
    fn listen(self: &Arc<Self>) {
        let (mut version, mut got) = (String::new(), Vec::<i64>::new());
        let mut failures = 0u32;
        while !self.is_closed() {
            let token = self
                .state
                .lock()
                .ok()
                .and_then(|state| state.place.as_ref().map(|place| place.token.clone()));
            let Some(token) = token else {
                match self.arrive() {
                    Ok((place, me, username, network)) => {
                        let token = place.token.clone();
                        (version, got) = (String::new(), Vec::new());
                        let closed = self.act(|state, errands| {
                            state.place = Some(place);
                            state.me = me;
                            state.username = username;
                            state.sees_network = network;
                            state.status = Some(NearbyStatus::On);
                            if state.joining.is_some() {
                                errands.push(Errand::Move);
                            }
                            state.closed
                        });
                        if closed != Some(false) {
                            self.leave(&token);
                            return;
                        }
                    }
                    Err(error) => {
                        failures += 1;
                        self.lost(failures, &error);
                    }
                }
                continue;
            };
            let news = self.server.with_token::<News>(
                "POST",
                "/v1/nearby/news",
                &token,
                Some(json!({ "version": version, "got": got })),
            );
            if self.is_closed() {
                return;
            }
            match news {
                Ok(news) => {
                    if failures > 0 {
                        failures = 0;
                        self.update(|state| state.status = Some(NearbyStatus::On));
                    }
                    if news.version != version {
                        self.show(news.peers);
                    }
                    version = news.version;
                    // A message whose receipt was lost comes again.
                    let fresh = news.messages.iter().filter(|one| !got.contains(&one.id));
                    for letter in fresh {
                        self.hear(letter);
                    }
                    got = news.messages.iter().map(|one| one.id).collect();
                }
                Err(error) if error.status() == Some(401) => {
                    // The server forgot this device, as when the phone slept: arrive again.
                    self.update(|state| {
                        let was = state.place.take().map(|place| place.id);
                        if let Some(id) = state.connection.take() {
                            state.joining = Some(Joining {
                                id,
                                was,
                                until: Instant::now() + JOIN_TIME,
                                asked: HashSet::new(),
                            });
                        }
                        state.peers.clear();
                        state.missing.clear();
                        state.status = Some(NearbyStatus::Joining);
                    });
                }
                Err(error) => {
                    failures += 1;
                    self.lost(failures, &network_error(error));
                }
            }
        }
    }

    fn lost(&self, failures: u32, error: &SharelyError) {
        self.update(|state| {
            state.status = Some(NearbyStatus::Lost);
            // Being offline shows by itself.
            if failures == 1 && !matches!(error, SharelyError::Network(_)) {
                state.say(error.to_string(), true);
            }
        });
        let until = Instant::now() + Duration::from_secs(u64::from(failures * 3).min(15));
        while Instant::now() < until && !self.is_closed() {
            std::thread::sleep(TICK);
        }
    }

    /// The device behind an id, if this one knows it, with the name of whose it is.
    fn known(&self, device: &str) -> Option<([u8; 16], String, String, bool)> {
        let id: [u8; 16] = unhex(device)?.try_into().ok()?;
        let engine = self.client.engine.lock().ok()?;
        let record = engine.known_device(&id).ok()??;
        let contact = engine.contact_for_device(&id).ok()?;
        let own = contact.is_none();
        let name = contact.map_or_else(|| record.name.clone(), |contact| contact.name);
        Some((id, name, record.name, own))
    }

    /// Take the server's list of who is there.
    fn show(&self, latest: Vec<Seen>) {
        let mut known: Vec<_> = latest
            .iter()
            .map(|one| one.device_id.as_deref().and_then(|id| self.known(id)))
            .collect();
        // Someone who became a friend meanwhile is not among the contacts yet.
        let unknown = |known: &[Option<_>]| {
            std::iter::zip(&latest, known)
                .any(|(one, known)| one.device_id.is_some() && known.is_none())
        };
        if unknown(&known) && self.client.people().is_ok() {
            known = latest
                .iter()
                .map(|one| one.device_id.as_deref().and_then(|id| self.known(id)))
                .collect();
        }
        self.act(|state, errands| {
            let mut peers = Vec::new();
            for (seen, known) in std::iter::zip(&latest, known) {
                if state.ghosts.contains(&seen.peer_id) {
                    continue;
                }
                let before = state.peer(&seen.peer_id);
                let label = people::claimed_name(&seen.name).unwrap_or_else(|| "A device".into());
                let own = match &known {
                    Some((_, _, _, own)) => *own,
                    None => seen.username.is_some() && seen.username == state.username,
                };
                let (name, device) = match (&known, &seen.username) {
                    (Some((_, _, device, true)), _) => (format!("{device} (you)"), None),
                    (None, Some(_)) if own => (format!("{label} (you)"), None),
                    (Some((_, name, device, _)), _) => (name.clone(), Some(device.clone())),
                    (None, Some(username)) => (username.clone(), Some(label)),
                    (None, None) => (label, None),
                };
                peers.push(Peer {
                    shown: NearbyPeer {
                        id: seen.peer_id.clone(),
                        name,
                        device,
                        avatar: seen.avatar.and_then(|avatar| u16::try_from(avatar).ok()),
                        kind: match &known {
                            _ if own => NearbyKind::Own,
                            Some(_) => NearbyKind::Contact,
                            None => NearbyKind::Stranger,
                        },
                        username: seen.username.clone(),
                        is_friend: seen.friend.as_deref() == Some("friend"),
                        by_code: seen.by_code,
                        link: before.map_or(NearbyLink::None, |peer| peer.shown.link),
                    },
                    key: before.map_or_else(|| seen.public_key.clone(), |peer| peer.key.clone()),
                    device: known.map(|(id, ..)| id),
                    link: before.map_or(Link::None, |peer| peer.link),
                });
                state.missing.remove(&seen.peer_id);
            }
            let mut left = Vec::new();
            for peer in std::mem::take(&mut state.peers) {
                let id = &peer.shown.id;
                if peer.link == Link::None || peers.iter().any(|one| one.shown.id == *id) {
                    continue;
                }
                let since = *state.missing.entry(id.clone()).or_insert_with(Instant::now);
                if since.elapsed() < GRACE {
                    peers.push(peer);
                    continue;
                }
                state.missing.remove(id);
                if peer.link == Link::Connected {
                    left.push(peer.shown.name);
                }
            }
            state.peers = peers;
            state.latest = latest;
            // Whoever left will not send what they offered.
            let here: HashSet<String> = state
                .peers
                .iter()
                .map(|peer| peer.shown.id.clone())
                .collect();
            state
                .offers
                .retain(|offer| here.contains(&offer.shown.peer_id));
            for name in left {
                state.say(format!("{name} left the connection."), false);
            }
            let expected: Vec<String> = state.expected.intersection(&here).cloned().collect();
            for id in expected {
                state.connected(&id, true);
            }
            state.end_if_alone(errands);
            state.greet(errands);
        });
    }

    fn hear(self: &Arc<Self>, letter: &Letter) {
        let message = (|| {
            let mut state = self.state.lock().ok()?;
            let key = state.peer(&letter.from)?.key.clone();
            let place = state.place.as_mut()?;
            let shared = place.shared_key(&letter.from, &key).ok()?;
            let plain = meeting::open(&shared, &letter.from, &place.id, &unhex(&letter.body)?)?;
            serde_json::from_slice::<Value>(&plain).ok()
        })();
        let Some(message) = message else { return };
        match message["t"].as_str() {
            Some("connect" | "connected" | "circle" | "join" | "apart") => {
                self.act(|state, errands| state.hear_link(&letter.from, &message, errands));
            }
            Some("offer") => self.hear_offer(&letter.from, &message),
            _ => {
                self.update(|state| {
                    let id = message["id"].as_str().unwrap_or_default();
                    let Some((peer, job)) = state.jobs.get(id) else {
                        return;
                    };
                    if *peer != letter.from {
                        return;
                    }
                    if message["t"] == "stop"
                        && let Some(at) = state.offers.iter().position(|one| one.shown.id == id)
                    {
                        state.offers.remove(at);
                        state.jobs.remove(id);
                        return;
                    }
                    let _ = job.send(message);
                });
            }
        }
    }

    /// Read what the other side says about a file, or `None` if it is not genuine.
    fn describe(
        &self,
        device: Option<[u8; 16]>,
        id: &str,
        size: u64,
        message: &Value,
    ) -> Option<Described> {
        let id: [u8; 16] = unhex(id)?.try_into().ok()?;
        if let Some(header) = message["header"].as_str() {
            let header: proto::ShareHeader = proto::decode(&unhex(header)?).ok()?;
            let engine = self.client.engine.lock().ok()?;
            let sender = public_keys(&engine.known_device(&device?).ok()??).ok()?;
            let me = &self.client.device.keys;
            let key = sharely_core::envelope::open_header(&header, me, &sender).ok()?;
            if header.id != id
                || header.kind != proto::ShareKind::File
                || header.chunk_size != CHUNK
                || u64::from(header.chunk_count) != size.div_ceil(CHUNK.into())
            {
                return None;
            }
            let name = sharely_core::envelope::manifest::open_file_manifest(&header, &key)?.name;
            return Some(Described { key, name });
        }
        let key = Zeroizing::new(unhex(message["key"].as_str()?)?);
        Some(Described {
            key: Zeroizing::new(key.as_slice().try_into().ok()?),
            name: message["name"].as_str()?.chars().take(300).collect(),
        })
    }

    /// The same for the other side to read. A device that is known gets a header only it
    /// can open, signed by this one.
    fn describe_for(
        &self,
        device: Option<[u8; 16]>,
        id: &[u8; 16],
        file: &Described,
        size: u64,
    ) -> Result<Value, SharelyError> {
        let Some(device) = device else {
            return Ok(json!({ "key": hex(file.key.as_slice()), "name": file.name }));
        };
        let engine = self.client.engine.lock().map_err(operation_error)?;
        let record = engine
            .known_device(&device)
            .map_err(operation_error)?
            .ok_or_else(|| {
                SharelyError::Operation(
                    "That device is no longer one of your devices or contacts.".into(),
                )
            })?;
        drop(engine);
        let mut header = proto::ShareHeader {
            id: *id,
            kind: proto::ShareKind::File,
            manifest: sharely_core::envelope::manifest::seal_file_manifest(
                &file.key, id, &file.name,
            )
            .map_err(operation_error)?,
            cipher: proto::CipherId::ChaCha20Poly1305,
            chunk_size: CHUNK,
            chunk_count: chunks(size)?,
            sender: [0; 16],
            recipients: Vec::new(),
            created_at: now(),
            expires_at: 0,
            signature: Vec::new(),
        };
        let to = [public_keys(&record).map_err(operation_error)?];
        sharely_core::envelope::seal_header(&mut header, &self.client.device.keys, &to, &file.key)
            .map_err(operation_error)?;
        let bytes = proto::encode(&header).map_err(operation_error)?;
        Ok(json!({ "header": hex(&bytes) }))
    }

    fn hear_offer(self: &Arc<Self>, from: &str, message: &Value) {
        let (Some(id), Some(size)) = (message["id"].as_str(), message["size"].as_u64()) else {
            return;
        };
        let Some((peer, busy)) = self.state.lock().ok().and_then(|state| {
            let waiting = state.offers.iter().filter(|one| one.shown.peer_id == from);
            let busy = state.jobs.contains_key(id) || waiting.count() >= MOST_OFFERS;
            Some((state.peer(from)?.clone(), busy))
        }) else {
            return;
        };
        if busy || size == 0 || chunks(size).is_err() {
            return;
        }
        // Only a header proves who sent it.
        let Some(file) = self.describe(peer.device, id, size, message) else {
            return;
        };
        let verified = message["header"].is_string();
        let (say, job) = mpsc::channel();
        let offer = Offer {
            shown: NearbyOffer {
                id: id.into(),
                peer_id: from.into(),
                from: peer.shown.name.clone(),
                file_name: sharely_core::link::safe_file_name(&file.name),
                size_bytes: size,
            },
            job,
        };
        self.update(|state| {
            state.jobs.insert(id.into(), (from.into(), say));
            state.offers.push(offer);
        });
        if verified || peer.link == Link::Connected {
            let again = message["again"].as_str().map(str::to_owned);
            self.accept(id, again);
        }
    }

    fn accept(self: &Arc<Self>, id: &str, again: Option<String>) -> bool {
        let taken = self.update(|state| {
            let at = state.offers.iter().position(|one| one.shown.id == id)?;
            let offer = state.offers.remove(at);
            let peer = state.peer(&offer.shown.peer_id)?.clone();
            state.list(
                NearbyFile {
                    id: id.into(),
                    sent: false,
                    peer_id: peer.shown.id.clone(),
                    who: peer.shown.name.clone(),
                    avatar: peer.shown.avatar,
                    file_name: offer.shown.file_name.clone(),
                    size_bytes: offer.shown.size_bytes,
                    done_bytes: 0,
                    bytes_per_second: 0,
                    status: NearbyFileStatus::Waiting,
                    paused: false,
                    error: None,
                    path: String::new(),
                    at: now(),
                    in_connection: peer.link == Link::Connected,
                },
                again.as_deref(),
            );
            Some((offer, peer))
        });
        let Some(Some((offer, peer))) = taken else {
            return false;
        };
        let inner = self.clone();
        std::thread::spawn(move || {
            let job = Job {
                inner: &inner,
                id: offer.shown.id.clone(),
                peer: peer.shown.id.clone(),
                name: peer.shown.name.clone(),
                heard: offer.job,
                kept: Default::default(),
            };
            let mut ended = None;
            let mut draft = Draft::receive(Route::Nearby);
            draft.peer(
                peer.device.as_ref().map_or(&[], |id| id.as_slice()),
                Some(&peer.shown.name),
            );
            let result = inner.client.recorded(
                draft,
                |draft, path: &PathBuf| {
                    draft.saved(&path.to_string_lossy(), &offer.shown.file_name)
                },
                || {
                    inner
                        .take(&job, &peer, &offer.shown)
                        .map_err(|end| ended.insert(end).error())
                },
            );
            inner.finish(&job, ended, result.ok());
        });
        true
    }

    fn take(&self, job: &Job, peer: &Peer, offer: &NearbyOffer) -> Result<PathBuf, Ended> {
        let size = offer.size_bytes;
        job.tell(json!({ "t": "yes" }))?;
        let way = loop {
            let way = job.next(&["rtc", "link"], None)?;
            if way["t"] == "link" {
                break way;
            }
            // Nothing here answers a direct connection, so the file comes behind a link.
            job.tell(json!({ "t": "rtc", "sdp": "", "fast": true }))?;
        };
        let forged = || failed("This file could not be verified, so it was not opened.");
        let link = way["link"].as_str().unwrap_or_default();
        let device = way["header"].is_string().then_some(peer.device).flatten();
        let file = self.describe(device, link, size, &way).ok_or_else(forged)?;
        let link: [u8; 16] = unhex(link)
            .and_then(|id| id.try_into().ok())
            .ok_or_else(forged)?;
        let cipher = match way["cipher"].as_u64() {
            Some(2) => Cipher::Aes256Gcm,
            _ => Cipher::ChaCha20Poly1305,
        };
        std::fs::create_dir_all(&self.folder).map_err(operation_error)?;
        let partial = self.folder.join(format!(".{}.part", hex(&link)));
        let result = self.download(job, &link, &file, cipher, size, &partial);
        if let Err(end) = result {
            let _ = std::fs::remove_file(&partial);
            return Err(end);
        }
        // Under the name that was offered, whatever the link says.
        let path = sharely_core::link::unused_path(&self.folder, &offer.file_name);
        std::fs::rename(&partial, &path).map_err(operation_error)?;
        let _ = job.tell(json!({ "t": "saved" }));
        Ok(path)
    }

    fn download(
        &self,
        job: &Job,
        link: &[u8; 16],
        file: &Described,
        cipher: Cipher,
        size: u64,
        partial: &Path,
    ) -> Result<(), Ended> {
        use std::io::{Seek, SeekFrom, Write};
        let output = Mutex::new(std::fs::File::create(partial).map_err(operation_error)?);
        let count = chunks(size)?;
        let counter = Counter::new(self, &job.id);
        let one = |index: u32| {
            let sealed = self
                .server
                .public_link_chunk(link, index)
                .map_err(network_error)?;
            let last = index + 1 == count;
            let plain = crypto::decrypt_chunk_with(cipher, &file.key, link, index, last, &sealed)
                .ok()
                .filter(|plain| plain.len() as u64 == chunk_length(size, index))
                .ok_or_else(|| {
                    SharelyError::Operation("The file was damaged on the way.".into())
                })?;
            let mut output = output.lock().map_err(operation_error)?;
            output
                .seek(SeekFrom::Start(u64::from(index) * u64::from(CHUNK)))
                .and_then(|_| output.write_all(&plain))
                .map_err(operation_error)?;
            drop(output);
            counter.add(plain.len() as u64);
            Ok(())
        };
        // The first one starts the download, which the link allows once.
        each_chunk(job, 0..1, one)?;
        each_chunk(job, 1..count, one)?;
        let output = output.into_inner().map_err(operation_error)?;
        output.sync_all().map_err(operation_error)?;
        Ok(())
    }

    /// Offer a file and send it once it is accepted.
    fn send(
        self: &Arc<Self>,
        peer: &str,
        source: &Path,
        again: Option<&str>,
    ) -> Result<String, SharelyError> {
        let size = std::fs::metadata(source).map_err(operation_error)?.len();
        if size == 0 {
            return Err(SharelyError::Operation("The file is empty.".into()));
        }
        chunks(size)?;
        let name = source
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default();
        let id = hex(&crypto::random_key()[..16]);
        let (say, heard) = mpsc::channel();
        let peer = self
            .update(|state| {
                let peer = state.peer(peer)?.clone();
                state.jobs.insert(id.clone(), (peer.shown.id.clone(), say));
                state.list(
                    NearbyFile {
                        id: id.clone(),
                        sent: true,
                        peer_id: peer.shown.id.clone(),
                        who: peer.shown.name.clone(),
                        avatar: peer.shown.avatar,
                        file_name: name.clone(),
                        size_bytes: size,
                        done_bytes: 0,
                        bytes_per_second: 0,
                        status: NearbyFileStatus::Waiting,
                        paused: false,
                        error: None,
                        path: source.to_string_lossy().into_owned(),
                        at: now(),
                        in_connection: peer.link == Link::Connected,
                    },
                    again,
                );
                Some(peer)
            })
            .flatten()
            .ok_or_else(|| SharelyError::Operation("They are no longer near you.".into()))?;
        let (inner, source) = (self.clone(), source.to_owned());
        let (started, again) = (id.clone(), again.map(str::to_owned));
        std::thread::spawn(move || {
            let job = Job {
                inner: &inner,
                id: started,
                peer: peer.shown.id.clone(),
                name: peer.shown.name.clone(),
                heard,
                kept: Default::default(),
            };
            let mut ended = None;
            let mut draft = Draft::send(Route::Nearby, &source.to_string_lossy(), None);
            draft.peer(
                peer.device.as_ref().map_or(&[], |id| id.as_slice()),
                Some(&peer.shown.name),
            );
            let _ = inner.client.recorded(
                draft,
                |_, ()| {},
                || {
                    inner
                        .give(&job, &peer, &source, &name, size, again)
                        .map_err(|end| ended.insert(end).error())
                },
            );
            inner.finish(&job, ended, None);
        });
        Ok(id)
    }

    fn give(
        &self,
        job: &Job,
        peer: &Peer,
        source: &Path,
        name: &str,
        size: u64,
        again: Option<String>,
    ) -> Result<(), Ended> {
        self.refresh(peer.device)?;
        let file = || Described {
            key: Zeroizing::new(crypto::random_key()),
            name: name.into(),
        };
        let id: [u8; 16] = unhex(&job.id)
            .and_then(|id| id.try_into().ok())
            .ok_or_else(|| failed("invalid id"))?;
        let mut offer = self.describe_for(peer.device, &id, &file(), size)?;
        offer["t"] = json!("offer");
        offer["size"] = json!(size);
        offer["again"] = json!(again);
        job.tell(offer)?;
        if job.next(&["yes", "no"], Some(Instant::now() + OFFER_TIME))?["t"] == "no" {
            return Err(failed(format!("{} did not accept the file.", job.name)));
        }
        let file = file();
        let count = chunks(size)?;
        let reserve = json!({
            "size_bytes": size + u64::from(count) * 16,
            "chunk_size": CHUNK,
            "chunk_count": count,
            "cipher": Cipher::Aes256Gcm.id(),
            "expires_days": 1,
            "max_downloads": 1,
        });
        let link: NewLink = if self.client.own_user_id().is_ok() {
            self.client.api("POST", "/v1/links", Some(reserve))?
        } else {
            self.server
                .anonymous("POST", "/v1/guest/links", Some(reserve))
                .map_err(network_error)?
        };
        let result = self.give_link(job, peer, source, &file, size, &link);
        // It is downloaded, or never will be.
        let path = format!("/v1/links/{}", link.link_id);
        let _ = self.link_api("DELETE", &path, &link);
        result
    }

    fn link_api(&self, method: &str, path: &str, link: &NewLink) -> Result<(), SharelyError> {
        match &link.token {
            Some(token) => self
                .server
                .with_token::<Value>(method, path, token, None)
                .map_err(network_error)?,
            None => self.client.api(method, path, None)?,
        };
        Ok(())
    }

    fn give_link(
        &self,
        job: &Job,
        peer: &Peer,
        source: &Path,
        file: &Described,
        size: u64,
        link: &NewLink,
    ) -> Result<(), Ended> {
        use std::io::{Read, Seek, SeekFrom};
        let id: [u8; 16] = unhex(&link.link_id)
            .and_then(|id| id.try_into().ok())
            .ok_or_else(|| failed("The server sent an invalid link."))?;
        let path = format!("/v1/links/{}", link.link_id);
        let input = Mutex::new(std::fs::File::open(source).map_err(operation_error)?);
        let count = chunks(size)?;
        let counter = Counter::new(self, &job.id);
        each_chunk(job, 0..count, |index| {
            let mut plain = Zeroizing::new(vec![0; chunk_length(size, index) as usize]);
            {
                let mut input = input.lock().map_err(operation_error)?;
                input
                    .seek(SeekFrom::Start(u64::from(index) * u64::from(CHUNK)))
                    .and_then(|_| input.read_exact(&mut plain))
                    .map_err(|_| {
                        SharelyError::Operation("The file changed while it was sent.".into())
                    })?;
            }
            let last = index + 1 == count;
            let (sealed, _) =
                crypto::encrypt_chunk_with(Cipher::Aes256Gcm, &file.key, &id, index, last, &plain)
                    .map_err(operation_error)?;
            match &link.token {
                Some(token) => {
                    self.server
                        .put_with_token(&format!("{path}/chunks/{index}"), token, &sealed)
                }
                None => {
                    let keys = &self.client.device.keys;
                    self.server.upload_link_chunk(keys, &id, index, &sealed)
                }
            }
            .map_err(network_error)?;
            counter.add(plain.len() as u64);
            Ok(())
        })?;
        self.link_api("POST", &format!("{path}/complete"), link)?;
        let mut message = self.describe_for(peer.device, &id, file, size)?;
        message["t"] = json!("link");
        message["link"] = json!(link.link_id);
        message["cipher"] = json!(Cipher::Aes256Gcm.id());
        job.tell(message)?;
        job.next(&["saved"], None)?;
        Ok(())
    }

    /// A device removed from its account since must not be sent anything.
    fn refresh(&self, device: Option<[u8; 16]>) -> Result<(), SharelyError> {
        let Some(device) = device else { return Ok(()) };
        let contact = {
            let engine = self.client.engine.lock().map_err(operation_error)?;
            engine
                .contact_for_device(&device)
                .map_err(operation_error)?
        };
        match contact {
            None => self.client.refresh_account().map(|_| ()),
            Some(contact) if contact.user_id.is_some() => {
                self.client.refresh_contact(contact.id.to_vec()).map(|_| ())
            }
            Some(_) => Ok(()),
        }
    }

    fn finish(&self, job: &Job, ended: Option<Ended>, path: Option<PathBuf>) {
        let (status, error) = match &ended {
            None => (NearbyFileStatus::Done, None),
            Some(Ended::Cancelled(text)) => {
                let _ = job.tell(json!({ "t": "stop", "why": "cancelled" }));
                (NearbyFileStatus::Cancelled, Some(text.clone()))
            }
            Some(Ended::Failed(error)) => {
                let _ = job.tell(json!({ "t": "stop", "why": "failed" }));
                (NearbyFileStatus::Failed, Some(error.to_string()))
            }
        };
        self.update(|state| {
            state.jobs.remove(&job.id);
            state.pauses.remove(&job.id);
            state.change(&job.id, |file| {
                file.paused = false;
                file.status = status;
                file.error = error;
                if status == NearbyFileStatus::Done {
                    file.done_bytes = file.size_bytes;
                }
                if let Some(path) = path {
                    file.path = path.to_string_lossy().into_owned();
                }
            });
        });
    }
}

impl Ended {
    fn error(&self) -> SharelyError {
        match self {
            Self::Cancelled(text) => SharelyError::Cancelled(text.clone()),
            Self::Failed(error) => SharelyError::Operation(error.to_string()),
        }
    }
}

impl Place {
    fn shared_key(
        &mut self,
        peer: &str,
        open: &str,
    ) -> Result<Zeroizing<crypto::KeyBytes>, SharelyError> {
        if let Some(key) = self.shared.get(peer) {
            return Ok(key.clone());
        }
        let key = self
            .keys
            .shared(open)
            .ok_or_else(|| SharelyError::Operation("That device sent an invalid key.".into()))?;
        self.shared.insert(peer.into(), key.clone());
        Ok(key)
    }
}

fn chunks(size: u64) -> Result<u32, SharelyError> {
    u32::try_from(size.div_ceil(CHUNK.into()))
        .ok()
        .filter(|count| *count <= 1_000_000)
        .ok_or_else(|| SharelyError::Operation("The file is too large.".into()))
}

fn chunk_length(size: u64, index: u32) -> u64 {
    (size - u64::from(index) * u64::from(CHUNK)).min(CHUNK.into())
}

// --- For the apps -----------------------------------------------------------------------

/// This device among those near it, until `close`.
#[derive(uniffi::Object)]
pub struct NearbyRooms {
    inner: Arc<Inner>,
}

#[uniffi::export]
impl SharelyClient {
    /// Be there for others through the server, also without an account. `code` lets whoever
    /// has it find this device from another network. Received files go to `folder`. Files
    /// from the account's devices and from contacts are taken at once; others become offers.
    pub fn open_nearby(
        self: Arc<Self>,
        visibility: NearbyVisibility,
        code: Option<String>,
        folder: String,
    ) -> Result<Arc<NearbyRooms>, SharelyError> {
        let code = match code.map(read_nearby_code) {
            None => None,
            Some(Some(NearbyCode::Room { code })) => Some(code),
            Some(_) => return Err(SharelyError::Operation("That is not a code.".into())),
        };
        let (errands, todo) = mpsc::channel();
        let inner = Arc::new(Inner {
            server: self.server()?,
            client: self,
            visibility,
            folder: folder.into(),
            state: Mutex::new(State {
                status: Some(NearbyStatus::Joining),
                code,
                ..State::default()
            }),
            changed: Condvar::new(),
            errands,
        });
        let runner = inner.clone();
        std::thread::spawn(move || {
            while !runner.is_closed() {
                if let Ok(errand) = todo.recv_timeout(TICK) {
                    runner.run_errand(errand);
                }
                runner.tick();
            }
            // Say goodbye to a connection before leaving it.
            while let Ok(errand) = todo.try_recv() {
                runner.run_errand(errand);
            }
            let token = runner.state.lock().ok().and_then(|mut state| {
                state.peers.clear();
                state.place.take().map(|place| place.token)
            });
            if let Some(token) = token {
                runner.leave(&token);
            }
        });
        let listener = inner.clone();
        std::thread::spawn(move || listener.listen());
        Ok(Arc::new(NearbyRooms { inner }))
    }
}

#[uniffi::export]
impl NearbyRooms {
    pub fn state(&self) -> NearbyState {
        let state = self
            .inner
            .state
            .lock()
            .unwrap_or_else(|broken| broken.into_inner());
        self.shown(&state)
    }

    /// The state once it is another than `version`, or after `millis` all the same.
    pub fn next_state(&self, version: u64, millis: u32) -> NearbyState {
        let state = self
            .inner
            .state
            .lock()
            .unwrap_or_else(|broken| broken.into_inner());
        let wait = Duration::from_millis(millis.into());
        let (state, _) = self
            .inner
            .changed
            .wait_timeout_while(state, wait, |state| {
                state.version == version && !state.closed
            })
            .unwrap_or_else(|broken| broken.into_inner());
        self.shown(&state)
    }

    /// Offer a file to someone, or send it at once to someone connected. Returns its id in
    /// the list. The file must stay until it is there.
    pub fn send(&self, peer_id: String, path: String) -> Result<String, SharelyError> {
        self.inner.send(&peer_id, Path::new(&path), None)
    }

    /// Send a file that failed once more.
    pub fn send_again(&self, file_id: String) -> Result<String, SharelyError> {
        let state = self.inner.state.lock().map_err(operation_error)?;
        let file = state
            .files
            .iter()
            .find(|file| {
                file.id == file_id
                    && file.sent
                    && matches!(
                        file.status,
                        NearbyFileStatus::Failed | NearbyFileStatus::Cancelled
                    )
            })
            .cloned()
            .ok_or_else(|| SharelyError::Operation("That file cannot be sent again.".into()))?;
        drop(state);
        let path = Path::new(&file.path);
        self.inner.send(&file.peer_id, path, Some(&file_id))
    }

    /// Stop a file that is on its way.
    pub fn cancel(&self, file_id: String) {
        self.inner.update(|state| {
            if let Some((_, job)) = state.jobs.get(&file_id) {
                let _ = job.send(json!({ "t": "stop", "why": "here" }));
            }
        });
    }

    /// Hold back a file that is on its way, or let it go on. What was begun still finishes.
    pub fn set_paused(&self, file_id: String, paused: bool) {
        self.inner.update(|state| {
            let moves =
                |file: &NearbyFile| file.id == file_id && file.status == NearbyFileStatus::Moving;
            if !state.files.iter().any(moves) {
                return;
            }
            let (held, since) = state.pauses.entry(file_id.clone()).or_default();
            match (paused, *since) {
                (true, None) => *since = Some(Instant::now()),
                (false, Some(began)) => {
                    *held += began.elapsed();
                    *since = None;
                }
                _ => {}
            }
            state.change(&file_id, |file| {
                file.paused = paused;
                if paused {
                    file.bytes_per_second = 0;
                }
            });
        });
    }

    /// False if the offer is gone.
    pub fn accept(&self, offer_id: String) -> bool {
        self.inner.accept(&offer_id, None)
    }

    pub fn decline(&self, offer_id: String) {
        self.inner.act(|state, errands| {
            let at = state.offers.iter().position(|one| one.shown.id == offer_id);
            if let Some(at) = at {
                let offer = state.offers.remove(at);
                state.jobs.remove(&offer_id);
                errands.push(Errand::Tell {
                    to: offer.shown.peer_id,
                    message: json!({ "t": "no", "id": offer_id }),
                });
            }
        });
    }

    /// Ask someone to connect, or agree if they asked first.
    pub fn connect(&self, peer_id: String) -> Result<(), SharelyError> {
        self.inner
            .act(|state, errands| {
                let link = state.peer(&peer_id).map(|peer| peer.link);
                match link {
                    None => {
                        return Err(SharelyError::Operation(
                            "They are no longer near you.".into(),
                        ));
                    }
                    Some(Link::Connected | Link::Asked(_)) => {}
                    Some(Link::Asks(others)) => {
                        // Whoever asked from a connection brings its ID.
                        let mine = state.connection.clone();
                        let id = mine.or_else(|| (others == 0).then(|| letters(10)));
                        errands.push(Errand::Tell {
                            to: peer_id.clone(),
                            message: json!({ "t": "connected", "connection": id }),
                        });
                        state.connected(&peer_id, false);
                        state.adopt(id, errands);
                        errands.extend(state.introduce(Some(&peer_id)));
                    }
                    Some(Link::None | Link::Joins) => {
                        let others = state.linked().len();
                        state.set_link(&peer_id, Link::Asked(Instant::now()));
                        errands.push(Errand::Tell {
                            to: peer_id.clone(),
                            message: json!({ "t": "connect", "others": others }),
                        });
                    }
                }
                Ok(())
            })
            .unwrap_or_else(|| Err(SharelyError::Operation("Nearby has stopped.".into())))
    }

    /// End a connection with someone, decline one, or take back having asked.
    pub fn disconnect(&self, peer_id: String) {
        self.inner
            .act(|state, errands| state.part_from(&peer_id, errands));
    }

    /// Join a connection by its ID. `joining` in the state tells how it goes.
    pub fn join_connection(&self, id: String) -> Result<(), SharelyError> {
        let id = connection_id(&id)
            .ok_or_else(|| SharelyError::Operation("That is not the ID of a connection.".into()))?;
        self.inner
            .act(|state, errands| {
                if !state.linked().is_empty() {
                    return Err(SharelyError::Operation(
                        if state.connection.as_ref() == Some(&id) {
                            "You are already in this connection."
                        } else {
                            "Leave the connection you are in first."
                        }
                        .into(),
                    ));
                }
                state.enter(id, None, errands);
                Ok(())
            })
            .unwrap_or_else(|| Err(SharelyError::Operation("Nearby has stopped.".into())))
    }

    /// Leave the connection with everyone, and stay near.
    pub fn leave_connection(&self) {
        self.inner.act(|state, errands| {
            state.joining = None;
            state.stop_asking();
            for id in state.linked() {
                state.part_from(&id, errands);
            }
        });
    }

    /// Go where whoever has `code` is, or with none to no room.
    pub fn use_code(&self, code: Option<String>) -> Result<(), SharelyError> {
        let code = match code.map(read_nearby_code) {
            None => None,
            Some(Some(NearbyCode::Room { code })) => Some(code),
            Some(_) => return Err(SharelyError::Operation("That is not a code.".into())),
        };
        self.inner.act(|state, errands| {
            state.code = code;
            errands.push(Errand::Move);
        });
        Ok(())
    }

    /// Not be there any more. What is on its way stops.
    pub fn stop(&self) {
        self.inner.act(|state, errands| {
            for id in state.linked() {
                state.part_from(&id, errands);
            }
            state.closed = true;
            state.status = Some(NearbyStatus::Off);
            state.offers.clear();
            // Whoever waits for a message hears that there will be none.
            state.jobs.clear();
        });
    }
}

impl NearbyRooms {
    fn shown(&self, state: &State) -> NearbyState {
        let url = |code: &String| format!("{}/l/nearby#{code}", self.inner.server.base_url());
        NearbyState {
            version: state.version,
            status: state.status.unwrap_or(NearbyStatus::Off),
            me: state.me.clone(),
            sees_network: state.sees_network,
            code: state.code.clone(),
            code_url: state.code.as_ref().map(url),
            connection: state.connection.clone(),
            connection_url: state.connection.as_ref().map(url),
            joining: state.joining.is_some(),
            peers: state.peers.iter().map(|peer| peer.shown.clone()).collect(),
            offers: state.offers.iter().map(|one| one.shown.clone()).collect(),
            files: state.files.clone(),
            word: state.word.0.clone(),
            word_number: state.word.1,
            word_is_error: state.word.2,
        }
    }
}

impl Drop for NearbyRooms {
    fn drop(&mut self) {
        self.stop();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_code_is_read_as_typed_or_scanned() {
        let room = Some(NearbyCode::Room {
            code: "ABC234".into(),
        });
        for text in ["abc 234", "ABC-234", "https://sharely.shop/l/nearby#ABC234"] {
            assert_eq!(read_nearby_code(text.into()), room, "{text}");
        }
        assert_eq!(
            read_nearby_code("ABC 234 WXYZ".into()),
            Some(NearbyCode::Connection {
                id: "ABC234WXYZ".into()
            })
        );
        for text in ["ABC23", "ABC123", "ÄBC23", "https://example.com/#ABC234"] {
            assert_eq!(read_nearby_code(text.into()), None, "{text}");
        }
        assert!(matches!(
            read_nearby_code(new_nearby_code()),
            Some(NearbyCode::Room { .. })
        ));
    }
}
