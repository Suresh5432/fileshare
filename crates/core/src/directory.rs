//! Two-way sync between a directory on disk and a synced folder document.
//!
//! Each run compares three versions of every path: what is on disk, what the folder
//! lists, and what both held after the last run (the base). A side that differs from
//! the base changed. If only one side changed, the other follows. If both did, an
//! edit beats a deletion, and two different edits keep both files, the local one
//! under a new name.
//!
//! The base is stored in the directory itself (`.sharely-state`), so an unmounted
//! drive, a replaced directory or a lost database has no base, and nothing is taken
//! for deleted. Symbolic links are neither followed nor written through.

use anyhow::{Context, Result, bail, ensure};
use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, Metadata};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

pub type ContentHash = [u8; 32];

/// Names starting like this belong to this module, in any letter case since some
/// file systems ignore it.
const OWN_PREFIX: &str = ".sharely-";
const STATE: &str = ".sharely-state";
const LOCK: &str = ".sharely-lock";
const PART: &str = ".sharely-part-";
const STATE_VERSION: &str = "sharely-directory/1";
/// Files the system writes for itself, compared in lower case.
const SYSTEM_FILES: &[&str] = &[".ds_store", "thumbs.db", "desktop.ini"];
/// A file changed this recently may change again without its time moving on, on file
/// systems with coarse times, so its hash is not remembered.
const SETTLE: Duration = Duration::from_secs(3);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemoteFile {
    pub hash: ContentHash,
    /// Contents saved to this path at the same moment as `hash`, on other devices,
    /// that lost to it.
    pub lost: Vec<ContentHash>,
}

/// The synced folder, as `sync_directory` uses it.
pub trait Folder {
    fn files(&self) -> Result<BTreeMap<String, RemoteFile>>;
    /// Put the file at `source` at `path`, and return the hash of what was stored:
    /// the file may change while it is read. Fail if the folder's file is no longer
    /// `replacing`, since an edit that arrived meanwhile would be lost.
    fn upload(
        &self,
        source: &Path,
        path: &str,
        replacing: Option<ContentHash>,
    ) -> Result<ContentHash>;
    /// Write the folder's file at `path` to the new file `target`.
    fn download(&self, path: &str, target: &Path) -> Result<()>;
    /// Remove those of `files` that still have these contents, and return the paths
    /// of the others.
    fn remove(&self, files: &[(String, ContentHash)]) -> Result<Vec<String>>;
    /// Whether `error` would stop every other file too, such as a lost connection.
    fn is_fatal(&self, error: &anyhow::Error) -> bool;
}

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct DirectoryReport {
    pub downloaded: Vec<String>,
    pub uploaded: Vec<String>,
    pub deleted_on_disk: Vec<String>,
    pub deleted_in_folder: Vec<String>,
    /// The new names of local files that clashed with another device's edit.
    pub conflicts: Vec<String>,
    /// Paths left as they were, and why. They are tried again next time.
    pub skipped: Vec<(String, String)>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Action {
    Download,
    Upload,
    DeleteOnDisk,
    DeleteInFolder,
    KeepBoth,
}

/// What to do about one path. `None`: nothing, both sides agree.
fn decide(
    base: Option<ContentHash>,
    disk: Option<ContentHash>,
    remote: Option<&RemoteFile>,
) -> Option<Action> {
    let folder = remote.map(|file| file.hash);
    if disk == folder {
        return None;
    }
    // This device's edit reached the folder but lost to one made at the same moment.
    let lost = matches!((disk, remote), (Some(disk), Some(file)) if file.lost.contains(&disk));
    Some(match (disk, folder) {
        (Some(_), Some(_)) if lost => Action::KeepBoth,
        (Some(_), None) if disk == base => Action::DeleteOnDisk,
        (None, Some(_)) if folder == base => Action::DeleteInFolder,
        (Some(_), Some(_)) if disk == base => Action::Download,
        (Some(_), Some(_)) if folder == base => Action::Upload,
        (Some(_), Some(_)) => Action::KeepBoth,
        (Some(_), None) => Action::Upload,
        (None, _) => Action::Download,
    })
}

/// A file's hash, with the size and time it had, so an unchanged file is not read
/// again. `modified` is `None` when it may not be relied on.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Known {
    hash: ContentHash,
    size: u64,
    modified: Option<u128>,
}

