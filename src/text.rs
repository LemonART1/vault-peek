//! Text preview (first 512 KiB) and hex dump preview (first 4 KiB).

use std::fs::File;
use std::io::Read;
use std::path::Path;

use serde::Serialize;

use crate::error::{AppResult, io_error};

pub const MAX_TEXT_BYTES: u64 = 512 * 1024;
pub const HEX_BYTES: u64 = 4096;

#[derive(Clone, Debug, Serialize)]
pub struct TextPreview {
    pub content: String,
    pub lines: usize,
    pub shown_bytes: u64,
    pub total_size: u64,
    pub truncated: bool,
    pub encoding: String,
}

#[derive(Clone, Debug, Serialize)]
pub struct HexPreview {
    pub bytes: Vec<u8>,
    pub total_size: u64,
    pub truncated: bool,
}

pub fn decode_text_bytes(raw: &[u8]) -> (String, &'static str) {
    if raw.len() >= 2 && raw[0] == 0xFF && raw[1] == 0xFE {
        let units: Vec<u16> = raw[2..]
            .as_chunks::<2>()
            .0
            .iter()
            .map(|pair| u16::from_le_bytes([pair[0], pair[1]]))
            .collect();
        return (String::from_utf16_lossy(&units), "UTF-16 LE");
    }
    if raw.len() >= 2 && raw[0] == 0xFE && raw[1] == 0xFF {
        let units: Vec<u16> = raw[2..]
            .as_chunks::<2>()
            .0
            .iter()
            .map(|pair| u16::from_be_bytes([pair[0], pair[1]]))
            .collect();
        return (String::from_utf16_lossy(&units), "UTF-16 BE");
    }
    if raw.starts_with(&[0xEF, 0xBB, 0xBF]) {
        return (
            String::from_utf8_lossy(&raw[3..]).into_owned(),
            "UTF-8 with BOM",
        );
    }
    if std::str::from_utf8(raw).is_ok() {
        (String::from_utf8_lossy(raw).into_owned(), "UTF-8")
    } else {
        (String::from_utf8_lossy(raw).into_owned(), "UTF-8 (lossy)")
    }
}

pub fn read_text_preview(path: &Path) -> AppResult<TextPreview> {
    let total_size = std::fs::metadata(path)
        .map_err(|error| io_error("file_not_found", error))?
        .len();
    let mut file = File::open(path).map_err(|error| io_error("file_not_found", error))?;
    let mut raw = Vec::with_capacity(total_size.min(MAX_TEXT_BYTES) as usize);
    file.by_ref()
        .take(MAX_TEXT_BYTES)
        .read_to_end(&mut raw)
        .map_err(|error| io_error("file_unreadable", error))?;
    let shown_bytes = raw.len() as u64;
    let (content, encoding) = decode_text_bytes(&raw);
    let lines = content
        .lines()
        .count()
        .max(if content.is_empty() { 0 } else { 1 });
    Ok(TextPreview {
        content,
        lines,
        shown_bytes,
        total_size,
        truncated: total_size > shown_bytes,
        encoding: encoding.to_string(),
    })
}

pub fn read_hex_preview(path: &Path) -> AppResult<HexPreview> {
    let total_size = std::fs::metadata(path)
        .map_err(|error| io_error("file_not_found", error))?
        .len();
    let mut file = File::open(path).map_err(|error| io_error("file_not_found", error))?;
    let mut bytes = Vec::with_capacity(HEX_BYTES as usize);
    file.by_ref()
        .take(HEX_BYTES)
        .read_to_end(&mut bytes)
        .map_err(|error| io_error("file_unreadable", error))?;
    let truncated = total_size > bytes.len() as u64;
    Ok(HexPreview {
        bytes,
        total_size,
        truncated,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn utf16_and_bom_decode() {
        let utf16: Vec<u8> = [0xFFu8, 0xFE]
            .into_iter()
            .chain("Hi".encode_utf16().flat_map(|u| u.to_le_bytes()))
            .collect();
        assert_eq!(decode_text_bytes(&utf16).0, "Hi");
        let bom = [0xEF, 0xBB, 0xBF, b'o', b'k'];
        assert_eq!(
            decode_text_bytes(&bom),
            ("ok".to_string(), "UTF-8 with BOM")
        );
    }
}
