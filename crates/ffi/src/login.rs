//! Signing in with an email address or username and a password, as in the web account
//! (ADR 0013). The password opens the vault key, and that the key of a device already in the
//! account, which lets this one in. This device keeps neither: whenever the password is set
//! here, a new vault is made around this device's own key.

use super::*;
use crypto::keys::DeviceKeys;
use crypto::login::{self, LoginKeys};
use serde::Deserialize;
use serde_json::{Value, json};
use unicode_normalization::UnicodeNormalization;

/// The least characters in a password. Its strength is all that protects the boxes from
/// someone who has copied the server's database.
const PASSWORD_LENGTH: usize = 10;

/// The names an account can be signed in to with.
#[derive(Debug, uniffi::Record)]
pub struct LoginInfo {
    pub username: String,
    pub email: String,
}

#[derive(Deserialize)]
struct Options {
    email_codes: bool,
}

#[derive(Deserialize)]
struct Salt {
    salt: String,
}

/// Set while this device is signed out but still the one whose key the password opens.
const PARKED: &str = "login.parked";

#[derive(Deserialize)]
struct Claimed {
    claimed: bool,
}

#[derive(Deserialize)]
struct Opened {
    lock: String,
    sealed_key: String,
}

#[derive(Deserialize)]
struct ResetVault {
    vault_id: String,
    vault_key: String,
    sealed_key: String,
}

#[derive(Deserialize)]
struct LoginRecord {
    username: String,
    contact: String,
    salt: String,
    key_device: String,
}

fn refuse<T>(text: &str) -> Result<T, SharelyError> {
    Err(SharelyError::Operation(text.into()))
}

fn read_username(typed: &str) -> Result<String, SharelyError> {
    let username = typed.trim().to_lowercase();
    let first = username.bytes().next();
    let fits = (3..=30).contains(&username.len())
        && first.is_some_and(|byte| byte.is_ascii_alphanumeric())
        && username.bytes().any(|byte| byte.is_ascii_lowercase())
        && username.bytes().all(|byte| {
            byte.is_ascii_lowercase() || byte.is_ascii_digit() || b"._-".contains(&byte)
        });
    if fits {
        Ok(username)
    } else {
        refuse(
            "A username is 3 to 30 letters, digits, dots, dashes or underscores, with at least one letter.",
        )
    }
}

fn read_email(typed: &str) -> Result<String, SharelyError> {
    let email = typed.trim().to_lowercase();
    let fits = email.len() <= 254
        && !email.contains(char::is_whitespace)
        && email.split_once('@').is_some_and(|(name, domain)| {
            !name.is_empty()
                && !domain.contains('@')
                && domain.contains('.')
                && domain.split('.').all(|part| !part.is_empty())
        });
    if fits {
        Ok(email)
    } else {
        refuse("Type an email address, like name@example.com.")
    }
}

/// Either of the two names an account goes by.
fn read_name(typed: &str) -> Result<String, SharelyError> {
    match typed.trim() {
        "" => refuse("Type your email address or username."),
        name if name.contains('@') => read_email(name),
        name => read_username(name),
    }
}

/// The same characters can be typed in more than one way; make them one.
fn plain_password(typed: &str) -> Zeroizing<String> {
    Zeroizing::new(typed.nfkc().collect())
}

/// `names` are what the account goes by, which someone guessing would try first.
fn read_new_password(typed: &str, names: &[&str]) -> Result<Zeroizing<String>, SharelyError> {
    let password = plain_password(typed);
    if password.chars().count() < PASSWORD_LENGTH {
        return refuse("Use at least 10 characters for the password.");
    }
    let lower = Zeroizing::new(password.to_lowercase());
    let guessed = names
        .iter()
        .filter_map(|name| name.split('@').next())
        .any(|name| name.len() > 2 && lower.contains(name));
    let different: std::collections::HashSet<char> = password.chars().collect();
    if guessed || different.len() < 4 {
        return refuse("That password is too easy to guess.");
    }
    Ok(password)
}

/// The six digits of an emailed code.
fn read_code(typed: &str) -> Result<String, SharelyError> {
    let code: String = typed
        .chars()
        .filter(|one| !one.is_whitespace() && *one != '-')
        .collect();
    if code.len() == 6 && code.bytes().all(|byte| byte.is_ascii_digit()) {
        Ok(code)
    } else {
        refuse("Type the 6 digits from the email.")
    }
}