type Base = BTreeMap<String, Known>;

fn modified(metadata: &Metadata) -> Option<u128> {
    let time = metadata.modified().ok()?;
    Some(time.duration_since(UNIX_EPOCH).ok()?.as_nanos())
}

fn known(hash: ContentHash, metadata: &Metadata) -> Known {
    let settled = metadata
        .modified()
        .ok()
        .and_then(|time| SystemTime::now().duration_since(time).ok())
        .is_some_and(|age| age > SETTLE);
    Known {
        hash,
        size: metadata.len(),
        modified: modified(metadata).filter(|_| settled),
    }
}

fn hash_file(path: &Path) -> Result<ContentHash> {
    let mut hasher = blake3::Hasher::new();
    std::io::copy(&mut fs::File::open(path)?, &mut hasher)?;
    Ok(hasher.finalize().into())
}

fn is_own(name: &str) -> bool {
    name.to_lowercase().starts_with(OWN_PREFIX)
}

/// Paths neither side syncs.
fn is_ignored(path: &str) -> bool {
    path.split('/')
        .any(|name| is_own(name) || SYSTEM_FILES.contains(&name.to_lowercase().as_str()))
}

struct OnDisk {
    hash: ContentHash,
    size: u64,
    modified: Option<u128>,
}

#[derive(Default)]
struct Scan {
    files: BTreeMap<String, OnDisk>,
    skipped: Vec<(String, String)>,
}

impl Scan {
    /// Whether `path` is, or is inside, something the scan could not read, so its
    /// absence says nothing.
    fn is_unknown(&self, path: &str) -> bool {
        self.skipped.iter().any(|(skipped, _)| {
            path.strip_prefix(skipped.as_str())
                .is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
        })
    }

    fn walk(&mut self, directory: &Path, prefix: &str, base: &Base) -> Result<()> {
        // Failing here ends the run: a directory that cannot be listed is not empty.
        let entries = fs::read_dir(directory)
            .with_context(|| format!("cannot read {}", directory.display()))?;
        for entry in entries {
            let entry = entry?;
            let name = entry.file_name();
            let Some(name) = name.to_str() else {
                let shown = format!("{prefix}{}", name.to_string_lossy());
                self.skip(shown, "its name is not valid Unicode");
                continue;
            };
            let path = format!("{prefix}{name}");
            if is_ignored(&path) {
                if name.starts_with(PART) {
                    // Left by a run that was cut short.
                    let _ = fs::remove_file(entry.path());
                }
                continue;
            }
            if let Err(error) = sync::check_path(&path) {
                self.skip(path, &error.to_string());
                continue;
            }
            // Of the entry itself, not what a link points at.
            let metadata = fs::symlink_metadata(entry.path())?;
            if metadata.is_dir() {
                self.walk(&entry.path(), &format!("{path}/"), base)?;
            } else if metadata.is_file() {
                match read(&entry.path(), &metadata, base.get(&path)) {
                    Ok(file) => {
                        self.files.insert(path, file);
                    }
                    Err(error) => self.skip(path, &format!("cannot be read: {error}")),
                }
            } else {
                self.skip(path, "it is not a regular file");
            }
        }
        Ok(())
    }

    fn skip(&mut self, path: String, why: &str) {
        self.skipped.push((path, why.to_owned()));
    }
}

fn read(path: &Path, metadata: &Metadata, known: Option<&Known>) -> Result<OnDisk> {
    let modified = modified(metadata);
    let hash = match known {
        Some(known)
            if known.size == metadata.len()
                && known.modified.is_some()
                && known.modified == modified =>
        {
            known.hash
        }
        _ => hash_file(path)?,
    };
    Ok(OnDisk {
        hash,
        size: metadata.len(),
        modified,
    })
}

