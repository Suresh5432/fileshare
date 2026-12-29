//! The desktop app's window. It shows `apps/desktop/ui` and passes what the screens ask
//! to `sharely_desktop`; only what needs the system itself is done here.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::error::Error;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use serde_json::{Value, json};
use sharely_desktop::Desktop;
use tauri::menu::{Menu, MenuItem};
use tauri::tray::TrayIconBuilder;
use tauri::{AppHandle, DragDropEvent, Manager, RunEvent, State, Window, WindowEvent};
use tauri_plugin_autostart::{MacosLauncher, ManagerExt};
use tauri_plugin_clipboard_manager::ClipboardExt;
use tauri_plugin_dialog::{DialogExt, FilePath, MessageDialogKind};
use tauri_plugin_notification::NotificationExt;
use tauri_plugin_opener::OpenerExt;
use tauri_plugin_updater::{Update, UpdaterExt};

/// Where new versions are announced, and the public half of the key they are signed
/// with. Set when a release is built (desktop-release.yml); other builds never look.
const UPDATES: Option<(&str, &str)> = match (
    option_env!("SHARELY_UPDATE_URL"),
    option_env!("SHARELY_UPDATE_PUBLIC_KEY"),
) {
    (Some(url), Some(key)) if !url.is_empty() && !key.is_empty() => Some((url, key)),
    _ => None,
};
const LOOK_FOR_UPDATES_EVERY: Duration = Duration::from_secs(24 * 60 * 60);

/// The argument the system starts the app with when the user signs in.
const AT_LOGIN: &str = "--at-login";

type App<'a> = State<'a, Arc<Desktop>>;

/// Commands block, some for as long as a transfer takes, so each gets a thread.
#[tauri::command]
async fn call(app: App<'_>, command: String, args: Value) -> Result<Value, Value> {
    let app = app.inner().clone();
    match tauri::async_runtime::spawn_blocking(move || app.call(&command, &args)).await {
        Ok(reply) => reply.map_err(|failure| failure.to_json()),
        Err(error) => Err(Value::String(error.to_string())),
    }
}

fn path_of(chosen: Option<FilePath>) -> Result<Option<PathBuf>, String> {
    chosen
        .map(FilePath::into_path)
        .transpose()
        .map_err(|error| error.to_string())
}

#[tauri::command]
async fn pick_file(app: AppHandle) -> Result<Option<PathBuf>, String> {
    path_of(app.dialog().file().blocking_pick_file())
}

#[tauri::command]
async fn pick_folder(app: AppHandle) -> Result<Option<PathBuf>, String> {
    path_of(app.dialog().file().blocking_pick_folder())
}

/// Only for files Sharely received.
#[tauri::command]
async fn reveal(app: AppHandle, desktop: App<'_>, path: PathBuf) -> Result<(), String> {
    if !desktop.may_reveal(&path) {
        return Err("The file is no longer there.".into());
    }
    app.opener()
        .reveal_item_in_dir(path)
        .map_err(|error| error.to_string())
}

/// Web pages only: other schemes could start programs.
#[tauri::command]
async fn open_url(app: AppHandle, url: String) -> Result<(), String> {
    if !url.starts_with("https://") {
        return Err("Sharely opens only https pages.".into());
    }
    app.opener()
        .open_url(url, None::<&str>)
        .map_err(|error| error.to_string())
}

/// Where the user can let the app back onto the local network after refusing it.
#[tauri::command]
async fn open_network_settings(app: AppHandle) -> Result<(), String> {
    if !cfg!(target_os = "macos") {
        return Err("Only macOS has this setting.".into());
    }
    let page = "x-apple.systempreferences:com.apple.preference.security?Privacy_LocalNetwork";
    app.opener()
        .open_url(page, None::<&str>)
        .map_err(|error| error.to_string())
}

/// Whether the system starts the app when the user signs in.
#[tauri::command]
async fn starts_at_login(app: AppHandle) -> Result<bool, String> {
    app.autolaunch()
        .is_enabled()
        .map_err(|error| error.to_string())
}

#[tauri::command]
async fn set_start_at_login(app: AppHandle, on: bool) -> Result<(), String> {
    let login = app.autolaunch();
    if on { login.enable() } else { login.disable() }.map_err(|error| error.to_string())
}

/// The argument the app starts itself with as administrator.
#[cfg(windows)]
const ALLOW_FIREWALL: &str = "--allow-firewall";

