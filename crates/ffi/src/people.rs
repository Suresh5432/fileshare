//! People this account agreed to exchange files with, and groups of them, as the server
//! keeps them (ADR 0015). Friends, and people in the same private group, become contacts of
//! this device, so that files go both ways. Who is known only from a public group, which any
//! friend of its admin can join, does not.

use super::*;
use login::unhex;
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::collections::{BTreeMap, BTreeSet};

/// Which contacts came from this list, and from where; those go when it no longer has them.
const ORIGINS: &str = "people-contacts";
type Origins = BTreeMap<String, String>;

/// Whose devices this one exchanged files with, by device ID, as the server said last.
const OWNERS: &str = "device-owners";
type Owners = BTreeMap<String, KnownOwner>;
/// How long an answer counts: a name or picture changes now and then, and someone without
/// an account may get one.
const OWNER_SECONDS: i64 = 86_400;
const NO_OWNER_SECONDS: i64 = 600;
/// As many as the history has room for.
const MAX_OWNERS: usize = 500;
/// The server answers for this many at once.
const OWNERS_AT_ONCE: usize = 50;

#[derive(Clone, Default, Serialize, Deserialize)]
struct KnownOwner {
    /// Missing for a device without an account that has a username.
    owner: Option<(String, String, Option<u16>)>,
    /// When the server was asked; 0 for never.
    asked_at: i64,
    /// What the device called itself when it was met. Anyone can claim any name.
    #[serde(default)]
    said: Option<String>,
    #[serde(default)]
    met_at: i64,
}

/// This account's username as `profile` gave it, after the account's ID.
const MY_NAME: &str = "my-username";

/// A name another device claims, fit to show: one line, not long, and without the marks that
/// turn the direction of the text around it.
pub(crate) fn claimed_name(name: &str) -> Option<String> {
    let shown: String = name
        .chars()
        .filter(|one| {
            !one.is_control()
                && !matches!(one, '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{2069}')
        })
        .take(40)
        .collect();
    let shown = shown.trim();
    (!shown.is_empty()).then(|| shown.to_owned())
}

fn keep_owners(engine: &ShareEngine, mut known: Owners) -> anyhow::Result<()> {
    while known.len() > MAX_OWNERS {
        let oldest = known
            .iter()
            .min_by_key(|(_, one)| one.asked_at.max(one.met_at))
            .map(|(id, _)| id.clone());
        if let Some(id) = oldest {
            known.remove(&id);
        }
    }
    engine.set_setting(OWNERS, &serde_json::to_string(&known)?)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, uniffi::Enum)]