/// Bring `root` and `folder` in line. `binding` names the folder and this device: a
/// base recorded for another one is not used. Runs in one directory exclude each
/// other. What was done before an error is remembered.
pub fn sync_directory(
    root: &Path,
    binding: &[u8],
    folder: &impl Folder,
) -> Result<DirectoryReport> {
    let root = fs::canonicalize(root)
        .with_context(|| format!("the synced directory {} is missing", root.display()))?;
    ensure!(root.is_dir(), "{} is not a directory", root.display());
    let lock = fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(false)
        .open(root.join(LOCK))
        .context("cannot write to the directory")?;
    if let Err(fs::TryLockError::WouldBlock) = lock.try_lock() {
        bail!("this directory is already being synced");
    }

    // The place is part of the binding, so a copy of the directory starts afresh.
    let mut hasher = blake3::Hasher::new();
    hasher.update(&(binding.len() as u64).to_le_bytes());
    hasher.update(binding);
    hasher.update(root.to_string_lossy().as_bytes());
    let binding = hasher.finalize().to_hex().to_string();

    let mut run = Run {
        base: load_base(&root, &binding)?,
        root: &root,
        folder,
        report: DirectoryReport::default(),
    };
    let outcome = run.sync();
    save_base(&root, &binding, &run.base)?;
    outcome?;
    Ok(run.report)
}

struct Run<'a, F> {
    root: &'a Path,
    folder: &'a F,
    base: Base,
    report: DirectoryReport,
}