/// Whether the firewall now lets the app receive: the user may refuse.
#[tauri::command]
async fn allow_firewall() -> Result<bool, String> {
    #[cfg(windows)]
    {
        use sharely_desktop::firewall::{Access, ask_to_allow};
        let asked = tauri::async_runtime::spawn_blocking(|| ask_to_allow(ALLOW_FIREWALL));
        match asked.await.map_err(|error| error.to_string())? {
            Ok(access) => Ok(access == Some(Access::Allowed)),
            Err(error) => Err(error.to_string()),
        }
    }
    #[cfg(not(windows))]
    Err("There is no Windows firewall here.".into())
}

async fn find_update(app: &AppHandle) -> Result<Option<Update>, Box<dyn Error + Send + Sync>> {
    let Some((url, key)) = UPDATES else {
        return Ok(None);
    };
    let handle = app.clone();
    let updater = app
        .updater_builder()
        .endpoints(vec![url.parse()?])?
        .pubkey(key)
        // On Windows the installer ends this program itself.
        .on_before_exit(move || stop(&handle))
        .build()?;
    Ok(updater.check().await?)
}

#[tauri::command]
fn app_version(app: AppHandle) -> Value {
    json!({ "version": app.package_info().version.to_string(), "updates": UPDATES.is_some() })
}

/// The newer version there is, or null.
#[tauri::command]
async fn check_update(app: AppHandle) -> Result<Option<String>, String> {
    match find_update(&app).await {
        Ok(update) => Ok(update.map(|update| update.version)),
        Err(error) => Err(format!("Could not look for updates: {error}")),
    }
}

/// Left for the new version: it is started with the old one's arguments, and must show
/// its window whatever they were.
fn update_marker(app: &AppHandle) -> Option<PathBuf> {
    Some(app.path().app_local_data_dir().ok()?.join("updated"))
}

/// Install the newest version and start it. Returns only if there is none, or it failed.
#[tauri::command]
async fn install_update(app: AppHandle, desktop: App<'_>) -> Result<(), String> {
    let failed = |error: &dyn std::fmt::Display| format!("The update failed: {error}");
    let update = find_update(&app).await.map_err(|error| failed(&error))?;
    let Some(update) = update else {
        return Ok(());
    };
    let package = update
        .download(|_, _| {}, || {})
        .await
        .map_err(|error| failed(&error))?;
    if desktop.busy() {
        return Err("A file is on its way. Update when it has arrived.".into());
    }
    if let Some(marker) = update_marker(&app) {
        let _ = std::fs::write(marker, "");
    }
    update.install(package).map_err(|error| failed(&error))?;
    app.restart()
}

/// Say once when there is a newer version. Installing it is up to the user.
fn look_for_updates(app: AppHandle, desktop: Arc<Desktop>) {
    let mut told = None;
    loop {
        // Offline, for example: next time.
        if let Ok(Some(update)) = tauri::async_runtime::block_on(find_update(&app))
            && told.as_ref() != Some(&update.version)
        {
            desktop.tell(json!({ "kind": "update", "version": update.version }));
            told = Some(update.version);
        }
        std::thread::sleep(LOOK_FOR_UPDATES_EVERY);
    }
}

#[tauri::command]
async fn read_clipboard(app: AppHandle) -> String {
    // An error here means there is no text on it.
    app.clipboard().read_text().unwrap_or_default()
}

#[tauri::command]
async fn write_clipboard(app: AppHandle, text: String) -> Result<(), String> {
    app.clipboard()
        .write_text(text)
        .map_err(|error| error.to_string())
}

fn open(app: &AppHandle) -> Result<Desktop, Box<dyn Error>> {
    let paths = app.path();
    // Not the roaming folder on Windows: the key opens only on this computer.
    let data = paths.app_local_data_dir()?;
    // A bare Linux desktop may name no downloads folder.
    let downloads = paths
        .download_dir()
        .or_else(|_| paths.home_dir().map(|home| home.join("Downloads")))?
        .join("Sharely");
    let name = sharely_desktop::computer_name();
    let keystore = Arc::new(sharely_desktop::SystemKeyStore);
    sharely_desktop::crash::watch(&data, &app.package_info().version.to_string());
    Desktop::open(&data, &downloads, &name, keystore).map_err(|failure| failure.message.into())
}

fn stop(app: &AppHandle) {
    if let Some(desktop) = app.try_state::<Arc<Desktop>>() {
        desktop.stop();
    }
}

fn show_window(app: &AppHandle) {
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.show();
        let _ = window.unminimize();
        let _ = window.set_focus();
    }
}

