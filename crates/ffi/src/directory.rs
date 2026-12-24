//! Keeping a directory on disk in line with a synced folder, for desktop apps. They
//! use this crate from Rust, so it is not part of the UniFFI bindings.

use sharely_core::directory::{ContentHash, DirectoryReport, Folder, RemoteFile, sync_directory};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use crate::{SharelyClient, SharelyError, body_path, hash_file, operation_error};

const CHUNK_SIZE: u32 = 1024 * 1024;

impl SharelyClient {
    /// Sync `directory` with the folder `doc_id` in both directions, including the
    /// document itself with the server. Call it when files change and every so
    /// often; it returns once everything is done. `body_directory` is the app's own,
    /// as for `add_folder_file`; only files on their way through stay there.
    /// `changed` gets the ids of documents, of any kind, that edits from other
    /// devices changed on the way: no later `sync_documents` reports them again.
    pub fn sync_directory(
        &self,
        doc_id: Vec<u8>,
        directory: &Path,
        body_directory: &Path,
        changed: impl Fn(Vec<Vec<u8>>),
    ) -> Result<DirectoryReport, SharelyError> {
        let sync = || {
            let report = self.sync_documents(0)?;
            if !report.changed_doc_ids.is_empty() {
                changed(report.changed_doc_ids);
            }
            Ok::<_, SharelyError>(())
        };
        sync()?;
        let mut binding = doc_id.clone();
        binding.extend_from_slice(&self.device.keys.public().device_id());
        let folder = ClientFolder {
            client: self,
            doc_id,
            bodies: body_directory.to_string_lossy().into_owned(),
        };
        let report = sync_directory(directory, &binding, &folder).map_err(|error| {
            let message = format!("{error:#}");
            match error.downcast::<SharelyError>() {
                Ok(error) => error,
                Err(_) => SharelyError::Operation(message),
            }
        });
        // Also after an error: what was done before it should reach the others.
        let sent = sync();
        let report = report?;
        sent?;
        Ok(report)
    }
}

struct ClientFolder<'a> {
    client: &'a SharelyClient,
    doc_id: Vec<u8>,
    bodies: String,
}

impl ClientFolder<'_> {
    /// Run `action`, then drop the body with this hash unless it was there before or
    /// `action` says to keep it.
    fn with_body<T>(
        &self,
        hash: &ContentHash,
        action: impl FnOnce(PathBuf) -> anyhow::Result<(T, bool)>,
    ) -> anyhow::Result<T> {
        let body = body_path(&self.bodies, hash)?;
        let had_it = body.exists();
        let result = action(body.clone());
        if !had_it && !matches!(result, Ok((_, true))) {
            let _ = std::fs::remove_file(&body);
        }
        result.map(|(value, _)| value)
    }
}

impl Folder for ClientFolder<'_> {
    fn files(&self) -> anyhow::Result<BTreeMap<String, RemoteFile>> {
        let id: [u8; 16] = self
            .doc_id
            .clone()
            .try_into()
            .map_err(|_| anyhow::anyhow!("document id must be exactly 16 bytes"))?;
        let engine = self.client.engine.lock().map_err(operation_error)?;
        let doc = engine.document(&id)?;
        anyhow::ensure!(!doc.is_deleted(), "the synced folder was deleted");
        let mut files = BTreeMap::new();
        for (path, entry) in doc.files()? {
            let lost = doc.lost_file_hashes(&path)?;
            let hash = entry.content_hash;
            files.insert(path, RemoteFile { hash, lost });
        }
        Ok(files)
    }

    fn upload(
        &self,
        source: &Path,
        path: &str,
        replacing: Option<ContentHash>,
    ) -> anyhow::Result<ContentHash> {
        // The file may change while it is sent, so send a copy.
        let copy = body_path(&self.bodies, &crypto::random_key())?;
        let copied = std::fs::copy(source, &copy)
            .map_err(operation_error)
            .and_then(|_| hash_file(&copy));
        let result = copied.map_err(anyhow::Error::from).and_then(|(hash, _)| {
            self.with_body(&hash, |body| {
                if !body.exists() {
                    std::fs::rename(&copy, &body)?;
                }
                let file = self.client.add_folder_file_if(
                    self.doc_id.clone(),
                    body.to_string_lossy().into_owned(),
                    path.to_owned(),
                    self.bodies.clone(),
                    CHUNK_SIZE,
                    |doc| {
                        let now = doc.file(path)?.map(|entry| entry.content_hash);
                        anyhow::ensure!(
                            now == replacing,
                            "it changed in the folder during the sync"
                        );
                        Ok(())
                    },
                )?;
                // With the storage full, `resend_folder_file` needs the body later.
                Ok((hash, !file.kept_on_server))
            })
        });
        let _ = std::fs::remove_file(&copy);
        result
    }

    fn download(&self, path: &str, target: &Path) -> anyhow::Result<()> {
        let hash = self
            .client
            .folder_entry(self.doc_id.clone(), path)?
            .content_hash;
        self.with_body(&hash, |_| {
            let body = self.client.fetch_folder_file(
                self.doc_id.clone(),
                path.to_owned(),
                self.bodies.clone(),
            )?;
            std::fs::copy(body, target)?;
            Ok(((), false))
        })
    }

    fn remove(&self, files: &[(String, ContentHash)]) -> anyhow::Result<Vec<String>> {
        let mut changed = Vec::new();
        let mut released = Vec::new();
        self.client.edit_document(self.doc_id.clone(), |doc| {
            for (path, expected) in files {
                match doc.file(path)? {
                    Some(entry) if entry.content_hash != *expected => changed.push(path.clone()),
                    Some(entry) => {
                        released.extend(entry.kept.map(|kept| kept.file_id));
                        doc.remove_file(path)?;
                    }
                    None => {}
                }
            }
            Ok(())
        })?;
        self.client.release_kept_files(released);
        Ok(changed)
    }

    fn is_fatal(&self, error: &anyhow::Error) -> bool {
        matches!(
            error.downcast_ref::<SharelyError>(),
            Some(SharelyError::Network(_))
        )
    }
}