fn password_keys(salt: &str, password: &str) -> Result<LoginKeys, SharelyError> {
    let salt = unhex(salt)
        .and_then(|salt| salt.try_into().ok())
        .ok_or_else(|| damaged("answer"))?;
    login::login_keys(&salt, password.as_bytes()).ok_or_else(|| {
        SharelyError::Operation("This device could not prepare the password.".into())
    })
}

fn damaged(what: &str) -> SharelyError {
    SharelyError::Operation(format!("The server's {what} is damaged."))
}

fn seal(key: &[u8; 32], purpose: &[u8], plain: &[u8]) -> String {
    let random = crypto::random_key();
    let nonce = random[..login::NONCE_LEN]
        .try_into()
        .expect("a nonce is shorter than a key");
    hex(&login::seal(key, purpose, nonce, plain))
}

fn open(key: &[u8; 32], purpose: &[u8], sealed: &str) -> Result<Zeroizing<Vec<u8>>, SharelyError> {
    unhex(sealed)
        .and_then(|sealed| login::open(key, purpose, &sealed))
        .ok_or_else(|| damaged("copy of this account's key"))
}

/// The vault key locked with a password's keys, as the server stores it.
fn lock_vault(vault: &[u8; 32], keys: &LoginKeys) -> Value {
    json!({ "proof": hex(&*keys.proof), "sealed": seal(&keys.lock, b"vault", vault) })
}

/// Everything the server stores for a login, around the device with these keys.
fn new_login(
    keys: &DeviceKeys,
    user: &[u8; 32],
    [email, username, password]: [&str; 3],
    code: Option<&str>,
    codes: bool,
) -> Result<Value, SharelyError> {
    let (email, username) = (read_email(email)?, read_username(username)?);
    let password = read_new_password(password, &[&username, &email])?;
    let vault = Zeroizing::new(crypto::random_key());
    let salt = hex(&crypto::random_key()[..login::SALT_LEN]);
    let kept = Zeroizing::new([keys.to_seed().as_slice(), user].concat());
    let mut login = json!({
        "username": username,
        "contact": email,
        "salt": salt,
        "vault_id": hex(&crypto::random_key()[..16]),
        "password": lock_vault(&vault, &password_keys(&salt, &password)?),
        "sealed_key": seal(&vault, b"key", &kept),
    });
    if codes {
        // What lets an emailed code set another password later.
        login["vault_key"] = json!(hex(&*vault));
        if let Some(code) = code {
            login["code"] = json!(read_code(code)?);
        }
    }
    Ok(login)
}

#[uniffi::export]
impl SharelyClient {
    /// Send a code to the address for a new account, after checking what was typed. False
    /// if this server sends none; then the account is made without one.
    pub fn send_sign_up_code(
        &self,
        email: String,
        username: String,
        password: String,
    ) -> Result<bool, SharelyError> {
        let (email, username) = (read_email(&email)?, read_username(&username)?);
        read_new_password(&password, &[&username, &email])?;
        let server = self.server()?;
        if !sends_codes(&server)? {
            return Ok(false);
        }
        let _: Value = server
            .anonymous(
                "POST",
                "/v1/auth/confirm",
                Some(json!({ "contact": email, "username": username })),
            )
            .map_err(network_error)?;
        Ok(true)
    }

    /// Start an account with this device as its first one, and an email address, username
    /// and password that open it on others, in the web pages too.
    pub fn create_account_with_password(
        &self,
        email: String,
        username: String,
        password: String,
        code: Option<String>,
    ) -> Result<AccountInfo, SharelyError> {
        self.check_no_account()?;
        let server = self.server()?;
        let first = crypto::chain::genesis(&self.device.keys, &self.device.name, unix_now())
            .map_err(operation_error)?;
        let user = crypto::chain::entry_hash(&first).map_err(operation_error)?;
        let login = new_login(
            &self.device.keys,
            &user,
            [&email, &username, &password],
            code.as_deref(),
            sends_codes(&server)?,
        )?;
        let entry = proto::encode(&first).map_err(operation_error)?;
        self.start_notices(&user)?;
        let _: Value = server
            .anonymous(
                "POST",
                "/v1/accounts",
                Some(json!({ "chain": [hex(&entry)], "login": login })),
            )
            .map_err(network_error)?;
        self.set_own_chain(vec![entry])?;
        self.mark_registered(&server)?;
        self.refresh_account()
    }

