//! Crash reports, for users who turned them on: where in the code the app failed,
//! kept beside the database and sent to the account's server later. A report holds
//! code positions only, never the failure's own text, which could quote a file name.

use std::backtrace::Backtrace;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde_json::{Value, json};

use crate::Desktop;
use crate::args::hex;
use crate::commands::random_id;

const FOLDER: &str = "crash-reports";
const MAX_PENDING: usize = 8;
/// What the server takes.
const MAX_STACK: usize = 8192;

/// From now on, a panic anywhere in the program is noted in `data` if the user turned
/// crash reports on, and then goes its usual way. `version` is the app's.
pub fn watch(data: &Path, version: &str) {
    let (data, version) = (data.to_owned(), version.to_owned());
    let usual = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |panic| {
        // Read from the file: the settings in memory may be what failed.
        if turned_on(&data) {
            let place = panic.location().map_or_else(
                || "panic".to_owned(),
                |place| format!("panic at {}:{}", place.file(), place.line()),
            );
            let _ = note(
                &data,
                &version,
                &place,
                &frames(&Backtrace::force_capture()),
            );
        }
        usual(panic);
    }));
}

fn turned_on(data: &Path) -> bool {
    let stored = std::fs::read(data.join("settings.json")).ok();
    let stored = stored.and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok());
    stored.is_some_and(|stored| stored["crashReports"] == true)
}

/// The functions on the stack, innermost first, without the lines that say where
/// their source was on the computer that built the app.
fn frames(backtrace: &Backtrace) -> String {
    let text = backtrace.to_string();
    let mut frames = String::new();
    for line in text.lines().map(str::trim) {
        if line.starts_with("at ") || frames.len() + line.len() + 1 > MAX_STACK {
            continue;
        }
        frames.push_str(line);
        frames.push('\n');
    }
    if frames.is_empty() {
        frames.push_str("no frames");
    }
    frames
}

/// Keep one report, and no more than the newest few.
fn note(data: &Path, version: &str, place: &str, stack: &str) -> std::io::Result<()> {
    let folder = data.join(FOLDER);
    std::fs::create_dir_all(&folder)?;
    let now = SystemTime::now().duration_since(UNIX_EPOCH);
    let now = now.map_or(0, |now| now.as_millis());
    let report = json!({
        "app": format!("desktop-{}", std::env::consts::OS),
        "version": version,
        "message": place,
        "stack": stack,
        "occurredAt": u64::try_from(now / 1000).unwrap_or(0),
    });
    let name = format!("crash-{now:020}-{}.json", hex(&random_id()));
    std::fs::write(folder.join(name), report.to_string())?;
    let pending = pending(data);
    for old in &pending[..pending.len().saturating_sub(MAX_PENDING)] {
        let _ = std::fs::remove_file(old);
    }
    Ok(())
}

/// Reports not sent yet, oldest first.
pub(crate) fn pending(data: &Path) -> Vec<PathBuf> {
    let Ok(folder) = std::fs::read_dir(data.join(FOLDER)) else {
        return Vec::new();
    };
    let mut reports: Vec<_> = folder
        .filter_map(|entry| Some(entry.ok()?.path()))
        .filter(|path| {
            let name = path.file_name().and_then(|name| name.to_str());
            name.is_some_and(|name| name.starts_with("crash-") && name.ends_with(".json"))
        })
        .collect();
    reports.sort();
    reports
}

/// Drop the reports not sent yet, as when the user changes the switch.
pub(crate) fn discard(data: &Path) {
    for report in pending(data) {
        let _ = std::fs::remove_file(report);
    }
}

impl Desktop {
    /// Send the reports kept so far, if the user wants them sent and there is an
    /// account to send them to. Returns how many are still kept.
    pub fn send_crash_reports(&self) -> usize {
        if !self.settings().crash_reports {
            return pending(&self.data).len();
        }
        for file in pending(&self.data) {
            let report = std::fs::read(&file).ok();
            let report = report.and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok());
            let sent = match report {
                Some(report) => {
                    let text = |name: &str| report[name].as_str().unwrap_or_default().to_owned();
                    let occurred_at = report["occurredAt"].as_u64().unwrap_or(0);
                    let (app, version) = (text("app"), text("version"));
                    let (message, stack) = (text("message"), text("stack"));
                    self.client
                        .submit_crash_report(app, version, message, stack, occurred_at)
                        .is_ok()
                }
                // Damaged: nothing to send.
                None => true,
            };
            if !sent {
                // No account, or offline: next time.
                break;
            }
            let _ = std::fs::remove_file(file);
        }
        pending(&self.data).len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_newest_reports_are_kept_and_frames_fit() {
        let data = std::env::temp_dir().join(format!("sharely-crash-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&data);
        for _ in 0..MAX_PENDING + 3 {
            note(&data, "1.0.0", "panic at a.rs:1", "frame").unwrap();
        }
        assert_eq!(pending(&data).len(), MAX_PENDING);
        discard(&data);
        assert_eq!(pending(&data), Vec::<PathBuf>::new());
        let _ = std::fs::remove_dir_all(&data);

        let stack = frames(&Backtrace::force_capture());
        assert!(stack.len() <= MAX_STACK);
        assert!(!stack.lines().any(|line| line.starts_with("at ")));
    }
}
