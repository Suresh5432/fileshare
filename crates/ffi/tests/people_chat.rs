//! Accounts with a password, friends, groups, chats and profiles through the facade,
//! against the real server. Set TEST_DATABASE_URL to run; without it they pass unrun.

use sharely_ffi::{
    ChatInfo, ChatSettings, PersonState, SharelyClient, SharelyError, StickerPicture,
};
use sharely_server::{AppState, migrate, router};
use std::sync::Arc;

const PASSWORD: &str = "correct horse battery";

struct Server {
    _runtime: tokio::runtime::Runtime,
    url: String,
    folder: std::path::PathBuf,
    /// Makes names that no other run has.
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
            .max_connections(5)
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
    static COUNT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let count = COUNT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let run = format!("{:x}{count}", nanos % 0xff_ffff_ffff);
    let folder = std::env::temp_dir().join(format!("sharely-people-{run}"));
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

    fn username(&self, name: &str) -> String {
        format!("{name}-{}", self.run)
    }

    fn account(&self, name: &str) -> Arc<SharelyClient> {
        let client = self.device(name);
        let username = self.username(name);
        client
            .create_account_with_password(
                format!("{username}@example.com"),
                username,
                PASSWORD.into(),
                None,
            )
            .unwrap();
        client
    }

    fn befriend(&self, asker: &SharelyClient, other: &SharelyClient, name: &str) {
        let state = asker.ask_person(self.username(name)).unwrap();
        assert_eq!(state, PersonState::Asked);
        let asks = other.people().unwrap().people;
        let request = asks
            .iter()
            .find(|one| one.state == PersonState::Asks)
            .unwrap();
        other.accept_person(request.user_id.clone()).unwrap();
    }

    fn file(&self, name: &str, bytes: &[u8]) -> String {
        let path = self.folder.join(name);
        std::fs::write(&path, bytes).unwrap();
        path.to_string_lossy().into_owned()
    }

    fn folder(&self, name: &str) -> String {
        self.folder.join(name).to_string_lossy().into_owned()
    }
}

fn only_chat(client: &SharelyClient) -> ChatInfo {
    let mut chats = client.chats().unwrap().chats;
    assert_eq!(chats.len(), 1);
    chats.remove(0)
}

fn refused<T: std::fmt::Debug>(result: Result<T, SharelyError>, words: &str) {
    let error = result.unwrap_err().to_string();
    assert!(error.contains(words), "{error}");
}

#[test]
fn a_password_opens_the_account_on_another_device() {
    let Some(server) = start() else { return };
    let laptop = server.account("mia");
    let username = server.username("mia");
    let login = laptop.login_info().unwrap().unwrap();
    assert_eq!(login.username, username);
    assert!(!laptop.send_email_code(login.email.clone()).unwrap());

    let phone = server.device("mia-phone");
    let wrong = phone.sign_in_with_password(username.clone(), "not the password".into(), None);
    assert!(wrong.is_err());
    assert!(phone.own_account().unwrap().is_none());
    // By its email address, however it is written.
    let account = phone
        .sign_in_with_password(login.email.to_uppercase(), PASSWORD.into(), None)
        .unwrap();
    assert_eq!(account.devices.len(), 2);
    assert_eq!(account.user_id, laptop.refresh_account().unwrap().user_id);
    refused(
        phone.sign_in_with_password(username.clone(), PASSWORD.into(), None),
        "already",
    );

    // The one whose key the password opens cannot be removed, but steps aside and returns.
    let laptop_id = laptop.device_info().device_id;
    refused(phone.revoke_device(laptop_id), "Set the password again");
    assert!(phone.sign_out_needs_password().unwrap());
    assert!(!laptop.sign_out_needs_password().unwrap());
    laptop.sign_out(String::new()).unwrap();
    assert!(laptop.own_account().unwrap().is_none());
    // The server would still let it in, but it shows nothing of the account.
    refused(laptop.chats(), "no account");
    refused(laptop.profile(), "signed out");
    assert!(laptop.own_account().unwrap().is_none());
    assert_eq!(phone.refresh_account().unwrap().devices.len(), 2);
    laptop
        .sign_in_with_password(username.clone(), PASSWORD.into(), None)
        .unwrap();
    assert_eq!(laptop.refresh_account().unwrap().devices.len(), 2);
    let others = phone
        .devices_with_password(username.clone(), PASSWORD.into())
        .unwrap();
    assert_eq!(others.len(), 1);
    assert_eq!(others[0].device_id, phone.device_info().device_id);

    // The other one can, and comes back as a device that was removed cannot.
    phone.sign_out(PASSWORD.into()).unwrap();
    assert!(phone.own_account().unwrap().is_none());
    assert_eq!(laptop.refresh_account().unwrap().devices.len(), 1);

    // Another password, in place of the first.
    let changed = "a rather different one";
    let email = format!("other-{}", login.email);
    assert!(
        laptop
            .change_email(email.clone(), changed.into(), None)
            .is_err()
    );
    laptop
        .change_email(email.clone(), PASSWORD.into(), None)
        .unwrap();
    laptop
        .set_login(email, username.clone(), changed.into(), None)
        .unwrap();
    let tablet = server.device("mia-tablet");
    assert!(
        tablet
            .sign_in_with_password(username.clone(), PASSWORD.into(), None)
            .is_err()
    );
    tablet
        .sign_in_with_password(username, changed.into(), None)
        .unwrap();
}

