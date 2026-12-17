//! Font metadata and glyph coverage for TTF, OTF and WOFF2.
//!
//! WOFF2 files are decompressed in memory with `wuff` only to read the name
//! table and cmap. The browser receives the original file for `@font-face`.

use std::collections::BTreeSet;
use std::fs;
use std::path::Path;

use serde::Serialize;
use ttf_parser::{Face, name_id};

use crate::error::{AppError, AppResult, guard, io_error};
use crate::files::extension_of;

pub const MAX_FONT_BYTES: u64 = 128 * 1024 * 1024;
pub const MAX_CODEPOINTS: usize = 60_000;

#[derive(Clone, Debug, Serialize)]
pub struct FontInfo {
    pub family: String,
    pub subfamily: String,
    pub glyph_count: u32,
    pub units_per_em: u16,
    pub weight: u16,
    pub italic: bool,
    pub codepoints: Vec<u32>,
    pub format: String,
}

fn read_limited(path: &Path) -> AppResult<Vec<u8>> {
    let metadata = fs::metadata(path).map_err(|error| io_error("file_not_found", error))?;
    if metadata.len() > MAX_FONT_BYTES {
        return Err(AppError::new("file_too_large"));
    }
    fs::read(path).map_err(|error| io_error("font_corrupt", error))
}

fn name_for(face: &Face<'_>, wanted: u16) -> Option<String> {
    let mut fallback = None;
    for name in face.names() {
        if name.name_id != wanted {
            continue;
        }
        let Some(text) = name.to_string() else {
            continue;
        };
        if text.trim().is_empty() {
            continue;
        }
        if name.is_unicode() && name.language_id == 0x0409 {
            return Some(text);
        }
        if fallback.is_none() {
            fallback = Some(text);
        }
    }
    fallback
}

fn family_name(face: &Face<'_>) -> String {
    name_for(face, name_id::TYPOGRAPHIC_FAMILY)
        .or_else(|| name_for(face, name_id::FAMILY))
        .unwrap_or_else(|| "Unknown".to_string())
}

pub fn parse_font_bytes(data: &[u8], format: &str) -> AppResult<FontInfo> {
    let face = Face::parse(data, 0).map_err(|_| AppError::new("font_corrupt"))?;
    let mut codepoints = BTreeSet::new();
    if let Some(cmap) = face.tables().cmap {
        for subtable in cmap.subtables {
            if !subtable.is_unicode() {
                continue;
            }
            subtable.codepoints(|code| {
                if codepoints.len() < MAX_CODEPOINTS && code <= 0x10FFFF {
                    codepoints.insert(code);
                }
            });
        }
    }
    Ok(FontInfo {
        family: family_name(&face),
        subfamily: name_for(&face, name_id::SUBFAMILY).unwrap_or_else(|| "Regular".to_string()),
        glyph_count: face.number_of_glyphs() as u32,
        units_per_em: face.units_per_em(),
        weight: face.weight().to_number(),
        italic: face.is_italic(),
        codepoints: codepoints.into_iter().collect(),
        format: format.to_string(),
    })
}

/// Reads font info. `load_bytes` is what actually touches the disk and is
/// separated from `inspect_font` so the parser can be tested on synthetic
/// bytes directly.
pub fn inspect_font(path: &Path) -> AppResult<FontInfo> {
    guard("font_corrupt", || {
        let ext = extension_of(path);
        let data = read_limited(path)?;
        if ext == "woff2" {
            let decompressed =
                wuff::decompress_woff2(&data).map_err(|_| AppError::new("font_corrupt"))?;
            parse_font_bytes(&decompressed, "WOFF2")
        } else if ext == "ttf" {
            parse_font_bytes(&data, "TTF")
        } else if ext == "otf" {
            parse_font_bytes(&data, "OTF")
        } else {
            Err(AppError::new("unsupported_format"))
        }
    })
}