    /// Make this device one of an account's, with either of its names and its password.
    /// `LimitReached` means that the plan allows no more devices: `devices_with_password`
    /// lists them, and `replace` names the one to remove.
    pub fn sign_in_with_password(
        &self,
        name: String,
        password: String,
        replace: Option<Vec<u8>>,
    ) -> Result<AccountInfo, SharelyError> {
        self.check_no_account()?;
        let (keeper, user) = self.unlock(&name, &password)?;
        self.enter(&keeper, user, replace)
    }

    /// The account's devices that can make room, for someone who knows its password.
    pub fn devices_with_password(
        &self,
        name: String,
        password: String,
    ) -> Result<Vec<AccountDeviceInfo>, SharelyError> {
        let (keeper, user) = self.unlock(&name, &password)?;
        let mut devices = keeper.join_account(user.to_vec())?.devices;
        // The one that the password opens lets the others in, so it stays.
        devices.retain(|one| !one.is_this_device);
        Ok(devices)
    }

    /// Email a code that sets a forgotten password, if there is an account with this name.
    pub fn send_reset_code(&self, name: String) -> Result<(), SharelyError> {
        let name = read_name(&name)?;
        let server = self.server()?;
        if !sends_codes(&server)? {
            return refuse(
                "Codes cannot be sent right now. On a device that is still signed in, set a new password.",
            );
        }
        let _: Value = server
            .anonymous("POST", "/v1/auth/forgot", Some(json!({ "name": name })))
            .map_err(network_error)?;
        Ok(())
    }

    /// Set a new password with an emailed code, and sign this device in.
    pub fn reset_password(
        &self,
        name: String,
        code: String,
        password: String,
    ) -> Result<AccountInfo, SharelyError> {
        self.check_no_account()?;
        let name = read_name(&name)?;
        // Checked before the code is used up.
        read_new_password(&password, &[&name])?;
        let opened: ResetVault = self
            .server()?
            .anonymous(
                "POST",
                "/v1/auth/reset",
                Some(json!({ "name": name, "code": read_code(&code)? })),
            )
            .map_err(network_error)?;
        let vault = unhex(&opened.vault_key)
            .and_then(|key| <[u8; 32]>::try_from(key).ok())
            .map(Zeroizing::new)
            .ok_or_else(|| damaged("answer"))?;
        let (keeper, user) = self.keeper(&vault, &opened.sealed_key)?;
        let login = keeper
            .login()?
            .ok_or_else(|| damaged("copy of this account's sign-in"))?;
        let password = read_new_password(&password, &[&login.username, &login.contact])?;
        let _: Value = keeper
            .server()?
            .authorized(
                &keeper.device.keys,
                "PATCH",
                "/v1/login",
                Some(json!({
                    "vault_id": opened.vault_id,
                    "password": lock_vault(&vault, &password_keys(&login.salt, &password)?),
                })),
            )
            .map_err(network_error)?;
        self.enter(&keeper, user, None)
    }

    /// The names this account is signed in to with, or nothing while it has no password.
    pub fn login_info(&self) -> Result<Option<LoginInfo>, SharelyError> {
        Ok(self.login()?.map(|login| LoginInfo {
            username: login.username,
            email: login.contact,
        }))
    }

    /// Send a code to an address that this account is to be signed in to with. False if the
    /// server sends none, or if the account has that address already.
    pub fn send_email_code(&self, email: String) -> Result<bool, SharelyError> {
        let email = read_email(&email)?;
        let server = self.server()?;
        let known = self.login()?.is_some_and(|login| login.contact == email);
        if known || !sends_codes(&server)? {
            return Ok(false);
        }
        let _: Value = server
            .authorized(
                &self.device.keys,
                "POST",
                "/v1/login/confirm",
                Some(json!({ "contact": email })),
            )
            .map_err(network_error)?;
        Ok(true)
    }

    /// Give the account an email address, username and password, in place of any it has.
    /// `code` is needed for an address that `send_email_code` sent one to.
    pub fn set_login(
        &self,
        email: String,
        username: String,
        password: String,
        code: Option<String>,
    ) -> Result<(), SharelyError> {
        let server = self.server()?;
        let login = new_login(
            &self.device.keys,
            &self.own_user_id()?,
            [&email, &username, &password],
            code.as_deref(),
            sends_codes(&server)?,
        )?;
        let _: Value = server
            .authorized(&self.device.keys, "PUT", "/v1/login", Some(login))
            .map_err(network_error)?;
        Ok(())
    }