#[test]
fn friends_write_react_and_send_files() {
    let Some(server) = start() else { return };
    let (mia, leo) = (server.account("mia"), server.account("leo"));
    server.befriend(&mia, &leo, "leo");
    let (to_leo, to_mia) = (only_chat(&mia), only_chat(&leo));
    assert_eq!(to_leo.name, server.username("leo"));
    // A friend is a contact too, so files go the usual ways.
    assert_eq!(mia.list_contacts().unwrap().len(), 1);

    let before = leo.chat_news(0, String::new()).unwrap();
    mia.send_chat_text(to_leo.key.clone(), " Hello Leo ".into())
        .unwrap();
    let news = leo.chat_news(before.newest, before.mark.clone()).unwrap();
    assert!(news.newest > before.newest);
    let chat = only_chat(&leo);
    assert_eq!((chat.unread, chat.newest), (1, news.newest));
    assert_eq!(chat.last.unwrap().text.as_deref(), Some("Hello Leo"));

    // Seen, an answer with a sticker of each kind, a reaction, an edit.
    leo.mark_chat_read(to_mia.key.clone(), news.newest).unwrap();
    assert_eq!(only_chat(&mia).seen, news.newest);
    let own = leo
        .add_own_sticker(
            [&[0xFF, 0xD8, 0xFF][..], &[1; 90]].concat(),
            Some("Ha".into()),
        )
        .unwrap();
    assert_eq!(leo.own_stickers().unwrap(), vec![own.clone()]);
    let pip = StickerPicture {
        id: Some("haha".into()),
        ..StickerPicture::default()
    };
    leo.send_chat_sticker(to_mia.key.clone(), pip).unwrap();
    leo.send_chat_sticker(to_mia.key.clone(), own.clone())
        .unwrap();
    let page = leo.chat_messages(to_mia.key.clone(), None).unwrap();
    let hello = &page.messages[0];
    leo.react_to_message(
        to_mia.key.clone(),
        hello.message_id.clone(),
        Some("❤️".into()),
    )
    .unwrap();
    mia.edit_chat_message(
        to_leo.key.clone(),
        hello.message_id.clone(),
        "Hello again".into(),
    )
    .unwrap();
    for (who, key) in [(&mia, &to_leo.key), (&leo, &to_mia.key)] {
        let page = who.chat_messages(key.clone(), None).unwrap();
        assert!(!page.more);
        let [first, second, third] = &page.messages[..] else {
            panic!("{page:?}")
        };
        assert_eq!(first.text.as_deref(), Some("Hello again"));
        assert!(first.edited);
        assert_eq!(first.at_unix, hello.at_unix);
        assert_eq!(first.reactions[0].emoji, "❤️");
        assert_eq!(first.mine, first.reactions[0].name != "You");
        assert_eq!(second.sticker.as_ref().unwrap().id.as_deref(), Some("haha"));
        assert_eq!(third.sticker, Some(own.clone()));
    }

    // Files are saved as they come, those that waited before only when asked for.
    let source = server.file("plan.txt", b"the plan");
    mia.send_chat_file(to_leo.key.clone(), source.clone(), 65536, None)
        .unwrap();
    let saved = server.folder("leo-files");
    assert!(leo.chat_files_to_save().unwrap().is_empty());
    let file = |who: &SharelyClient| {
        let page = who.chat_messages(to_mia.key.clone(), None).unwrap();
        page.messages.last().unwrap().clone()
    };
    let message = file(&leo);
    let waiting = message.file.unwrap();
    assert_eq!((waiting.name.as_str(), waiting.size_bytes), ("plan.txt", 8));
    let received = leo
        .receive_chat_file(
            message.sender,
            waiting.waiting_share.unwrap(),
            saved.clone(),
            None,
        )
        .unwrap();
    assert_eq!(std::fs::read(&received.path).unwrap(), b"the plan");
    let now = file(&leo).file.unwrap();
    assert_eq!(now.saved_path, Some(received.path));
    assert!(now.waiting_share.is_none());
    mia.send_chat_file(to_leo.key.clone(), source.clone(), 65536, None)
        .unwrap();
    let alone = leo.chat_files_to_save().unwrap();
    assert_eq!(alone.len(), 1);
    let received = leo
        .receive_from_mailbox(alone[0].clone(), saved, None)
        .unwrap();
    assert_eq!(received.file_name, "plan.txt");
    leo.set_chat_settings(ChatSettings {
        save_files: false,
        muted: vec![to_mia.key.clone()],
        ..leo.chat_settings().unwrap()
    })
    .unwrap();
    assert!(only_chat(&leo).muted);
    mia.send_chat_file(to_leo.key.clone(), source, 65536, None)
        .unwrap();
    assert!(leo.chat_files_to_save().unwrap().is_empty());

    // Deleted for everyone, with the file that still waited.
    let page = mia.chat_messages(to_leo.key.clone(), None).unwrap();
    let last = page.messages.last().unwrap().message_id.clone();
    let inbox = leo.mailbox_inbox().unwrap();
    assert_eq!(inbox.len(), 1);
    assert_eq!(inbox[0].file_name.as_deref(), Some("plan.txt"));
    mia.delete_chat_message(last, true).unwrap();
    assert!(leo.mailbox_inbox().unwrap().is_empty());
    assert!(file(&leo).deleted);
    leo.clear_chat(to_mia.key.clone()).unwrap();
    assert!(only_chat(&leo).last.is_none());
    assert!(only_chat(&mia).last.is_some());

    // Blocked: neither reaches the other, and the contact is gone until it ends.
    leo.set_blocked(to_mia.key.clone(), true).unwrap();
    assert!(leo.people().unwrap().people[0].blocked);
    assert!(leo.list_contacts().unwrap().is_empty());
    refused(
        leo.send_chat_text(to_mia.key.clone(), "Hi".into()),
        "blocked",
    );
    assert!(mia.send_chat_text(to_leo.key.clone(), "Hi".into()).is_err());
    leo.set_blocked(to_mia.key.clone(), false).unwrap();
    leo.send_chat_text(to_mia.key.clone(), "Hi".into()).unwrap();
    mia.remove_person(to_leo.key).unwrap();
    assert!(mia.chats().unwrap().chats.is_empty());
    assert!(mia.list_contacts().unwrap().is_empty());
}