impl<F: Folder> Run<'_, F> {
    fn sync(&mut self) -> Result<()> {
        // Asked first: if the folder is gone, nothing on disk is touched.
        let remote = self.folder.files()?;
        let mut scan = Scan::default();
        scan.walk(self.root, "", &self.base)?;

        let paths: BTreeSet<String> = self
            .base
            .keys()
            .chain(scan.files.keys())
            .chain(remote.keys())
            .filter(|path| !is_ignored(path) && !scan.is_unknown(path))
            .cloned()
            .collect();
        let mut todo: BTreeMap<&str, Vec<&String>> = BTreeMap::new();
        for path in &paths {
            let base = self.base.get(path).map(|known| known.hash);
            let disk = scan.files.get(path);
            let action = decide(base, disk.map(|file| file.hash), remote.get(path));
            let step = match action {
                None => {
                    match disk {
                        Some(file) => {
                            let metadata = fs::symlink_metadata(join(self.root, path));
                            if let Ok(metadata) = metadata
                                && file.size == metadata.len()
                                && file.modified == modified(&metadata)
                            {
                                self.base.insert(path.clone(), known(file.hash, &metadata));
                            }
                        }
                        None => {
                            self.base.remove(path);
                        }
                    }
                    continue;
                }
                // In this order: a deletion can make room for a new name.
                Some(Action::DeleteOnDisk) => "1",
                Some(Action::DeleteInFolder) => "2",
                Some(Action::KeepBoth) => "3",
                Some(Action::Download) => "4",
                Some(Action::Upload) => "5",
            };
            todo.entry(step).or_default().push(path);
        }
        self.report.skipped.append(&mut scan.skipped);

        for (step, paths) in todo {
            if step == "2" {
                let files: Vec<_> = paths
                    .into_iter()
                    .map(|path| (path.clone(), remote[path].hash))
                    .collect();
                let changed = self.folder.remove(&files)?;
                for (path, _) in files {
                    if changed.contains(&path) {
                        let why = "it changed in the folder during the sync".to_owned();
                        self.report.skipped.push((path, why));
                    } else {
                        self.base.remove(&path);
                        self.report.deleted_in_folder.push(path);
                    }
                }
                continue;
            }
            for path in paths {
                let disk = scan.files.get(path);
                let done = match step {
                    "1" => self.delete_on_disk(path, disk),
                    "3" => self.keep_both(path, disk, &remote),
                    "4" => self.download(path, disk, &remote[path]),
                    _ => self.upload(path, remote.get(path)),
                };
                if let Err(error) = done {
                    if self.folder.is_fatal(&error) {
                        return Err(error);
                    }
                    self.report
                        .skipped
                        .push((path.clone(), format!("{error:#}")));
                }
            }
        }
        Ok(())
    }

    fn delete_on_disk(&mut self, path: &str, seen: Option<&OnDisk>) -> Result<()> {
        let target = self.target(path)?;
        ensure_unchanged(&target, seen)?;
        fs::remove_file(&target)?;
        self.base.remove(path);
        self.report.deleted_on_disk.push(path.to_owned());
        // Directories exist only through their files; `remove_dir` leaves full ones.
        let mut parent = target.parent();
        while let Some(directory) = parent.filter(|directory| *directory != self.root) {
            if fs::remove_dir(directory).is_err() {
                break;
            }
            parent = directory.parent();
        }
        Ok(())
    }

    fn upload(&mut self, path: &str, replacing: Option<&RemoteFile>) -> Result<()> {
        let source = self.target(path)?;
        let before = fs::symlink_metadata(&source)?;
        ensure!(before.is_file(), "it is no longer a regular file");
        let hash = self
            .folder
            .upload(&source, path, replacing.map(|file| file.hash))?;
        let mut stored = known(hash, &before);
        if fs::symlink_metadata(&source)
            .ok()
            .as_ref()
            .and_then(modified)
            != modified(&before)
        {
            stored.modified = None;
        }
        self.base.insert(path.to_owned(), stored);
        self.report.uploaded.push(path.to_owned());
        Ok(())
    }

    fn download(&mut self, path: &str, seen: Option<&OnDisk>, remote: &RemoteFile) -> Result<()> {
        let target = self.target(path)?;
        ensure_unchanged(&target, seen)?;
        let directory = target.parent().context("the path has no directory")?;
        fs::create_dir_all(directory)?;
        let part = directory.join(format!("{PART}{}", hex(&crypto::random_key()[..8])));
        let written = (|| {
            self.folder.download(path, &part)?;
            ensure!(
                hash_file(&part)? == remote.hash,
                "the download does not match the folder"
            );
            // It may have been edited during the download.
            ensure_unchanged(&target, seen)?;
            fs::rename(&part, &target)?;
            Ok(())
        })();
        if let Err(error) = written {
            let _ = fs::remove_file(&part);
            return Err(error);
        }
        let metadata = fs::symlink_metadata(&target)?;
        self.base
            .insert(path.to_owned(), known(remote.hash, &metadata));
        self.report.downloaded.push(path.to_owned());
        Ok(())
    }

    /// Move the local file aside, send it under its new name, and fetch the other.
    fn keep_both(
        &mut self,
        path: &str,
        seen: Option<&OnDisk>,
        remote: &BTreeMap<String, RemoteFile>,
    ) -> Result<()> {
        let target = self.target(path)?;
        ensure_unchanged(&target, seen)?;
        let hash = seen.context("the file is gone")?.hash;
        let aside_path = conflict_path(path, &hash);
        let aside = self.target(&aside_path)?;
        match fs::symlink_metadata(&aside) {
            // Already kept, here or by another device that had the same version.
            Ok(metadata) if metadata.is_file() && hash_file(&aside)? == hash => {
                fs::remove_file(&target)?;
            }
            Ok(_) => bail!("{aside_path} is in the way of keeping both versions"),
            Err(_) => fs::rename(&target, &aside)?,
        }
        // Should the rest fail, the next run finds a new file and a missing one.
        self.base.remove(path);
        self.report.conflicts.push(aside_path.clone());
        match remote.get(&aside_path) {
            Some(file) if file.hash == hash => {}
            other => self.upload(&aside_path, other)?,
        }
        self.download(path, None, &remote[path])
    }

    /// Where `path` is on disk, refusing one that leaves the directory through a
    /// symbolic link or that this system cannot name.
    fn target(&self, path: &str) -> Result<PathBuf> {
        sync::check_path(path)?;
        ensure!(!is_ignored(path), "the name is reserved");
        let mut target = self.root.to_path_buf();
        let mut parts = path.split('/').peekable();
        while let Some(part) = parts.next() {
            if cfg!(windows) {
                check_windows_name(part)?;
            }
            target.push(part);
            if parts.peek().is_some()
                && let Ok(metadata) = fs::symlink_metadata(&target)
            {
                ensure!(metadata.is_dir(), "{part} is not a directory here");
            }
        }
        Ok(target)
    }
}

/// `path` under `root`, with the system's own separators: Windows does not accept `/`
/// in the kind of path `canonicalize` returns.
fn join(root: &Path, path: &str) -> PathBuf {
    let mut target = root.to_path_buf();
    target.extend(path.split('/'));
    target
}

