//! People this account agreed to exchange files with, and groups of them, as the server
//! keeps them (ADR 0015). Friends, and people in the same private group, become contacts of
//! this device, so that files go both ways. Who is known only from a public group, which any
//! friend of its admin can join, does not.

use super::*;
use login::unhex;
use serde::Deserialize;
use serde_json::json;
use std::collections::BTreeMap;

/// Which contacts came from this list, and from where; those go when it no longer has them.
const ORIGINS: &str = "people-contacts";
type Origins = BTreeMap<String, String>;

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