#[test]
fn a_new_device_reads_what_is_written_from_then_on() {
    let Some(server) = start() else { return };
    let (mia, leo) = (server.account("mia"), server.account("leo"));
    server.befriend(&mia, &leo, "leo");
    let (to_leo, to_mia) = (only_chat(&mia).key, only_chat(&leo).key);
    mia.send_chat_text(to_leo.clone(), "Before".into()).unwrap();
    let phone = server.device("leo-phone");
    phone
        .sign_in_with_password(server.username("leo"), PASSWORD.into(), None)
        .unwrap();
    // Leo's new phone writes, and Mia learns of it from Leo's chain.
    phone
        .send_chat_text(to_mia.clone(), "From my phone".into())
        .unwrap();
    mia.send_chat_text(to_leo.clone(), "Nice".into()).unwrap();
    let texts = |who: &SharelyClient, key: &String| {
        let page = who.chat_messages(key.clone(), None).unwrap();
        page.messages
            .into_iter()
            .map(|one| one.text)
            .collect::<Vec<_>>()
    };
    let some = |text: &str| Some(text.to_owned());
    let all = [some("Before"), some("From my phone"), some("Nice")];
    assert_eq!(texts(&mia, &to_leo), all);
    assert_eq!(texts(&leo, &to_mia), all);
    assert_eq!(
        texts(&phone, &to_mia),
        [None, all[1].clone(), all[2].clone()]
    );
}

