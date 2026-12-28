//! Meeting through the server with codes and connections, against the real server. Set
//! TEST_DATABASE_URL to run; without it they pass unrun.

use sharely_ffi::{
    NearbyCode, NearbyFileStatus, NearbyKind, NearbyLink, NearbyRooms, NearbyState,
    NearbyVisibility, SharelyClient, new_nearby_code, read_nearby_code,
};
use sharely_server::{AppState, migrate, router};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

const PASSWORD: &str = "correct horse battery";

struct Server {
    _runtime: tokio::runtime::Runtime,
    url: String,
    folder: PathBuf,
    run: String,
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.folder);
    }
}

fn start() -> Option<Server> {
    let Ok(database) = std::env::var("TEST_DATABASE_URL") else {
        eprintln!("TEST_DATABASE_URL not set; skipping server integration test");
        return None;
    };
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .unwrap();
    let url = runtime.block_on(async {
        let pool = sqlx::postgres::PgPoolOptions::new()
            .max_connections(8)
            .connect(&database)
            .await
            .expect("connect to TEST_DATABASE_URL");
        migrate(&pool).await.expect("migrations apply");
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let blobs = sharely_server::blobs::BlobStore::from_env().expect("SHARELY_S3_*");
        let app = router(AppState::new(pool).with_blob_store(blobs));
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        format!("http://{address}")
    });
    let run = new_nearby_code().to_lowercase();
    let folder = std::env::temp_dir().join(format!("sharely-rooms-{run}"));
    std::fs::create_dir_all(&folder).unwrap();
    Some(Server {
        _runtime: runtime,
        url,
        folder,
        run,
    })
}

impl Server {
    fn device(&self, name: &str) -> Arc<SharelyClient> {
        let path = self.folder.join(format!("{name}.sqlite"));
        let client = SharelyClient::new(path.to_string_lossy().into_owned()).unwrap();
        client.connect_server(self.url.clone()).unwrap();
        client
    }

    fn account(&self, name: &str) -> Arc<SharelyClient> {
        let client = self.device(name);
        let username = format!("{name}-{}", self.run);
        let email = format!("{username}@example.com");
        client
            .create_account_with_password(email, username, PASSWORD.into(), None)
            .unwrap();
        client
    }

    fn open(
        &self,
        client: &Arc<SharelyClient>,
        name: &str,
        code: Option<&str>,
    ) -> Arc<NearbyRooms> {
        // Not everyone near: other tests are on the same network.
        let folder = self.folder.join(name).to_string_lossy().into_owned();
        client
            .clone()
            .open_nearby(NearbyVisibility::Friends, code.map(str::to_owned), folder)
            .unwrap()
    }

    fn file(&self, name: &str, size: usize) -> (String, Vec<u8>) {
        let bytes: Vec<u8> = (0..size).map(|at| (at * 31 % 251) as u8).collect();
        let path = self.folder.join(name);
        std::fs::write(&path, &bytes).unwrap();
        (path.to_string_lossy().into_owned(), bytes)
    }
}

/// Wait until something is so, and give it back.
fn until<T>(rooms: &NearbyRooms, what: &str, find: impl Fn(&NearbyState) -> Option<T>) -> T {
    // 60 MB through a debug build took 40 seconds on a busy computer.
    let late = Instant::now() + Duration::from_secs(120);
    let mut state = rooms.state();
    loop {
        if let Some(found) = find(&state) {
            return found;
        }
        assert!(Instant::now() < late, "no {what}: {state:#?}");
        state = rooms.next_state(state.version, 1000);
    }
}

fn only_peer(rooms: &NearbyRooms) -> String {
    until(rooms, "peer", |state| {
        state.peers.first().map(|peer| peer.id.clone())
    })
}

fn received(rooms: &NearbyRooms, name: &str) -> String {
    until(rooms, name, |state| {
        let file = state.files.iter().find(|file| file.file_name == name)?;
        assert_ne!(file.status, NearbyFileStatus::Failed, "{:?}", file.error);
        (file.status == NearbyFileStatus::Done).then(|| file.path.clone())
    })
}

fn connected(rooms: &NearbyRooms, count: usize) -> String {
    until(rooms, "connection", |state| {
        let linked = state
            .peers
            .iter()
            .filter(|peer| peer.link == NearbyLink::Connected);
        (linked.count() == count).then(|| state.connection.clone())?
    })
}

#[test]
fn a_code_brings_a_file_from_someone_unknown() {
    let Some(server) = start() else { return };
    let (sender, receiver) = (server.device("one"), server.device("two"));
    let code = new_nearby_code();
    let there = server.open(&receiver, "in", Some(&code));
    let here = server.open(&sender, "out", Some(&code));
    let peer = only_peer(&here);
    let shown = &here.state().peers[0];
    assert!(shown.by_code);
    assert_eq!(shown.kind, NearbyKind::Stranger);
    let url = there.state().code_url.unwrap();
    assert_eq!(read_nearby_code(url), Some(NearbyCode::Room { code }));

    // Nothing is taken without asking.
    let (path, bytes) = server.file("notes.txt", 2_500_000);
    here.send(peer.clone(), path.clone()).unwrap();
    let offer = until(&there, "offer", |state| state.offers.first().cloned());
    assert_eq!(offer.file_name, "notes.txt");
    assert_eq!(offer.size_bytes, 2_500_000);
    assert!(there.accept(offer.id.clone()));
    assert!(!there.accept(offer.id));
    let saved = received(&there, "notes.txt");
    assert_eq!(std::fs::read(saved).unwrap(), bytes);
    received(&here, "notes.txt");
    assert_eq!(receiver.transfer_history(5).unwrap().len(), 1);

    let id = here.send(peer.clone(), path.clone()).unwrap();
    let offer = until(&there, "offer", |state| state.offers.first().cloned());
    there.decline(offer.id);
    let error = until(&here, "refusal", |state| {
        state.files.iter().find(|file| file.id == id)?.error.clone()
    });
    assert!(error.contains("did not accept"), "{error}");

    // Taking an offer back takes it off the other screen.
    let id = here.send(peer, path).unwrap();
    until(&there, "offer", |state| state.offers.first().cloned());
    here.cancel(id.clone());
    until(&there, "empty list", |state| {
        state.offers.is_empty().then_some(())
    });
    until(&here, "cancelled file", |state| {
        let file = state.files.iter().find(|file| file.id == id)?;
        (file.status == NearbyFileStatus::Cancelled).then_some(())
    });
}

