use sharely_core::ShareEngine;
use std::path::Path;
use std::sync::{Arc, Mutex};
use thiserror::Error;
use zeroize::Zeroize;

uniffi::setup_scaffolding!();

#[derive(Debug, Error, uniffi::Error)]
pub enum SharelyError {
    #[error("{0}")]
    Operation(String),
}

#[derive(Debug, uniffi::Record)]
pub struct ShareSummary {
    pub share_id: Vec<u8>,
    pub chunk_count: u32,
}

#[derive(Debug, uniffi::Record)]
pub struct ChunkRange {
    pub start: u32,
    pub end: u32,
}

#[derive(uniffi::Object)]
pub struct SharelyClient {
    engine: Mutex<ShareEngine>,
}

#[uniffi::export]
impl SharelyClient {
    #[uniffi::constructor]
    pub fn new(database_path: String) -> Result<Arc<Self>, SharelyError> {
        let engine = ShareEngine::open(database_path).map_err(operation_error)?;
        Ok(Arc::new(Self {
            engine: Mutex::new(engine),
        }))
    }

    pub fn create_file_share(
        &self,
        source_path: String,
        chunk_size: u32,
        share_id: Vec<u8>,
    ) -> Result<ShareSummary, SharelyError> {
        let share_id: [u8; 16] = share_id
            .try_into()
            .map_err(|_| SharelyError::Operation("share id must be exactly 16 bytes".into()))?;
        let engine = self.engine.lock().map_err(operation_error)?;
        let (header, _hashes, mut key) = engine
            .create_file_header(Path::new(&source_path), chunk_size, share_id)
            .map_err(operation_error)?;
        key.zeroize();
        Ok(ShareSummary {
            share_id: header.id.to_vec(),
            chunk_count: header.chunk_count,
        })
    }

    pub fn missing_ranges(
        &self,
        share_id: Vec<u8>,
        chunk_count: u32,
    ) -> Result<Vec<ChunkRange>, SharelyError> {
        let share_id: [u8; 16] = share_id
            .try_into()
            .map_err(|_| SharelyError::Operation("share id must be exactly 16 bytes".into()))?;
        let engine = self.engine.lock().map_err(operation_error)?;
        let bitmap = engine
            .resume_bitmap_for(&share_id, chunk_count)
            .map_err(operation_error)?;
        Ok(bitmap
            .missing_ranges(chunk_count)
            .into_iter()
            .map(|(start, end)| ChunkRange { start, end })
            .collect())
    }
}

fn operation_error(error: impl std::fmt::Display) -> SharelyError {
    SharelyError::Operation(error.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn facade_creates_file_share_and_reports_missing_ranges() {
        let directory = std::env::temp_dir().join(format!("sharely-ffi-{}", std::process::id()));
        std::fs::create_dir_all(&directory).unwrap();
        let database = directory.join("client.sqlite");
        let source = directory.join("payload.bin");
        std::fs::write(&source, b"hello world").unwrap();

        let client = SharelyClient::new(database.to_string_lossy().into_owned()).unwrap();
        let share_id = vec![6; 16];
        let summary = client
            .create_file_share(source.to_string_lossy().into_owned(), 4, share_id.clone())
            .unwrap();

        assert_eq!(summary.chunk_count, 3);
        assert_eq!(
            client
                .missing_ranges(share_id, 3)
                .unwrap()
                .iter()
                .map(|range| (range.start, range.end))
                .collect::<Vec<_>>(),
            vec![(0, 3)]
        );

        drop(client);
        let _ = std::fs::remove_dir_all(directory);
    }

    #[test]
    fn rejects_invalid_share_id() {
        let path = std::env::temp_dir().join(format!("sharely-ffi-{}.sqlite", std::process::id()));
        let client = SharelyClient::new(path.to_string_lossy().into_owned()).unwrap();
        assert!(client.missing_ranges(vec![0; 15], 3).is_err());
        drop(client);
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn rejects_zero_chunk_size() {
        let directory =
            std::env::temp_dir().join(format!("sharely-ffi-zero-{}", std::process::id()));
        std::fs::create_dir_all(&directory).unwrap();
        let database = directory.join("client.sqlite");
        let source = directory.join("payload.bin");
        std::fs::write(&source, b"hello").unwrap();

        let client = SharelyClient::new(database.to_string_lossy().into_owned()).unwrap();
        assert!(
            client
                .create_file_share(source.to_string_lossy().into_owned(), 0, vec![8; 16],)
                .is_err()
        );

        drop(client);
        let _ = std::fs::remove_dir_all(directory);
    }
}