/// Bytes handed to the browser for `@font-face`. WOFF2 stays as is, WOFF1
/// is not supported.
pub fn font_bytes(path: &Path) -> AppResult<Vec<u8>> {
    read_limited(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Builds a minimal valid TrueType font with one mapped glyph at "A".
    pub(crate) fn minimal_ttf() -> Vec<u8> {
        let mut tables: Vec<(&[u8; 4], Vec<u8>)> = Vec::new();

        // head: 54 bytes
        let mut head = vec![0u8; 54];
        head[0..4].copy_from_slice(&0x0001_0000u32.to_be_bytes());
        head[4..8].copy_from_slice(&0x0001_0000u32.to_be_bytes());
        head[12..16].copy_from_slice(&0x5F0F_3CF5u32.to_be_bytes());
        head[16..18].copy_from_slice(&0x0003u16.to_be_bytes()); // unitsPerEm low? flags placeholder
        head[18..20].copy_from_slice(&1000u16.to_be_bytes()); // unitsPerEm at offset 18
        head[20..28].copy_from_slice(&[0u8; 8]); // created
        head[28..36].copy_from_slice(&[0u8; 8]); // modified
        head[36..38].copy_from_slice(&0i16.to_be_bytes()); // xMin
        head[38..40].copy_from_slice(&0i16.to_be_bytes()); // yMin
        head[40..42].copy_from_slice(&500i16.to_be_bytes()); // xMax
        head[42..44].copy_from_slice(&700i16.to_be_bytes()); // yMax
        head[44..46].copy_from_slice(&0u16.to_be_bytes()); // macStyle
        head[46..48].copy_from_slice(&8u16.to_be_bytes()); // lowestRecPPEM
        head[50..52].copy_from_slice(&0i16.to_be_bytes()); // indexToLocFormat = 0 (short)
        tables.push((b"head", head));

        // hhea: 36 bytes
        let mut hhea = vec![0u8; 36];
        hhea[0..4].copy_from_slice(&0x0001_0000u32.to_be_bytes());
        hhea[4..6].copy_from_slice(&800i16.to_be_bytes());
        hhea[6..8].copy_from_slice(&(-200i16).to_be_bytes());
        hhea[10..12].copy_from_slice(&500u16.to_be_bytes()); // advanceWidthMax
        hhea[16..18].copy_from_slice(&1i16.to_be_bytes()); // numberOfHMetrics at 34 actually
        hhea[34..36].copy_from_slice(&2u16.to_be_bytes());
        tables.push((b"hhea", hhea));

        // maxp: version 1.0, 2 glyphs
        let mut maxp = vec![0u8; 32];
        maxp[0..4].copy_from_slice(&0x0001_0000u32.to_be_bytes());
        maxp[4..6].copy_from_slice(&2u16.to_be_bytes());
        tables.push((b"maxp", maxp));

        // hmtx: 2 glyphs
        let mut hmtx = vec![0u8; 8];
        hmtx[0..2].copy_from_slice(&500u16.to_be_bytes());
        hmtx[4..6].copy_from_slice(&500u16.to_be_bytes());
        tables.push((b"hmtx", hmtx));

        // loca short format: 3 offsets in words
        let glyph1: Vec<u8> = vec![
            0, 1, 0, 0, // numberOfContours = 1, bbox xMin
            0, 0, 0, 0, // yMin, xMax, yMax
            0, 0, 0, 0, 0, 0, 0, 0, 0, 0, // endPtsOfContours = 0
            0, 0, // instructionLength
            0x01, 0x01, 0x01, // flags for 3 points: on curve, x/y same? simplified
            0x00, 0x00, 0x00, 0x00, 0x00, 0x00, // coordinates
        ];
        let glyph0: Vec<u8> = Vec::new();
        let mut loca = Vec::new();
        loca.extend_from_slice(&0u16.to_be_bytes());
        let mid = glyph0.len().div_ceil(2) as u16;
        loca.extend_from_slice(&mid.to_be_bytes());
        let end = (glyph0.len() + glyph1.len()).div_ceil(2) as u16;
        loca.extend_from_slice(&end.to_be_bytes());
        tables.push((b"loca", loca));

        let mut glyf = glyph0.clone();
        glyf.extend_from_slice(&glyph1);
        while !glyf.len().is_multiple_of(2) {
            glyf.push(0);
        }
        tables.push((b"glyf", glyf));

        // cmap format 4, platform 3 encoding 1, one segment for 'A' (0x41)
        let mut subtable = Vec::new();
        subtable.extend_from_slice(&4u16.to_be_bytes()); // format
        subtable.extend_from_slice(&32u16.to_be_bytes()); // length
        subtable.extend_from_slice(&0u16.to_be_bytes()); // language
        subtable.extend_from_slice(&4u16.to_be_bytes()); // segCountX2 = 2 segments * 2
        subtable.extend_from_slice(&4u16.to_be_bytes()); // searchRange
        subtable.extend_from_slice(&1u16.to_be_bytes()); // entrySelector
        subtable.extend_from_slice(&0u16.to_be_bytes()); // rangeShift
        subtable.extend_from_slice(&0x41u16.to_be_bytes()); // endCode
        subtable.extend_from_slice(&0xFFFFu16.to_be_bytes());
        subtable.extend_from_slice(&0u16.to_be_bytes()); // reservedPad
        subtable.extend_from_slice(&0x41u16.to_be_bytes()); // startCode
        subtable.extend_from_slice(&0xFFFFu16.to_be_bytes());
        subtable.extend_from_slice(&(-64i16).to_be_bytes()); // Maps 0x41 to glyph 1.
        subtable.extend_from_slice(&1u16.to_be_bytes());
        subtable.extend_from_slice(&0u16.to_be_bytes()); // idRangeOffset
        subtable.extend_from_slice(&0u16.to_be_bytes());
        let mut cmap = Vec::new();
        cmap.extend_from_slice(&0u16.to_be_bytes()); // version
        cmap.extend_from_slice(&1u16.to_be_bytes()); // numTables
        cmap.extend_from_slice(&3u16.to_be_bytes()); // platform 3
        cmap.extend_from_slice(&1u16.to_be_bytes()); // encoding 1
        cmap.extend_from_slice(&12u32.to_be_bytes()); // offset
        cmap.extend_from_slice(&subtable);
        tables.push((b"cmap", cmap));

        // name: family "Vault Test", subfamily "Regular" (Windows unicode)
        let mut name = Vec::new();
        let mut records: Vec<(u16, u16, Vec<u8>)> = Vec::new();
        for (id, text) in [(1u16, "Vault Test"), (2, "Regular")] {
            let mut encoded = Vec::new();
            for unit in text.encode_utf16() {
                encoded.extend_from_slice(&unit.to_be_bytes());
            }
            records.push((id, encoded.len() as u16, encoded));
        }
        let string_offset = 6 + 12 * records.len() as u16;
        let mut offset = 0u16;
        name.extend_from_slice(&0u16.to_be_bytes());
        name.extend_from_slice(&(records.len() as u16).to_be_bytes());
        name.extend_from_slice(&string_offset.to_be_bytes());
        for (id, length, _) in &records {
            name.extend_from_slice(&3u16.to_be_bytes());
            name.extend_from_slice(&1u16.to_be_bytes());
            name.extend_from_slice(&0x0409u16.to_be_bytes());
            name.extend_from_slice(&id.to_be_bytes());
            name.extend_from_slice(&length.to_be_bytes());
            name.extend_from_slice(&offset.to_be_bytes());
            offset += *length;
        }
        for (_, _, encoded) in &records {
            name.extend_from_slice(encoded);
        }
        tables.push((b"name", name));

        // post: version 3.0, 32 bytes
        let mut post = vec![0u8; 32];
        post[0..4].copy_from_slice(&0x0003_0000u32.to_be_bytes());
        tables.push((b"post", post));

        // OS/2 minimal 78 bytes
        let mut os2 = vec![0u8; 78];
        os2[0..2].copy_from_slice(&4u16.to_be_bytes());
        os2[4..6].copy_from_slice(&400u16.to_be_bytes());
        tables.push((b"OS/2", os2));

        tables.sort_by(|a, b| a.0.cmp(b.0));
        let count = tables.len() as u16;
        let mut font = Vec::new();
        font.extend_from_slice(&0x0001_0000u32.to_be_bytes());
        font.extend_from_slice(&count.to_be_bytes());
        font.extend_from_slice(&64u16.to_be_bytes());
        font.extend_from_slice(&4u16.to_be_bytes());
        font.extend_from_slice(&16u16.to_be_bytes());
        let mut offset = 12 + 16 * tables.len() as u32;
        let mut records = Vec::new();
        let mut body = Vec::new();
        for (tag, data) in &tables {
            let padded = (data.len() + 3) & !3;
            records.push((*tag, data.len() as u32, offset, table_checksum(data)));
            body.extend_from_slice(data);
            body.extend(std::iter::repeat_n(0u8, padded - data.len()));
            offset += padded as u32;
        }
        for (tag, length, offset, checksum) in records {
            font.extend_from_slice(tag);
            font.extend_from_slice(&checksum.to_be_bytes());
            font.extend_from_slice(&offset.to_be_bytes());
            font.extend_from_slice(&length.to_be_bytes());
        }
        font.extend_from_slice(&body);
        font
    }

    fn table_checksum(data: &[u8]) -> u32 {
        let mut sum = 0u32;
        for chunk in data.chunks(4) {
            let mut word = [0u8; 4];
            word[..chunk.len()].copy_from_slice(chunk);
            sum = sum.wrapping_add(u32::from_be_bytes(word));
        }
        sum
    }

    #[test]
    fn parses_minimal_font() {
        let bytes = minimal_ttf();
        let info = parse_font_bytes(&bytes, "TTF").unwrap();
        assert_eq!(info.family, "Vault Test");
        assert_eq!(info.subfamily, "Regular");
        assert_eq!(info.glyph_count, 2);
        assert!(info.codepoints.contains(&0x41));
        assert_eq!(info.units_per_em, 1000);
    }

    #[test]
    fn rejects_garbage_font() {
        assert_eq!(
            parse_font_bytes(b"nope", "TTF").unwrap_err().code,
            "font_corrupt"
        );
    }
}