/// The icon by the clock, which is all there is to see while the window is closed.
fn add_tray(app: &AppHandle) -> tauri::Result<()> {
    let open = MenuItem::with_id(app, "open", "Open Sharely", true, None::<&str>)?;
    let quit = MenuItem::with_id(app, "quit", "Quit Sharely", true, None::<&str>)?;
    let mut tray = TrayIconBuilder::new()
        .tooltip("Sharely")
        .menu(&Menu::with_items(app, &[&open, &quit])?)
        .on_menu_event(|app, event| match event.id().as_ref() {
            "open" => show_window(app),
            "quit" => app.exit(0),
            _ => {}
        });
    if let Some(icon) = app.default_window_icon() {
        tray = tray.icon(icon.clone());
    }
    tray.build(app)?;
    Ok(())
}

/// Tell of files and messages that arrive while the window is not in front.
fn notify(app: AppHandle, desktop: Arc<Desktop>) {
    let mut last = desktop.wait_news(None, Duration::ZERO)["last"].as_u64();
    loop {
        let news = desktop.wait_news(last, Duration::from_secs(60));
        last = news["last"].as_u64();
        let window = app.get_webview_window("main");
        if window.is_some_and(|window| window.is_focused().unwrap_or(false)) {
            continue;
        }
        for item in news["items"].as_array().into_iter().flatten() {
            let (title, body) = match item["kind"].as_str() {
                Some("received") => ("File received", item["file"]["fileName"].as_str()),
                Some("notice") => (
                    item["title"].as_str().unwrap_or("Sharely"),
                    item["text"].as_str(),
                ),
                Some("request") => ("Open Sharely to accept a file from", item["from"].as_str()),
                _ => continue,
            };
            let notification = app.notification().builder().title(title);
            let _ = notification.body(body.unwrap_or_default()).show();
        }
    }
}

fn on_window_event(window: &Window, event: &WindowEvent) {
    let Some(desktop) = window.try_state::<Arc<Desktop>>() else {
        return;
    };
    match event {
        // Without the background work, closing the window ends the app.
        WindowEvent::CloseRequested { api, .. } if desktop.works_unattended() => {
            api.prevent_close();
            let _ = window.hide();
        }
        WindowEvent::DragDrop(DragDropEvent::Drop { paths, .. }) if !paths.is_empty() => {
            desktop.tell(json!({ "kind": "dropped", "paths": paths }));
        }
        _ => {}
    }
}

fn main() {
    // As administrator only this one thing is done: no window, no data opened.
    #[cfg(windows)]
    if std::env::args().nth(1).as_deref() == Some(ALLOW_FIREWALL) {
        std::process::exit(i32::from(sharely_desktop::firewall::allow().is_err()));
    }
    tauri::Builder::default()
        // First, so a second copy stops before it opens anything.
        .plugin(tauri_plugin_single_instance::init(|app, _, _| {
            show_window(app)
        }))
        .plugin(tauri_plugin_autostart::init(
            MacosLauncher::LaunchAgent,
            Some(vec![AT_LOGIN]),
        ))
        .plugin(tauri_plugin_notification::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_clipboard_manager::init())
        .setup(|app| {
            match open(app.handle()) {
                Ok(desktop) => {
                    let desktop = Arc::new(desktop);
                    app.manage(desktop.clone());
                    desktop.start();
                    add_tray(app.handle())?;
                    // At sign-in only the icon by the clock appears, if there is work to
                    // do without the window.
                    let at_login = std::env::args().any(|argument| argument == AT_LOGIN);
                    let updated = update_marker(app.handle())
                        .is_some_and(|marker| std::fs::remove_file(marker).is_ok());
                    if updated || !(at_login && desktop.works_unattended()) {
                        show_window(app.handle());
                    }
                    let handle = app.handle().clone();
                    if UPDATES.is_some() {
                        let (handle, desktop) = (handle.clone(), desktop.clone());
                        std::thread::spawn(move || look_for_updates(handle, desktop));
                    }
                    std::thread::spawn(move || notify(handle, desktop));
                }
                Err(error) => {
                    // Waiting for the answer here would keep the message from appearing.
                    app.dialog()
                        .message(error.to_string())
                        .title("Sharely could not open")
                        .kind(MessageDialogKind::Error)
                        .show(|_| std::process::exit(1));
                }
            }
            Ok(())
        })
        .on_window_event(on_window_event)
        .invoke_handler(tauri::generate_handler![
            call,
            pick_file,
            pick_folder,
            reveal,
            open_url,
            open_network_settings,
            allow_firewall,
            starts_at_login,
            set_start_at_login,
            app_version,
            check_update,
            install_update,
            read_clipboard,
            write_clipboard
        ])
        .build(tauri::generate_context!())
        .expect("the window could not be opened")
        .run(|app, event| match event {
            RunEvent::Exit => stop(app),
            // Its Dock icon was clicked with the window closed.
            #[cfg(target_os = "macos")]
            RunEvent::Reopen { .. } => show_window(app),
            _ => {}
        });
}