    /// Sign in with another email address from now on. `code` is as in `set_login`.
    pub fn change_email(
        &self,
        email: String,
        password: String,
        code: Option<String>,
    ) -> Result<(), SharelyError> {
        let Some(login) = self.login()? else {
            return refuse("This account has no password yet. Set one first.");
        };
        // Or a mistyped password would become the new one.
        self.unlock(&login.username, &password)?;
        self.set_login(email, login.username, password, code)
    }

    /// Whether `sign_out` asks for the password: not on the device whose key the password
    /// opens, which only steps aside.
    pub fn sign_out_needs_password(&self) -> Result<bool, SharelyError> {
        let me = self.device.keys.public().device_id();
        Ok(!self
            .login()?
            .is_some_and(|login| login.key_device == hex(&me)))
    }

    /// Take this device out of the account, which its password can bring back. Contacts,
    /// received files and notes stay here. `password` is not looked at where
    /// `sign_out_needs_password` says so.
    pub fn sign_out(&self, password: String) -> Result<(), SharelyError> {
        let me = self.device.keys.public().device_id();
        let Some(login) = self.login()? else {
            return refuse(
                "This account has no password yet, so nothing could bring this device back. Set one first.",
            );
        };
        if login.key_device == hex(&me) {
            // Its key lets the others in, so it stays in the account, and the server notes
            // that nobody uses it now.
            let _: Value = self
                .server()?
                .authorized(&self.device.keys, "POST", "/v1/login/park", None)
                .map_err(network_error)?;
            let user = self.own_user_id()?;
            let engine = self.engine.lock().map_err(operation_error)?;
            engine
                .set_setting(PARKED, &hex(&user))
                .map_err(operation_error)?;
        } else {
            let (keeper, user) = self.unlock(&login.username, &password)?;
            keeper.join_account(user.to_vec())?;
            keeper.sync_documents(0)?;
            keeper.revoke_device(me.to_vec())?;
            keeper.sync_documents(0)?;
        }
        self.server()?.sign_out();
        self.forget_chats();
        let engine = self.engine.lock().map_err(operation_error)?;
        crate::keep_links(&engine, &self.device, &[])?;
        engine.forget_own_account().map_err(operation_error)
    }
}

fn sends_codes(server: &sharely_net::ServerClient) -> Result<bool, SharelyError> {
    let options: Options = server
        .anonymous("GET", "/v1/auth/options", None)
        .map_err(network_error)?;
    Ok(options.email_codes)
}

impl SharelyClient {
    fn check_no_account(&self) -> Result<(), SharelyError> {
        if self.own_account()?.is_some() {
            return refuse("This device is already in an account.");
        }
        Ok(())
    }

    /// The server still lets a device in that was signed out but keeps the account's key.
    /// Nothing of the account is shown on it meanwhile.
    pub(crate) fn check_not_parked(&self) -> Result<(), SharelyError> {
        let engine = self.engine.lock().map_err(operation_error)?;
        if engine.own_devices().map_err(operation_error)?.is_none()
            && engine
                .setting(PARKED)
                .map_err(operation_error)?
                .is_some_and(|user| !user.is_empty())
        {
            return refuse("You are signed out.");
        }
        Ok(())
    }

    fn login(&self) -> Result<Option<LoginRecord>, SharelyError> {
        self.server()?
            .authorized(&self.device.keys, "GET", "/v1/login", None)
            .map_err(network_error)
    }

    /// Refuse to remove the device whose key the account's password opens: nobody could sign
    /// in with it any more.
    pub(crate) fn check_not_key_device(&self, device: &[u8; 16]) -> Result<(), SharelyError> {
        let me = self.device.keys.public().device_id();
        if *device != me
            && self
                .login()?
                .is_some_and(|login| login.key_device == hex(device))
        {
            return refuse(
                "The account's password opens that device's key. Set the password again on this device first, then remove it.",
            );
        }
        Ok(())
    }

    /// Prove the password. Returns the device that can let this one in, and the account.
    fn unlock(&self, name: &str, password: &str) -> Result<(Self, [u8; 32]), SharelyError> {
        let name = read_name(name)?;
        let server = self.server()?;
        let salt: Salt = server
            .anonymous("POST", "/v1/auth/salt", Some(json!({ "name": name })))
            .map_err(network_error)?;
        let keys = password_keys(&salt.salt, &plain_password(password))?;
        let opened: Opened = server
            .anonymous(
                "POST",
                "/v1/auth/login",
                Some(json!({ "name": name, "proof": hex(&*keys.proof) })),
            )
            .map_err(network_error)?;
        let vault: [u8; 32] = open(&keys.lock, b"vault", &opened.lock)?
            .as_slice()
            .try_into()
            .map_err(|_| damaged("copy of this account's key"))?;
        self.keeper(&Zeroizing::new(vault), &opened.sealed_key)
    }