/// Fail unless `path` is still as it was scanned: `None` if there was nothing.
fn ensure_unchanged(path: &Path, seen: Option<&OnDisk>) -> Result<()> {
    match (fs::symlink_metadata(path), seen) {
        (Ok(metadata), Some(seen)) => ensure!(
            metadata.is_file()
                && metadata.len() == seen.size
                && modified(&metadata) == seen.modified,
            "it changed during the sync"
        ),
        // Also where names differ only in letter case and the disk ignores it.
        (Ok(_), None) => bail!("another file with that name appeared"),
        (Err(error), None) if error.kind() == std::io::ErrorKind::NotFound => {}
        (Err(error), _) => return Err(error.into()),
    }
    Ok(())
}

/// Names Windows cannot store, or gives another meaning.
fn check_windows_name(name: &str) -> Result<()> {
    let stem = name.split('.').next().unwrap_or(name).trim_end();
    let stem = stem.to_ascii_uppercase();
    let numbered = |prefix: &str| {
        stem.strip_prefix(prefix)
            .is_some_and(|rest| rest.chars().count() == 1 && !rest.starts_with('0'))
    };
    let reserved = matches!(
        stem.as_str(),
        "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
    ) || numbered("COM")
        || numbered("LPT");
    ensure!(
        !reserved
            && !name.contains(['<', '>', ':', '"', '|', '?', '*'])
            && !name.ends_with(['.', ' ']),
        "Windows cannot store a file called {name:?}"
    );
    Ok(())
}

/// The name a clashing local file gets. It depends only on the file, so devices that
/// had the same version agree on it.
fn conflict_path(path: &str, hash: &ContentHash) -> String {
    let (directory, name) = match path.rsplit_once('/') {
        Some((directory, name)) => (format!("{directory}/"), name),
        None => (String::new(), path),
    };
    let tag = hex(&hash[..4]);
    match name.rsplit_once('.') {
        Some((stem, extension)) if !stem.is_empty() => {
            format!("{directory}{stem} (conflict {tag}).{extension}")
        }
        _ => format!("{directory}{name} (conflict {tag})"),
    }
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn load_base(root: &Path, binding: &str) -> Result<Base> {
    let text = match fs::read_to_string(root.join(STATE)) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Base::new()),
        Err(error) => return Err(error).context("cannot read the sync state"),
    };
    // Anything unexpected means no base, which deletes nothing.
    Ok(parse_base(&text, binding).unwrap_or_default())
}

/// The version, the binding, then `hash size modified path` lines, then `end`. Paths
/// hold no control characters.
fn parse_base(text: &str, binding: &str) -> Option<Base> {
    let body = text
        .strip_prefix(&format!("{STATE_VERSION}\n{binding}\n"))?
        .strip_suffix("end\n")?;
    body.lines()
        .map(|line| {
            let mut fields = line.splitn(4, ' ');
            let hash = *blake3::Hash::from_hex(fields.next()?).ok()?.as_bytes();
            let size = fields.next()?.parse().ok()?;
            let modified = match fields.next()? {
                "-" => None,
                time => Some(time.parse().ok()?),
            };
            let known = Known {
                hash,
                size,
                modified,
            };
            Some((fields.next()?.to_owned(), known))
        })
        .collect()
}