#[test]
fn groups_are_private_public_or_for_the_admin_to_write_in() {
    let Some(server) = start() else { return };
    let (mia, leo, zoe) = (
        server.account("mia"),
        server.account("leo"),
        server.account("zoe"),
    );
    server.befriend(&mia, &leo, "leo");
    server.befriend(&mia, &zoe, "zoe");
    let id_of = |name: &str| {
        let people = mia.people().unwrap().people;
        let name = server.username(name);
        people
            .into_iter()
            .find(|one| one.name == name)
            .unwrap()
            .user_id
    };
    let (leo_id, zoe_id) = (id_of("leo"), id_of("zoe"));

    let club = mia
        .create_shared_group(" Club ".into(), vec![leo_id.clone()], false, false)
        .unwrap();
    let key = format!("group:{club}");
    let invited = leo.people().unwrap().groups.remove(0);
    assert_eq!((invited.name.as_str(), invited.accepted), ("Club", false));
    refused(
        mia.send_chat_file(key.clone(), server.file("a.txt", b"a"), 1024, None),
        "Nobody else",
    );
    leo.join_group(club.clone()).unwrap();
    mia.invite_to_group(club.clone(), vec![zoe_id.clone()])
        .unwrap();
    zoe.join_group(club.clone()).unwrap();
    // Leo and Zoe are not friends, but reach each other here.
    leo.send_chat_file(
        key.clone(),
        server.file("b.txt", b"for the club"),
        1024,
        None,
    )
    .unwrap();
    assert!(zoe.people().is_ok());
    assert_eq!(
        zoe.list_contacts().unwrap().len(),
        1,
        "Leo is not in the list"
    );
    for who in [&mia, &zoe] {
        let page = who.chat_messages(key.clone(), None).unwrap();
        let message = page.messages[0].clone();
        assert_eq!(message.sender_name, server.username("leo"));
        let share = message.file.unwrap().waiting_share.unwrap();
        let folder = server.folder("club-files");
        let received = who
            .receive_chat_file(message.sender, share, folder, None)
            .unwrap();
        assert_eq!(std::fs::read(received.path).unwrap(), b"for the club");
    }

    // Now a public one, where only the admin writes.
    mia.change_shared_group(club.clone(), true, true).unwrap();
    refused(
        leo.send_chat_text(key.clone(), "Hi".into()),
        "Only the admin",
    );
    zoe.leave_group(club.clone(), None).unwrap();
    assert!(zoe.people().unwrap().groups.is_empty());
    refused(zoe.send_chat_text(key.clone(), "Hi".into()), "no longer");
    let found = zoe.public_groups("club".into()).unwrap();
    assert_eq!(
        (found[0].group_id.as_str(), found[0].members),
        (club.as_str(), 2)
    );
    zoe.join_group(club.clone()).unwrap();
    mia.send_chat_text(key.clone(), "Welcome".into()).unwrap();
    assert!(
        zoe.chat_messages(key, None)
            .unwrap()
            .messages
            .iter()
            .any(|one| one.text.as_deref() == Some("Welcome"))
    );
    // Who was taken out cannot come back by themself.
    mia.leave_group(club.clone(), Some(leo_id)).unwrap();
    assert!(leo.public_groups("club".into()).unwrap().is_empty());
    assert!(leo.people().unwrap().groups.is_empty());
    mia.delete_shared_group(club).unwrap();
    assert!(zoe.people().unwrap().groups.is_empty());
}