#[serde(rename_all = "lowercase")]
pub enum PersonState {
    Friend,
    /// This account asked them.
    Asked,
    /// They ask this account.
    Asks,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct PersonInfo {
    /// The account's id in hex. A friend's is also the key of the chat with them.
    pub user_id: String,
    pub name: String,
    pub avatar: Option<u16>,
    pub state: PersonState,
    pub blocked: bool,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct GroupMember {
    pub user_id: String,
    pub name: String,
    pub avatar: Option<u16>,
    /// False while they were only invited.
    pub accepted: bool,
    pub is_admin: bool,
    pub is_me: bool,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct SharedGroup {
    pub group_id: String,
    pub name: String,
    /// False for an invitation this account has not answered.
    pub accepted: bool,
    pub is_admin: bool,
    /// The admin's friends can find and join it.
    pub public: bool,
    pub admin_only: bool,
    /// Whether this account can write and send files in it.
    pub can_write: bool,
    pub members: Vec<GroupMember>,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct PeopleInfo {
    /// Friends and open requests.
    pub people: Vec<PersonInfo>,
    pub groups: Vec<SharedGroup>,
    pub blocked: Vec<PersonInfo>,
    /// Whether others can find this account by its email address.
    pub findable: bool,
}

/// Someone from an address book who has an account.
#[derive(Debug, Clone, Deserialize, uniffi::Record)]
pub struct FoundPerson {
    pub contact: String,
    pub user_id: String,
    pub username: String,
    #[serde(default)]
    pub avatar: Option<u16>,
}

/// Someone met in a transfer who is no contact.
#[derive(Debug, Clone, uniffi::Record)]
pub struct MetPerson {
    pub device_id: Vec<u8>,
    /// Their account, once the server confirmed it. Without it `name` is only what their
    /// device says, which could be anybody's name.
    pub user_id: Option<String>,
    pub name: String,
    pub avatar: Option<u16>,
}

#[derive(Debug, Clone, Deserialize, uniffi::Record)]
pub struct PublicGroup {
    pub group_id: String,
    pub name: String,
    /// The username of its admin.
    pub admin: Option<String>,
    pub members: u32,
    pub admin_only: bool,
}

#[derive(Deserialize)]
struct Account {
    user_id: String,
    username: Option<String>,
    avatar: Option<u16>,
    state: Option<PersonState>,
    #[serde(default)]
    accepted: bool,
}

impl Account {
    fn name(&self) -> String {
        self.username
            .clone()
            .unwrap_or_else(|| format!("Account {}", self.user_id.get(..8).unwrap_or_default()))
    }
}

#[derive(Deserialize)]
struct Group {
    group_id: String,
    name: String,
    owner: String,
    accepted: bool,
    public: bool,
    admin_only: bool,
    members: Vec<Account>,
}

#[derive(Deserialize)]
struct Listed {
    people: Vec<Account>,
    groups: Vec<Group>,
    findable: bool,
    blocked: Vec<Account>,
}

#[derive(Deserialize)]
struct Asked {
    state: PersonState,
}

fn origins(engine: &ShareEngine) -> Origins {
    engine
        .setting(ORIGINS)
        .ok()
        .flatten()
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default()
}

fn owners(engine: &ShareEngine) -> Owners {
    engine
        .setting(OWNERS)
        .ok()
        .flatten()
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default()
}

/// Whether a contact is only there because of a group, and is no one's friend.
pub(crate) fn only_from_a_group(engine: &ShareEngine, contact: &Contact) -> bool {
    contact.user_id.is_some_and(|user| {
        origins(engine)
            .get(&hex(&user))
            .is_some_and(|from| from == "group")
    })
}

/// Whether a device belongs to a friend, or someone in a private group.
pub(crate) fn sent_by_people(engine: &ShareEngine, device: &[u8; 16]) -> bool {
    let contact = engine.contact_for_device(device).ok().flatten();
    contact
        .and_then(|contact| contact.user_id)
        .is_some_and(|user| origins(engine).contains_key(&hex(&user)))
}

pub(crate) fn user_bytes(user: &str) -> Result<[u8; 32], SharelyError> {
    unhex(user)
        .and_then(|bytes| bytes.try_into().ok())
        .ok_or_else(|| SharelyError::Operation("That is not an account.".into()))
}

/// An id that goes into a path.
fn path_id(id: &str, bytes: usize) -> Result<&str, SharelyError> {
    if unhex(id).is_some_and(|read| read.len() == bytes) {
        Ok(id)
    } else {
        Err(SharelyError::Operation("That id is not valid.".into()))
    }
}

fn percent(text: &str) -> String {
    text.bytes()
        .map(|byte| {
            if byte.is_ascii_alphanumeric() {
                char::from(byte).to_string()
            } else {
                format!("%{byte:02X}")
            }
        })
        .collect()
}

#[uniffi::export]
impl SharelyClient {
    /// Friends, requests and groups. Also brings this device's contacts in step with them.
    pub fn people(&self) -> Result<PeopleInfo, SharelyError> {
        let me = hex(&self.own_user_id()?);
        let listed: Listed = self.api("GET", "/v1/people", None)?;
        self.keep_contacts(&listed, &me)?;
        let is_blocked = |user: &str| listed.blocked.iter().any(|one| one.user_id == user);
        let person = |one: &Account, state| PersonInfo {
            user_id: one.user_id.clone(),
            name: one.name(),
            avatar: one.avatar,
            state,
            blocked: is_blocked(&one.user_id),
        };
        Ok(PeopleInfo {
            people: listed
                .people
                .iter()
                .filter_map(|one| Some(person(one, one.state?)))
                .collect(),
            groups: listed
                .groups
                .iter()
                .map(|group| SharedGroup {
                    group_id: group.group_id.clone(),
                    name: group.name.clone(),
                    accepted: group.accepted,
                    is_admin: group.owner == me,
                    public: group.public,
                    admin_only: group.admin_only,
                    can_write: group.accepted && (!group.admin_only || group.owner == me),
                    members: group
                        .members
                        .iter()
                        .map(|one| GroupMember {
                            user_id: one.user_id.clone(),
                            name: one.name(),
                            avatar: one.avatar,
                            accepted: one.accepted,
                            is_admin: one.user_id == group.owner,
                            is_me: one.user_id == me,
                        })
                        .collect(),
                })
                .collect(),
            blocked: listed
                .blocked
                .iter()
                .map(|one| person(one, PersonState::Friend))
                .collect(),
            findable: listed.findable,
        })
    }

    /// Ask someone to connect, by username or email address. `Friend` means that they had
    /// asked already.
    pub fn ask_person(&self, name: String) -> Result<PersonState, SharelyError> {
        let body = json!({ "name": name.trim().trim_start_matches('@') });
        let asked: Asked = self.api("POST", "/v1/people", Some(body))?;
        Ok(asked.state)
    }

    pub fn accept_person(&self, user_id: String) -> Result<(), SharelyError> {
        let user = path_id(&user_id, 32)?;
        self.api("POST", &format!("/v1/people/{user}/accept"), None)
    }

    /// Decline a request, take one back, or end a friendship and with it the chat.
    pub fn remove_person(&self, user_id: String) -> Result<(), SharelyError> {
        let user = path_id(&user_id, 32)?;
        self.api("DELETE", &format!("/v1/people/{user}"), None)
    }

    /// While someone is blocked, neither of the two reaches the other.
    pub fn set_blocked(&self, user_id: String, blocked: bool) -> Result<(), SharelyError> {
        let user = path_id(&user_id, 32)?;
        let method = if blocked { "PUT" } else { "DELETE" };
        self.api(method, &format!("/v1/people/{user}/block"), None)
    }

    pub fn set_findable(&self, findable: bool) -> Result<(), SharelyError> {
        let body = json!({ "findable": findable });
        self.api("PUT", "/v1/people/findable", Some(body))
    }

    /// Who of these email addresses has an account. They are sent to the server as they
    /// are, so only after the user asked for it.
    pub fn find_people(&self, contacts: Vec<String>) -> Result<Vec<FoundPerson>, SharelyError> {
        #[derive(Deserialize)]
        struct Found {
            people: Vec<FoundPerson>,
        }
        let body = json!({ "contacts": contacts });
        let found: Found = self.api("POST", "/v1/people/find", Some(body))?;
        Ok(found.people)
    }

    /// Whose devices these are, for people met in a transfer who are no contacts. Devices of
    /// this account and those nothing is known of are left out. Asks the server about new
    /// ones, and gives what is known if it cannot be reached.
    pub fn people_met(&self, device_ids: Vec<Vec<u8>>) -> Result<Vec<MetPerson>, SharelyError> {
        #[derive(Deserialize)]
        struct Found {
            people: Vec<Answer>,
        }
        #[derive(Deserialize)]
        struct Answer {
            device_id: String,
            user_id: String,
            username: String,
            avatar: Option<u16>,
        }
        let mut wanted: BTreeSet<String> = device_ids
            .iter()
            .filter(|id| id.len() == 16)
            .map(|id| hex(id))
            .collect();
        let now = i64::try_from(unix_now()).unwrap_or(i64::MAX);
        let mut known = {
            let engine = self.engine.lock().map_err(operation_error)?;
            if let Some(set) = engine.own_devices().map_err(operation_error)? {
                for id in set.active.values().map(|one| one.device_id) {
                    wanted.remove(&hex(&id));
                }
            }
            owners(&engine)
        };
        let ask: Vec<&String> = wanted
            .iter()
            .filter(|id| {
                known.get(*id).is_none_or(|one| {
                    let counts = if one.owner.is_some() {
                        OWNER_SECONDS
                    } else {
                        NO_OWNER_SECONDS
                    };
                    !(0..counts).contains(&(now - one.asked_at))
                })
            })
            .collect();
        let mut news = false;
        if self.own_user_id().is_ok() {
            for some in ask.chunks(OWNERS_AT_ONCE) {
                let body = json!({ "device_ids": some });
                let Ok(found) = self.api::<Found>("POST", "/v1/people/devices", Some(body)) else {
                    break;
                };
                let mut found: BTreeMap<String, Answer> = found
                    .people
                    .into_iter()
                    .map(|one| (one.device_id.clone(), one))
                    .collect();
                for id in some {
                    let owner = found
                        .remove(*id)
                        .map(|one| (one.user_id, one.username, one.avatar));
                    let one = known.entry((*id).clone()).or_default();
                    (one.owner, one.asked_at) = (owner, now);
                }
                news = true;
            }
        }
        let answer = wanted
            .iter()
            .filter_map(|id| {
                let one = known.get(id)?.clone();
                let device_id = unhex(id)?;
                Some(match one.owner {
                    Some((user_id, name, avatar)) => MetPerson {
                        device_id,
                        user_id: Some(user_id),
                        name,
                        avatar,
                    },
                    None => MetPerson {
                        device_id,
                        user_id: None,
                        name: one.said?,
                        avatar: None,
                    },
                })
            })
            .collect();
        if news {
            let engine = self.engine.lock().map_err(operation_error)?;
            // A name may have been told meanwhile.
            for (id, one) in owners(&engine) {
                let mine = known.entry(id).or_default();
                if one.met_at > mine.met_at {
                    (mine.said, mine.met_at) = (one.said, one.met_at);
                }
            }
            keep_owners(&engine, known).map_err(operation_error)?;
        }
        Ok(answer)
    }

    /// Start a group and invite friends to it. Returns its id.
    pub fn create_shared_group(
        &self,
        name: String,
        members: Vec<String>,
        public: bool,
        admin_only: bool,
    ) -> Result<String, SharelyError> {
        #[derive(Deserialize)]
        struct Created {
            group_id: String,
        }
        let body = json!({
            "name": name.trim(), "members": members, "public": public, "admin_only": admin_only,
        });
        let created: Created = self.api("POST", "/v1/groups", Some(body))?;
        Ok(created.group_id)
    }

    pub fn change_shared_group(
        &self,
        group_id: String,
        public: bool,
        admin_only: bool,
    ) -> Result<(), SharelyError> {
        let body = json!({ "public": public, "admin_only": admin_only });
        let group = path_id(&group_id, 16)?;
        self.api("PUT", &format!("/v1/groups/{group}"), Some(body))
    }

    pub fn invite_to_group(
        &self,
        group_id: String,
        members: Vec<String>,
    ) -> Result<(), SharelyError> {
        let body = json!({ "members": members });
        let group = path_id(&group_id, 16)?;
        self.api("POST", &format!("/v1/groups/{group}/members"), Some(body))
    }

    /// Accept an invitation, or join a public group.
    pub fn join_group(&self, group_id: String) -> Result<(), SharelyError> {
        let group = path_id(&group_id, 16)?;
        self.api("POST", &format!("/v1/groups/{group}/accept"), None)
    }

    /// Leave a group or decline its invitation, or as its admin take `user_id` out.
    #[uniffi::method(default(user_id = None))]
    pub fn leave_group(
        &self,
        group_id: String,
        user_id: Option<String>,
    ) -> Result<(), SharelyError> {
        let user = match user_id {
            Some(user) => user,
            None => hex(&self.own_user_id()?),
        };
        let (group, user) = (path_id(&group_id, 16)?, path_id(&user, 32)?);
        self.api(
            "DELETE",
            &format!("/v1/groups/{group}/members/{user}"),
            None,
        )
    }

    /// End a group for everyone, with its chat.
    pub fn delete_shared_group(&self, group_id: String) -> Result<(), SharelyError> {
        let group = path_id(&group_id, 16)?;
        self.api("DELETE", &format!("/v1/groups/{group}"), None)
    }

    /// Friends' public groups, whose names have `name` in them.
    pub fn public_groups(&self, name: String) -> Result<Vec<PublicGroup>, SharelyError> {
        #[derive(Deserialize)]
        struct Found {
            groups: Vec<PublicGroup>,
        }
        let path = format!("/v1/groups/public?name={}", percent(name.trim()));
        let found: Found = self.api("GET", &path, None)?;
        Ok(found.groups)
    }
}

impl SharelyClient {
    /// This device as it introduces itself to one nearby: under the account's username, so
    /// that people see who it is, or else under its own name.
    pub(crate) fn introduced(&self) -> Result<LocalDevice, SharelyError> {
        let keys = crypto::keys::DeviceKeys::from_seed(self.device.keys.to_seed().as_slice())
            .map_err(operation_error)?;
        let me = self.own_user_id().ok().map(|id| hex(&id));
        let engine = self.engine.lock().map_err(operation_error)?;
        let name = me
            .and_then(|me| {
                let kept = engine.setting(MY_NAME).ok().flatten()?;
                Some(kept.strip_prefix(&format!("{me} "))?.to_owned())
            })
            .unwrap_or_else(|| self.device.name.clone());
        Ok(LocalDevice { keys, name })
    }

    /// Keep this account's username, for `introduced`.
    pub(crate) fn keep_my_name(&self, name: Option<&str>) {
        let Ok(me) = self.own_user_id() else { return };
        if let Ok(engine) = self.engine.lock() {
            let text = name.map_or_else(String::new, |name| format!("{} {name}", hex(&me)));
            let _ = engine.set_setting(MY_NAME, &text);
        }
    }

    /// Keep what a device just met calls itself.
    pub(crate) fn keep_claimed_name(&self, peer: &proto::DeviceRecord) {
        let Some(said) = claimed_name(&peer.name) else {
            return;
        };
        if let Ok(engine) = self.engine.lock() {
            let mut known = owners(&engine);
            let one = known.entry(hex(&peer.device_id)).or_default();
            one.said = Some(said);
            one.met_at = i64::try_from(unix_now()).unwrap_or(i64::MAX);
            let _ = keep_owners(&engine, known);
        }
    }

    /// Fetch an account's devices and check them against what is known of it.
    pub(crate) fn devices_of(
        &self,
        user: &[u8; 32],
    ) -> Result<crypto::chain::DeviceSet, SharelyError> {
        let (chain, _) = self.server()?.fetch_chain(user).map_err(network_error)?;
        self.engine
            .lock()
            .map_err(operation_error)?
            .pin_chain(user, &chain)
            .map_err(operation_error)
    }

    fn keep_contacts(&self, listed: &Listed, me: &str) -> Result<(), SharelyError> {
        let mut wanted: BTreeMap<&str, (&Account, &str)> = BTreeMap::new();
        for group in listed
            .groups
            .iter()
            .filter(|one| one.accepted && !one.public)
        {
            for one in group.members.iter().filter(|one| one.accepted) {
                wanted.insert(&one.user_id, (one, "group"));
            }
        }
        for one in &listed.people {
            if one.state == Some(PersonState::Friend) {
                wanted.insert(&one.user_id, (one, "friend"));
            }
        }
        wanted.remove(me);
        // Nothing passes between the two while one is blocked, nearby either.
        for one in &listed.blocked {
            wanted.remove(one.user_id.as_str());
        }

        let (before, new) = {
            let engine = self.engine.lock().map_err(operation_error)?;
            let mut new = Vec::new();
            for (user, (one, _)) in &wanted {
                let id = user_bytes(user)?;
                if engine
                    .contact_for_account(&id)
                    .map_err(operation_error)?
                    .is_none()
                {
                    new.push((id, one.name()));
                }
            }
            (origins(&engine), new)
        };
        let mut after: Origins = before.clone();
        for (user, name) in new {
            // Someone whose devices cannot be verified now is tried again next time.
            if self
                .add_account_contact_with(name, user, Verification::FirstUse)
                .is_ok()
            {
                after.insert(hex(&user), String::new());
            }
        }
        let engine = self.engine.lock().map_err(operation_error)?;
        after.retain(|user, from| match wanted.get(user.as_str()) {
            Some((_, now)) => {
                *from = (*now).to_owned();
                true
            }
            None => {
                if let Some(contact) = user_bytes(user)
                    .ok()
                    .and_then(|id| engine.contact_for_account(&id).ok().flatten())
                {
                    let _ = engine.remove_contact(&contact.id);
                }
                false
            }
        });
        if after != before {
            let text = serde_json::to_string(&after).map_err(operation_error)?;
            engine
                .set_setting(ORIGINS, &text)
                .map_err(operation_error)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::claimed_name;

    #[test]
    fn a_claimed_name_is_made_fit_to_show() {
        assert_eq!(claimed_name(" mia\n").as_deref(), Some("mia"));
        assert_eq!(claimed_name("a\u{202e}b\u{200b}c").as_deref(), Some("abc"));
        assert_eq!(claimed_name(&"x".repeat(90)).unwrap().len(), 40);
        assert_eq!(claimed_name("\u{202e} \t"), None);
    }
}
