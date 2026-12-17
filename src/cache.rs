use std::{
    collections::hash_map::DefaultHasher,
    fs,
    hash::{Hash, Hasher},
    path::{Path, PathBuf},
    sync::Mutex,
};

use crate::{
    error::{AppError, AppResult, io_error},
    image_view,
};

pub struct ThumbnailCache {
    root: PathBuf,
    budget: u64,
    write: Mutex<()>,
}

pub fn key(path: &Path) -> AppResult<String> {
    let metadata = fs::metadata(path).map_err(|e| io_error("file_not_found", e))?;
    let mut hash = DefaultHasher::new();
    (
        "thumbnail-v1",
        path,
        metadata.len(),
        metadata.modified().ok(),
    )
        .hash(&mut hash);
    Ok(format!("{:016x}.png", hash.finish()))
}

impl ThumbnailCache {
    pub fn new(root: PathBuf, budget: u64) -> Self {
        Self {
            root,
            budget,
            write: Mutex::new(()),
        }
    }

    pub fn get(&self, path: &Path) -> AppResult<Vec<u8>> {
        let target = self.root.join(key(path)?);
        if let Ok(bytes) = fs::read(&target) {
            return Ok(bytes);
        }
        let bytes = image_view::thumbnail_png(path, 112)?;
        if bytes.len() as u64 <= self.budget {
            let _lock = self
                .write
                .lock()
                .map_err(|_| AppError::new("internal_error"))?;
            if fs::create_dir_all(&self.root).is_ok()
                && key(path).is_ok_and(|name| self.root.join(name) == target)
            {
                let temp = self.root.join("pending.tmp");
                if fs::write(&temp, &bytes).is_ok() {
                    let _ = fs::rename(&temp, target);
                    self.trim(self.budget);
                }
                let _ = fs::remove_file(temp);
            }
        }
        Ok(bytes)
    }

    pub fn clear(&self) -> AppResult<()> {
        let _lock = self
            .write
            .lock()
            .map_err(|_| AppError::new("internal_error"))?;
        self.trim(0);
        Ok(())
    }

    fn trim(&self, limit: u64) {
        let Ok(files) = fs::read_dir(&self.root) else {
            return;
        };
        let mut entries: Vec<_> = files
            .flatten()
            .filter_map(|entry| {
                let path = entry.path();
                let name = path.file_stem()?.to_str()?;
                if path.extension()?.to_str()? != "png"
                    || name.len() != 16
                    || !name.bytes().all(|digit| digit.is_ascii_hexdigit())
                {
                    return None;
                }
                let info = entry.metadata().ok()?;
                info.is_file()
                    .then_some((info.modified().ok(), info.len(), path))
            })
            .collect();
        entries.sort_unstable();
        let mut total: u64 = entries.iter().map(|entry| entry.1).sum();
        for (_, size, path) in entries {
            if total <= limit {
                break;
            }
            if fs::remove_file(path).is_ok() {
                total -= size;
            }
        }
    }
}
