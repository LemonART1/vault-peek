//! Folder listing, format classification and natural sorting.
//!
//! The viewer never recurses and never follows links, so the filmstrip is a
//! flat, bounded list of files that sit directly in the opened folder.

use std::cmp::Ordering;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use serde::Serialize;

use crate::error::{AppError, AppResult, io_error};

pub const MAX_FILES: usize = 5000;

pub const IMAGE_EXTENSIONS: &[&str] = &[
    "png", "jpg", "jpeg", "webp", "bmp", "gif", "tga", "ico", "tif", "tiff", "dds", "exr", "hdr",
    "psd",
];
pub const MODEL_EXTENSIONS: &[&str] = &["gltf", "glb", "obj", "stl", "ply"];
pub const AUDIO_EXTENSIONS: &[&str] = &["wav", "ogg", "flac", "mp3"];
pub const FONT_EXTENSIONS: &[&str] = &["ttf", "otf", "woff2"];
pub const TEXT_EXTENSIONS: &[&str] = &[
    "json", "xml", "toml", "yaml", "yml", "ini", "cfg", "log", "txt", "md", "gd", "cs", "lua",
    "shader", "glsl", "hlsl", "gdshader", "fgd", "vmt", "vmf", "tscn", "tres", "godot", "csv",
    "bat", "ps1", "rs", "js", "css", "html", "htm",
];
/// Formats the program recognises but cannot open yet. They still appear in
/// the strip so the viewer can explain itself instead of hiding the file.
pub const UNSUPPORTED_EXTENSIONS: &[&str] = &["fbx"];

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum FileKind {
    Image,
    Model,
    Audio,
    Font,
    Text,
    Unsupported,
    Other,
}

impl FileKind {
    pub fn rank(self) -> u8 {
        match self {
            FileKind::Image => 0,
            FileKind::Model => 1,
            FileKind::Audio => 2,
            FileKind::Font => 3,
            FileKind::Text => 4,
            FileKind::Unsupported => 5,
            FileKind::Other => 6,
        }
    }

    pub fn is_strip_kind(self) -> bool {
        !matches!(self, FileKind::Other)
    }
}

pub fn extension_of(path: &Path) -> String {
    path.extension()
        .map(|ext| ext.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default()
}

pub fn kind_of_extension(ext: &str) -> Option<FileKind> {
    if IMAGE_EXTENSIONS.contains(&ext) {
        Some(FileKind::Image)
    } else if MODEL_EXTENSIONS.contains(&ext) {
        Some(FileKind::Model)
    } else if AUDIO_EXTENSIONS.contains(&ext) {
        Some(FileKind::Audio)
    } else if FONT_EXTENSIONS.contains(&ext) {
        Some(FileKind::Font)
    } else if TEXT_EXTENSIONS.contains(&ext) {
        Some(FileKind::Text)
    } else if UNSUPPORTED_EXTENSIONS.contains(&ext) {
        Some(FileKind::Unsupported)
    } else {
        None
    }
}

pub fn kind_of_path(path: &Path) -> FileKind {
    kind_of_extension(&extension_of(path)).unwrap_or(FileKind::Other)
}

#[derive(Clone, Debug, Serialize)]
pub struct FileEntry {
    pub path: String,
    pub name: String,
    pub ext: String,
    pub kind: FileKind,
    pub size: u64,
    pub modified: u64,
}

impl FileEntry {
    pub fn path_buf(&self) -> PathBuf {
        PathBuf::from(&self.path)
    }
}

#[derive(Clone, Debug)]
pub struct ScanResult {
    pub entries: Vec<FileEntry>,
    pub total_known: usize,
    pub truncated: bool,
}

pub fn is_reparse_point(path: &Path) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        match path.symlink_metadata() {
            Ok(metadata) => metadata.file_attributes() & 0x400 != 0,
            Err(_) => true,
        }
    }
    #[cfg(not(windows))]
    {
        match path.symlink_metadata() {
            Ok(metadata) => metadata.file_type().is_symlink(),
            Err(_) => true,
        }
    }
}

pub fn modified_ms(metadata: &fs::Metadata) -> u64 {
    metadata
        .modified()
        .ok()
        .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
        .map(|duration| duration.as_millis() as u64)
        .unwrap_or(0)
}

pub fn entry_from_path(path: &Path, metadata: &fs::Metadata) -> Option<FileEntry> {
    let ext = extension_of(path);
    let kind = kind_of_extension(&ext)?;
    Some(FileEntry {
        path: path.to_string_lossy().into_owned(),
        name: path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default(),
        ext,
        kind,
        size: metadata.len(),
        modified: modified_ms(metadata),
    })
}

