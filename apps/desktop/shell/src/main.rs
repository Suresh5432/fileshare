//! The desktop app's window. It shows `apps/desktop/ui` and passes what the screens ask
//! to `sharely_desktop`; only what needs the system itself is done here.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::error::Error;
use std::path::PathBuf;
use std::sync::Arc;

use serde_json::Value;
use sharely_desktop::Desktop;
use tauri::{AppHandle, Manager, State};
use tauri_plugin_clipboard_manager::ClipboardExt;
use tauri_plugin_dialog::{DialogExt, FilePath, MessageDialogKind};
use tauri_plugin_opener::OpenerExt;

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
    let downloads = paths.download_dir()?.join("Sharely");
    let name = sharely_desktop::computer_name();
    let keystore = Arc::new(sharely_desktop::SystemKeyStore);
    Desktop::open(&data, &downloads, &name, keystore).map_err(|failure| failure.message.into())
}

fn main() {
    tauri::Builder::default()
        // First, so a second copy stops before it opens anything.
        .plugin(tauri_plugin_single_instance::init(|app, _, _| {
            if let Some(window) = app.get_webview_window("main") {
                let _ = window.unminimize();
                let _ = window.set_focus();
            }
        }))
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_clipboard_manager::init())
        .setup(|app| {
            match open(app.handle()) {
                Ok(desktop) => {
                    app.manage(Arc::new(desktop));
                }
                Err(error) => {
                    app.dialog()
                        .message(error.to_string())
                        .title("Sharely could not open")
                        .kind(MessageDialogKind::Error)
                        .blocking_show();
                    std::process::exit(1);
                }
            }
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            call,
            pick_file,
            pick_folder,
            reveal,
            open_url,
            read_clipboard,
            write_clipboard
        ])
        .run(tauri::generate_context!())
        .expect("the window could not be opened");
}