#[test]
fn a_profile_has_a_picture_and_totals() {
    let Some(server) = start() else { return };
    let (mia, leo) = (server.account("mia"), server.account("leo"));
    server.befriend(&mia, &leo, "leo");
    mia.set_avatar(Some(26)).unwrap();
    assert!(mia.set_avatar(Some(400)).is_err());
    let chat = only_chat(&leo);
    assert_eq!(chat.avatar, Some(26));
    leo.send_chat_file(chat.key, server.file("c.txt", b"count me"), 1024, None)
        .unwrap();
    // It is counted beside the transfer.
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    let sent = loop {
        let sent = leo.profile().unwrap().sent;
        if sent.files > 0 || std::time::Instant::now() > deadline {
            break sent;
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    };
    assert_eq!((sent.files, sent.size_bytes), (1, 8));
    leo.clear_profile_history().unwrap();
    assert_eq!(leo.profile().unwrap().sent.files, 0);

    let email = format!("{}@example.com", server.username("mia"));
    let found = leo.find_people(vec![email.clone()]).unwrap();
    assert_eq!(found[0].username, server.username("mia"));
    mia.set_findable(false).unwrap();
    assert!(leo.find_people(vec![email]).unwrap().is_empty());
}

#[test]
fn news_is_told_once() {
    let Some(server) = start() else { return };
    let (mia, leo, zoe) = (
        server.account("mia"),
        server.account("leo"),
        server.account("zoe"),
    );
    let told = |client: &SharelyClient| -> Vec<(String, String)> {
        let looked = client.look_for_notices().unwrap();
        let notices = looked.notices.into_iter();
        notices.map(|one| (one.title, one.text)).collect()
    };
    server.befriend(&mia, &leo, "leo");
    let to_leo = only_chat(&mia).key;
    mia.send_chat_text(to_leo.clone(), "Before".into()).unwrap();
    let mia_name = server.username("mia");
    // Nothing could wait for an account that was only then made.
    assert_eq!(told(&leo), [(mia_name.clone(), "Before".into())]);
    let tablet = server.device("leo-tablet");
    tablet
        .sign_in_with_password(server.username("leo"), PASSWORD.into(), None)
        .unwrap();
    assert_eq!(
        told(&tablet),
        [],
        "what waited at the first look is no news"
    );
    mia.send_chat_text(to_leo.clone(), "Lunch?".into()).unwrap();
    assert_eq!(told(&leo), [(mia_name.clone(), "Lunch?".into())]);
    assert_eq!(told(&leo), []);

    let mut settings = leo.chat_settings().unwrap();
    settings.show_words = false;
    leo.set_chat_settings(settings.clone()).unwrap();
    mia.send_chat_text(to_leo.clone(), "A secret".into())
        .unwrap();
    assert_eq!(told(&leo), [(mia_name, "New message".into())]);
    settings.muted.push(only_chat(&leo).key);
    leo.set_chat_settings(settings).unwrap();
    mia.send_chat_text(to_leo.clone(), "Quiet".into()).unwrap();
    assert_eq!(told(&leo), []);

    // Behind the bell are those that were not muted, until they are cleared.
    let earlier = leo.earlier_notices().unwrap();
    let texts: Vec<_> = earlier.iter().map(|one| one.text.as_str()).collect();
    assert_eq!(texts, ["New message", "Lunch?", "Before"]);
    assert!(earlier.iter().all(|one| !one.seen));
    leo.see_notices().unwrap();
    assert!(leo.earlier_notices().unwrap().iter().all(|one| one.seen));
    leo.clear_notices().unwrap();

    // What is switched off is only listed.
    let mut choices = leo.notice_choices().unwrap();
    choices.people = false;
    leo.set_notice_choices(choices.clone()).unwrap();
    zoe.ask_person(server.username("leo")).unwrap();
    let asked = format!("{} wants to be your friend.", server.username("zoe"));
    assert_eq!(told(&leo), []);
    assert_eq!(leo.earlier_notices().unwrap()[0].text, asked);
    choices.people = true;
    leo.set_notice_choices(choices).unwrap();
    mia.create_shared_group("Hikers".into(), vec![to_leo], false, false)
        .unwrap();
    let invited = "You are invited to Hikers.".into();
    assert_eq!(told(&leo), [("Group invitation".into(), invited)]);
    assert_eq!(told(&leo), []);
}

#[test]
fn someone_met_is_named_by_their_account() {
    let Some(server) = start() else { return };
    let (mia, leo) = (server.account("mia"), server.account("leo"));
    let (mine, theirs) = (mia.device_info().device_id, leo.device_info().device_id);
    let nobody = vec![9; 16];

    // Her own device is nobody she met, and neither is one without an account.
    let met = mia
        .people_met(vec![theirs.clone(), mine, nobody, vec![1, 2]])
        .unwrap();
    assert_eq!(met.len(), 1);
    assert_eq!(met[0].device_id, theirs);
    assert_eq!(met[0].name, server.username("leo"));
    let leo_id = leo.people().unwrap();
    assert!(leo_id.people.is_empty());
    let user = met[0].user_id.clone().unwrap();

    // The account is enough to ask them, and what was learnt stays without the server.
    assert_eq!(
        mia.ask_person(server.username("leo")).unwrap(),
        PersonState::Asked
    );
    assert_eq!(leo.people().unwrap().people[0].state, PersonState::Asks);
    mia.connect_server("http://127.0.0.1:9".into()).unwrap();
    let kept = mia.people_met(vec![theirs]).unwrap();
    assert_eq!(kept[0].user_id.as_deref(), Some(user.as_str()));
}