#[test]
fn a_file_is_held_back_until_it_may_go_on() {
    let Some(server) = start() else { return };
    let (sender, receiver) = (server.device("one"), server.device("two"));
    let code = new_nearby_code();
    let there = server.open(&receiver, "in", Some(&code));
    let here = server.open(&sender, "out", Some(&code));
    let (path, bytes) = server.file("film.bin", 60_000_000);
    let id = here.send(only_peer(&here), path).unwrap();
    let offer = until(&there, "offer", |state| state.offers.first().cloned());
    assert!(there.accept(offer.id));
    let mine = |state: &NearbyState| state.files.iter().find(|file| file.id == id).cloned();
    until(&here, "start", |state| {
        (mine(state)?.status == NearbyFileStatus::Moving).then_some(())
    });
    here.set_paused(id.clone(), true);
    // What was begun still goes; then nothing moves.
    let late = Instant::now() + Duration::from_secs(30);
    let mut held = mine(&here.state()).unwrap();
    loop {
        std::thread::sleep(Duration::from_millis(1500));
        let now = mine(&here.state()).unwrap();
        if now == held {
            break;
        }
        assert!(Instant::now() < late, "it goes on: {now:?}");
        held = now;
    }
    assert!(held.paused && held.done_bytes < held.size_bytes, "{held:?}");
    here.set_paused(id.clone(), false);
    let saved = received(&there, "film.bin");
    assert!(std::fs::read(saved).unwrap() == bytes);
    until(&here, "end", |state| {
        let file = mine(state)?;
        (file.status == NearbyFileStatus::Done && !file.paused).then_some(())
    });
}

#[test]
fn a_friend_needs_no_asking() {
    let Some(server) = start() else { return };
    let (ann, ben) = (server.account("ann"), server.account("ben"));
    ann.ask_person(format!("ben-{}", server.run)).unwrap();
    let asks = ben.people().unwrap().people;
    ben.accept_person(asks[0].user_id.clone()).unwrap();
    ann.people().unwrap();
    ben.people().unwrap();
    let here = server.open(&ann, "ann-in", None);
    let there = server.open(&ben, "ben-in", None);
    let peer = only_peer(&here);
    let shown = &here.state().peers[0];
    assert_eq!(shown.kind, NearbyKind::Contact);
    assert!(shown.is_friend);
    let (path, bytes) = server.file("photo.jpg", 10);
    here.send(peer, path).unwrap();
    let saved = received(&there, "photo.jpg");
    assert_eq!(std::fs::read(saved).unwrap(), bytes);
}

#[test]
fn three_share_one_connection() {
    let Some(server) = start() else { return };
    let code = new_nearby_code();
    let one = server.open(&server.device("one"), "one-in", Some(&code));
    let two = server.open(&server.device("two"), "two-in", Some(&code));
    let peer = only_peer(&one);
    one.connect(peer.clone()).unwrap();
    let asking = until(&two, "request", |state| {
        let peer = state
            .peers
            .iter()
            .find(|peer| peer.link == NearbyLink::Asks)?;
        Some(peer.id.clone())
    });
    two.connect(asking).unwrap();
    let id = connected(&one, 1);
    assert_eq!(connected(&two, 1), id);

    // Someone who was told the ID is let in by everyone.
    let three = server.open(&server.device("three"), "three-in", None);
    until(&three, "place", |state| {
        (!state.me.is_empty()).then_some(())
    });
    three.join_connection(id.clone()).unwrap();
    for rooms in [&one, &two, &three] {
        assert_eq!(connected(rooms, 2), id);
    }

    // No asking between them.
    let (path, bytes) = server.file("plan.pdf", 1_048_576);
    for peer in three.state().peers {
        three.send(peer.id, path.clone()).unwrap();
    }
    for rooms in [&one, &two] {
        assert_eq!(std::fs::read(received(rooms, "plan.pdf")).unwrap(), bytes);
    }

    // The others stay together when one leaves.
    two.leave_connection();
    connected(&one, 1);
    connected(&three, 1);
    three.stop();
    until(&one, "end", |state| {
        state.connection.is_none().then_some(())
    });
}

#[test]
fn a_wrong_id_lets_nobody_in() {
    let Some(server) = start() else { return };
    let rooms = server.open(&server.device("one"), "in", None);
    assert!(rooms.join_connection("ABC".into()).is_err());
    rooms.join_connection("ABCDEFGHJK".into()).unwrap();
    until(&rooms, "end of the search", |state| {
        (!state.joining && state.word_is_error).then_some(())
    });
    assert!(rooms.state().connection.is_none());
}