/// Lists the supported files directly inside `dir`, sorted naturally by name.
pub fn scan_folder(dir: &Path, cap: usize) -> AppResult<ScanResult> {
    let metadata = fs::metadata(dir).map_err(|error| io_error("folder_not_found", error))?;
    if !metadata.is_dir() {
        return Err(AppError::new("folder_not_found"));
    }
    if dir.parent().is_none() {
        return Err(AppError::new("folder_forbidden"));
    }
    let read = fs::read_dir(dir).map_err(|error| io_error("folder_forbidden", error))?;
    let mut entries = Vec::new();
    for item in read {
        let item = match item {
            Ok(item) => item,
            Err(_) => continue,
        };
        let path = item.path();
        // On Windows DirEntry carries the metadata returned by directory enumeration.
        let Ok(metadata) = item.metadata() else {
            continue;
        };
        #[cfg(windows)]
        {
            use std::os::windows::fs::MetadataExt;
            if metadata.file_attributes() & 0x400 != 0 {
                continue;
            }
        }
        if !metadata.is_file() {
            continue;
        }
        if let Some(entry) = entry_from_path(&path, &metadata) {
            entries.push(entry);
        }
    }
    entries.sort_by(|a, b| natural_cmp(&a.name, &b.name));
    let total_known = entries.len();
    let truncated = total_known > cap;
    if truncated {
        entries.truncate(cap);
    }
    Ok(ScanResult {
        entries,
        total_known,
        truncated,
    })
}

/// One file opened from the command line or a drop. Unknown formats are
/// allowed here so the interface can show the generic hex card.
pub fn entry_for_file(path: &Path) -> AppResult<FileEntry> {
    let metadata = fs::metadata(path).map_err(|error| io_error("file_not_found", error))?;
    if !metadata.is_file() {
        return Err(AppError::new("file_not_found"));
    }
    let ext = extension_of(path);
    let kind = kind_of_extension(&ext).unwrap_or(FileKind::Other);
    Ok(FileEntry {
        path: path.to_string_lossy().into_owned(),
        name: path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default(),
        ext,
        kind,
        size: metadata.len(),
        modified: modified_ms(&metadata),
    })
}

pub fn take_number(chars: &mut std::iter::Peekable<std::str::Chars<'_>>) -> (u128, usize) {
    let mut value: u128 = 0;
    let mut length = 0;
    while let Some(ch) = chars.peek().copied() {
        if let Some(digit) = ch.to_digit(10) {
            value = value.saturating_mul(10).saturating_add(digit as u128);
            length += 1;
            chars.next();
        } else {
            break;
        }
    }
    (value, length)
}

/// Case insensitive natural order: `a2` comes before `a10`, `a2` before `a02`.
pub fn natural_cmp(a: &str, b: &str) -> Ordering {
    let mut left = a.chars().peekable();
    let mut right = b.chars().peekable();
    loop {
        match (left.peek().copied(), right.peek().copied()) {
            (None, None) => return a.cmp(b),
            (None, Some(_)) => return Ordering::Less,
            (Some(_), None) => return Ordering::Greater,
            (Some(ch_a), Some(ch_b)) => {
                if ch_a.is_ascii_digit() && ch_b.is_ascii_digit() {
                    let (num_a, len_a) = take_number(&mut left);
                    let (num_b, len_b) = take_number(&mut right);
                    match num_a.cmp(&num_b) {
                        Ordering::Equal => match len_a.cmp(&len_b) {
                            Ordering::Equal => {}
                            other => return other,
                        },
                        other => return other,
                    }
                } else {
                    let low_a = ch_a.to_lowercase().next().unwrap_or(ch_a);
                    let low_b = ch_b.to_lowercase().next().unwrap_or(ch_b);
                    if low_a != low_b {
                        return low_a.cmp(&low_b);
                    }
                    left.next();
                    right.next();
                }
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SortKey {
    Name,
    Type,
    Size,
    Date,
}

pub fn sort_entries(entries: &mut [FileEntry], key: SortKey, ascending: bool) {
    entries.sort_by(|a, b| {
        let ordering = match key {
            SortKey::Name => natural_cmp(&a.name, &b.name),
            SortKey::Type => a
                .kind
                .rank()
                .cmp(&b.kind.rank())
                .then_with(|| natural_cmp(&a.name, &b.name)),
            SortKey::Size => a
                .size
                .cmp(&b.size)
                .then_with(|| natural_cmp(&a.name, &b.name)),
            SortKey::Date => a
                .modified
                .cmp(&b.modified)
                .then_with(|| natural_cmp(&a.name, &b.name)),
        };
        if ascending {
            ordering
        } else {
            ordering.reverse()
        }
    });
}

pub fn filter_entries(entries: &[FileEntry], kind: Option<FileKind>) -> Vec<FileEntry> {
    match kind {
        Some(kind) => entries
            .iter()
            .filter(|entry| entry.kind == kind)
            .cloned()
            .collect(),
        None => entries.to_vec(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn natural_order_handles_numbers() {
        let mut names = vec!["a10.png", "a2.png", "a1.png", "b.png"];
        names.sort_by(|a, b| natural_cmp(a, b));
        assert_eq!(names, vec!["a1.png", "a2.png", "a10.png", "b.png"]);
        assert_eq!(natural_cmp("a2", "a02"), Ordering::Less);
        assert_eq!(natural_cmp("A2", "a2"), Ordering::Less);
    }

    #[test]
    fn extensions_classify() {
        assert_eq!(kind_of_extension("glb"), Some(FileKind::Model));
        assert_eq!(kind_of_extension("dds"), Some(FileKind::Image));
        assert_eq!(kind_of_extension("fbx"), Some(FileKind::Unsupported));
        assert_eq!(kind_of_extension("exe"), None);
    }
}