fn save_base(root: &Path, binding: &str, base: &Base) -> Result<()> {
    let mut text = format!("{STATE_VERSION}\n{binding}\n");
    for (path, known) in base {
        let modified = known
            .modified
            .map_or_else(|| "-".to_owned(), |time| time.to_string());
        text += &format!("{} {} {modified} {path}\n", hex(&known.hash), known.size);
    }
    text += "end\n";
    let part = root.join(format!("{PART}state"));
    fs::write(&part, text)
        .and_then(|()| fs::rename(&part, root.join(STATE)))
        .context("cannot save the sync state")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::{Cell, RefCell};

    /// A file's bytes and the hashes that lost to it.
    type Stored = (Vec<u8>, Vec<ContentHash>);

    /// The folder's contents, shared by the devices of a test.
    #[derive(Default)]
    struct Fake {
        files: RefCell<BTreeMap<String, Stored>>,
        offline: Cell<bool>,
        reads: Cell<u32>,
        /// An edit from elsewhere that lands while a file is being sent or removed.
        arriving: RefCell<Option<(String, Vec<u8>)>>,
    }

    fn hash(bytes: &[u8]) -> ContentHash {
        blake3::hash(bytes).into()
    }

    impl Fake {
        fn put(&self, path: &str, bytes: &[u8]) {
            self.files
                .borrow_mut()
                .insert(path.into(), (bytes.to_vec(), Vec::new()));
        }

        fn arrive(&self) {
            if let Some((path, bytes)) = self.arriving.take() {
                self.put(&path, &bytes);
            }
        }

        fn get(&self, path: &str) -> Option<Vec<u8>> {
            self.files
                .borrow()
                .get(path)
                .map(|(bytes, _)| bytes.clone())
        }
    }

    impl Folder for Fake {
        fn files(&self) -> Result<BTreeMap<String, RemoteFile>> {
            let files = self.files.borrow();
            Ok(files
                .iter()
                .map(|(path, (bytes, lost))| {
                    let file = RemoteFile {
                        hash: hash(bytes),
                        lost: lost.clone(),
                    };
                    (path.clone(), file)
                })
                .collect())
        }

        fn upload(
            &self,
            source: &Path,
            path: &str,
            replacing: Option<ContentHash>,
        ) -> Result<ContentHash> {
            ensure!(!self.offline.get(), "offline");
            self.reads.set(self.reads.get() + 1);
            let bytes = fs::read(source)?;
            self.arrive();
            ensure!(self.get(path).map(|b| hash(&b)) == replacing, "changed");
            self.put(path, &bytes);
            Ok(hash(&bytes))
        }

        fn download(&self, path: &str, target: &Path) -> Result<()> {
            ensure!(!self.offline.get(), "offline");
            Ok(fs::write(target, self.get(path).context("gone")?)?)
        }

        fn remove(&self, files: &[(String, ContentHash)]) -> Result<Vec<String>> {
            self.arrive();
            let mut changed = Vec::new();
            for (path, expected) in files {
                if self
                    .get(path)
                    .is_some_and(|bytes| hash(&bytes) != *expected)
                {
                    changed.push(path.clone());
                } else {
                    self.files.borrow_mut().remove(path);
                }
            }
            Ok(changed)
        }

        fn is_fatal(&self, error: &anyhow::Error) -> bool {
            error.to_string() == "offline"
        }
    }

    struct Dir(PathBuf);

    impl Drop for Dir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    impl Dir {
        fn new(name: &str) -> Self {
            let path = std::env::temp_dir()
                .join(format!("sharely-directory-{name}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&path);
            fs::create_dir_all(&path).unwrap();
            Self(path)
        }

        fn write(&self, path: &str, bytes: &[u8]) {
            let target = self.0.join(path);
            fs::create_dir_all(target.parent().unwrap()).unwrap();
            fs::write(target, bytes).unwrap();
        }

        fn read(&self, path: &str) -> Option<Vec<u8>> {
            fs::read(self.0.join(path)).ok()
        }

        fn delete(&self, path: &str) {
            fs::remove_file(self.0.join(path)).unwrap();
        }

        fn sync(&self, folder: &Fake) -> DirectoryReport {
            sync_directory(&self.0, b"folder and device", folder).unwrap()
        }
    }

    #[test]
    fn every_combination_of_changes_has_one_answer() {
        let (a, b, c) = (Some([1; 32]), Some([2; 32]), Some([3; 32]));
        let check = |base, disk, folder: Option<ContentHash>, expected| {
            let remote = folder.map(|hash| RemoteFile {
                hash,
                lost: Vec::new(),
            });
            assert_eq!(decide(base, disk, remote.as_ref()), expected);
        };
        check(a, a, a, None);
        check(a, None, None, None);
        check(None, a, a, None);
        check(a, b, b, None);
        check(a, b, a, Some(Action::Upload));
        check(a, a, b, Some(Action::Download));
        check(a, None, a, Some(Action::DeleteInFolder));
        check(a, a, None, Some(Action::DeleteOnDisk));
        check(None, a, None, Some(Action::Upload));
        check(None, None, a, Some(Action::Download));
        // An edit beats a deletion.
        check(a, b, None, Some(Action::Upload));
        check(a, None, b, Some(Action::Download));
        check(a, b, c, Some(Action::KeepBoth));
        check(None, a, b, Some(Action::KeepBoth));
        let remote = RemoteFile {
            hash: [2; 32],
            lost: vec![[1; 32]],
        };
        assert_eq!(decide(a, a, Some(&remote)), Some(Action::KeepBoth));
    }

    #[test]
    fn two_directories_follow_each_other() {
        let folder = Fake::default();
        let (a, b) = (Dir::new("follow-a"), Dir::new("follow-b"));
        a.write("notes/été.txt", b"one");
        a.write("empty", b"");
        a.write(".DS_Store", b"system");
        assert_eq!(a.sync(&folder).uploaded, ["empty", "notes/été.txt"]);
        assert_eq!(b.sync(&folder).downloaded, ["empty", "notes/été.txt"]);
        assert_eq!(b.read("notes/été.txt").unwrap(), b"one");
        assert_eq!(b.read(".DS_Store"), None);
        assert_eq!(b.sync(&folder), DirectoryReport::default());

        b.write("notes/été.txt", b"two");
        b.delete("empty");
        let report = b.sync(&folder);
        assert_eq!(report.uploaded, ["notes/été.txt"]);
        assert_eq!(report.deleted_in_folder, ["empty"]);
        a.sync(&folder);
        assert_eq!(a.read("notes/été.txt").unwrap(), b"two");
        assert_eq!(a.read("empty"), None);

        // The last file of a directory takes the directory with it.
        b.delete("notes/été.txt");
        b.sync(&folder);
        assert_eq!(a.sync(&folder).deleted_on_disk, ["notes/été.txt"]);
        assert!(!a.0.join("notes").exists());
        assert!(a.0.exists());
    }

    #[test]
    fn clashing_edits_keep_both_files_everywhere() {
        let folder = Fake::default();
        let (a, b) = (Dir::new("clash-a"), Dir::new("clash-b"));
        a.write("d/plan.txt", b"base");
        a.sync(&folder);
        b.sync(&folder);
        a.write("d/plan.txt", b"from a");
        b.write("d/plan.txt", b"from b!");
        a.sync(&folder);
        let aside = conflict_path("d/plan.txt", &hash(b"from b!"));
        assert_eq!(b.sync(&folder).conflicts, [aside.as_str()]);
        a.sync(&folder);
        for dir in [&a, &b] {
            assert_eq!(dir.read("d/plan.txt").unwrap(), b"from a");
            assert_eq!(dir.read(&aside).unwrap(), b"from b!");
            assert_eq!(dir.sync(&folder), DirectoryReport::default());
        }

        // An edit that was sent, but lost to one saved at the same moment, is kept.
        a.write("d/plan.txt", b"sent by a");
        a.sync(&folder);
        folder.files.borrow_mut().insert(
            "d/plan.txt".into(),
            (b"winner".to_vec(), vec![hash(b"sent by a")]),
        );
        let aside = conflict_path("d/plan.txt", &hash(b"sent by a"));
        assert_eq!(a.sync(&folder).conflicts, [aside.as_str()]);
        assert_eq!(a.read("d/plan.txt").unwrap(), b"winner");
        assert_eq!(a.read(&aside).unwrap(), b"sent by a");
        // Another device that already had that version agrees on the name.
        assert_eq!(
            conflict_path(".env", &[0xab; 32]),
            ".env (conflict abababab)"
        );
    }

    #[test]
    fn a_missing_or_replaced_directory_deletes_nothing() {
        let folder = Fake::default();
        let a = Dir::new("missing");
        a.write("photo.jpg", b"photo");
        a.sync(&folder);
        fs::remove_dir_all(&a.0).unwrap();
        assert!(sync_directory(&a.0, b"folder and device", &folder).is_err());
        assert!(folder.get("photo.jpg").is_some());
        // An empty mount point in its place.
        fs::create_dir(&a.0).unwrap();
        assert_eq!(a.sync(&folder).downloaded, ["photo.jpg"]);

        // Another folder's or device's state is no base either.
        a.delete("photo.jpg");
        let report = sync_directory(&a.0, b"other", &folder).unwrap();
        assert_eq!(report.downloaded, ["photo.jpg"]);
        // Nor is one cut short.
        let state = a.0.join(STATE);
        let text = fs::read_to_string(&state).unwrap();
        fs::write(&state, &text[..text.len() - 6]).unwrap();
        a.delete("photo.jpg");
        let report = sync_directory(&a.0, b"other", &folder).unwrap();
        assert_eq!(report.downloaded, ["photo.jpg"]);
    }

    #[test]
    fn hostile_and_unusable_paths_stay_out() {
        let folder = Fake::default();
        let a = Dir::new("hostile");
        a.write("fine", b"fine");
        a.write("file", b"a file here");
        for path in ["../escape", "/etc/x", ".SHARELY-state", "file/inside"] {
            folder.put(path, b"x");
        }
        let report = a.sync(&folder);
        assert!(report.downloaded.is_empty(), "{report:?}");
        assert!(!a.0.parent().unwrap().join("escape").exists());
        assert_eq!(a.read("file").unwrap(), b"a file here");
        assert_eq!(report.uploaded, ["file", "fine"]);

        for name in ["CON", "nul.txt", "com1", "a:b", "dot.", "space ", "what?"] {
            assert!(check_windows_name(name).is_err(), "{name}");
        }
        for name in ["console", "com10", "com0", "a.b", ".hidden"] {
            assert!(check_windows_name(name).is_ok(), "{name}");
        }
    }

    #[cfg(unix)]
    #[test]
    fn links_are_not_followed_and_do_not_look_like_deletions() {
        let folder = Fake::default();
        let (a, outside) = (Dir::new("links"), Dir::new("links-outside"));
        a.write("d/kept.txt", b"kept");
        a.sync(&folder);
        fs::remove_dir_all(a.0.join("d")).unwrap();
        std::os::unix::fs::symlink(&outside.0, a.0.join("d")).unwrap();
        folder.put("d/new.txt", b"new");
        let report = a.sync(&folder);
        assert!(report.deleted_in_folder.is_empty() && report.downloaded.is_empty());
        assert_eq!(report.skipped.len(), 1, "{report:?}");
        assert!(folder.get("d/kept.txt").is_some());
        assert_eq!(fs::read_dir(&outside.0).unwrap().count(), 0);
    }

    #[test]
    fn a_lost_connection_keeps_what_was_done_and_an_unchanged_file_is_not_sent_again() {
        let folder = Fake::default();
        let a = Dir::new("offline");
        a.write("one", b"1");
        a.sync(&folder);
        a.write("two", b"2");
        a.delete("one");
        folder.offline.set(true);
        assert!(sync_directory(&a.0, b"folder and device", &folder).is_err());
        assert_eq!(folder.get("one"), None, "the deletion had been made");
        folder.offline.set(false);
        let report = a.sync(&folder);
        assert_eq!(report.uploaded, ["two"]);
        assert!(report.downloaded.is_empty());
        assert_eq!(a.sync(&folder), DirectoryReport::default());
        assert_eq!(folder.reads.get(), 2);
    }

    #[test]
    fn an_edit_arriving_during_the_sync_is_not_overwritten() {
        let folder = Fake::default();
        let a = Dir::new("arriving");
        a.write("edited", b"base");
        a.write("deleted", b"base");
        a.sync(&folder);

        a.write("edited", b"mine");
        folder
            .arriving
            .replace(Some(("edited".into(), b"theirs".to_vec())));
        assert_eq!(a.sync(&folder).skipped.len(), 1);
        assert_eq!(folder.get("edited").unwrap(), b"theirs");
        assert_eq!(a.sync(&folder).conflicts.len(), 1);

        a.delete("deleted");
        folder
            .arriving
            .replace(Some(("deleted".into(), b"newer".to_vec())));
        assert_eq!(a.sync(&folder).skipped.len(), 1);
        assert_eq!(a.sync(&folder).downloaded, ["deleted"]);
        assert_eq!(a.read("deleted").unwrap(), b"newer");
    }

    #[test]
    fn only_one_run_at_a_time() {
        let a = Dir::new("lock");
        let lock = fs::File::create(a.0.join(LOCK)).unwrap();
        lock.lock().unwrap();
        let error = sync_directory(&a.0, b"x", &Fake::default()).unwrap_err();
        assert!(error.to_string().contains("already"), "{error}");
    }
}