    /// Act as the device whose key is in the vault. The account's id was sealed with it, so
    /// the server cannot name another. Nothing of it is written to disk.
    fn keeper(&self, vault: &[u8; 32], sealed: &str) -> Result<(Self, [u8; 32]), SharelyError> {
        let plain = open(vault, b"key", sealed)?;
        let (seed, user) = plain
            .split_at_checked(64)
            .ok_or_else(|| damaged("copy of this account's key"))?;
        let user = user
            .try_into()
            .map_err(|_| damaged("copy of this account's key"))?;
        let keys = DeviceKeys::from_seed(seed).map_err(operation_error)?;
        let engine = ShareEngine::open(":memory:").map_err(operation_error)?;
        let device = engine.act_as(keys).map_err(operation_error)?;
        let keeper = Self {
            database: ":memory:".into(),
            engine: Mutex::new(engine),
            device,
            recent_peers: Mutex::default(),
            server: Mutex::default(),
            uploader: Mutex::default(),
            internet_mode: Mutex::new(InternetMode::Relayed),
            chat: Mutex::default(),
            inbox_names: Mutex::default(),
            inbox_strangers: Mutex::default(),
        };
        keeper.connect_server(self.server()?.base_url().to_owned())?;
        Ok((keeper, user))
    }

    /// Have `keeper` add this device to its account, with the notes and folders stored
    /// there sealed again so that this device can read them.
    fn enter(
        &self,
        keeper: &Self,
        user: [u8; 32],
        replace: Option<Vec<u8>>,
    ) -> Result<AccountInfo, SharelyError> {
        let account = keeper.join_account(user.to_vec())?;
        let me = self.device.keys.public().device_id();
        let parked = |engine: &ShareEngine| engine.setting(PARKED).map_err(operation_error);
        let was_parked = parked(&*self.engine.lock().map_err(operation_error)?)?;
        if keeper.device.keys.public().device_id() == me
            && was_parked.is_some_and(|user_id| user_id == hex(&user))
        {
            // This device was signed out here. A browser that signed in since may be using
            // its key, and two of them would take each other's files.
            let claimed: Claimed = keeper
                .server()?
                .authorized(&keeper.device.keys, "POST", "/v1/login/claim", None)
                .map_err(network_error)?;
            if !claimed.claimed {
                return refuse(
                    "A browser took this device's place in the account when it signed in. Sign out there first, then sign in here.",
                );
            }
            let engine = self.engine.lock().map_err(operation_error)?;
            engine.set_setting(PARKED, "").map_err(operation_error)?;
        }
        // Here already, after an answer that was lost or while the server holds its place.
        if !account.devices.iter().any(|one| one.device_id == me) {
            keeper.sync_documents(0)?;
            if let Some(device) = replace {
                keeper.revoke_device(device)?;
            }
            keeper.approve_device(self.join_request(user.to_vec())?)?;
            keeper.sync_documents(0)?;
        }
        self.join_account(user.to_vec())
    }
}

pub(crate) fn unhex(text: &str) -> Option<Vec<u8>> {
    sharely_net::unhex(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_typed_is_checked_as_on_the_web() {
        assert_eq!(read_username(" Mia.K ").unwrap(), "mia.k");
        for bad in ["ab", "123", ".mia", "mi a", &"m".repeat(31)] {
            assert!(read_username(bad).is_err(), "{bad}");
        }
        assert_eq!(read_name("Mia@Example.com").unwrap(), "mia@example.com");
        for bad in ["mia@", "mia@example", "@example.com", "a@b@c.de", "a@.com"] {
            assert!(read_email(bad).is_err(), "{bad}");
        }
        assert_eq!(read_code("123-4 56").unwrap(), "123456");
        assert!(read_code("12345").is_err());
        assert!(read_new_password("short", &[]).is_err());
        assert!(read_new_password("aaaaaaaaaaaa", &[]).is_err());
        assert!(read_new_password("Mia.k is great", &["mia.k"]).is_err());
        // One character typed in two ways is the same password.
        let typed = |text| read_new_password(text, &["mia"]).unwrap().to_string();
        assert_eq!(typed("cafe\u{301} au lait"), typed("caf\u{e9} au lait"));
    }
}
