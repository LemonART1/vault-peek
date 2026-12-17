//! DDS decoding on top of the `dds` crate: BC1 to BC7, uncompressed formats,
//! mip levels and cube map faces.

use std::fs;
use std::io::Cursor;
use std::path::Path;

use dds::{ColorFormat, DataLayout, Decoder, ImageViewMut, Size};
use serde::Serialize;

use crate::error::{AppError, AppResult, io_error};

pub const MAX_FILE_BYTES: u64 = 512 * 1024 * 1024;
pub const MAX_PIXELS: u64 = 268_435_456; // 1 GiB RGBA budget

#[derive(Clone, Debug, Serialize)]
pub struct DdsMeta {
    pub width: u32,
    pub height: u32,
    pub mipmaps: u32,
    pub faces: u32,
    pub format: String,
    pub cube: bool,
    pub volume: bool,
    pub array_len: u32,
}

#[derive(Debug)]
pub struct DdsImage {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
    pub meta: DdsMeta,
}

fn corrupt() -> AppError {
    AppError::new("image_corrupt")
}

fn read_file(path: &Path) -> AppResult<Vec<u8>> {
    let metadata = fs::metadata(path).map_err(|error| io_error("file_not_found", error))?;
    if metadata.len() > MAX_FILE_BYTES {
        return Err(AppError::new("image_too_large"));
    }
    fs::read(path).map_err(|error| io_error("image_corrupt", error))
}

fn meta_from_decoder<R: std::io::Read>(decoder: &Decoder<R>) -> DdsMeta {
    let layout = decoder.layout();
    let size = decoder.main_size();
    let array = layout.texture_array();
    let array_len = array.map(|value| value.len() as u32).unwrap_or(1);
    DdsMeta {
        width: size.width,
        height: size.height,
        mipmaps: decoder.header().mipmap_count().get(),
        faces: if layout.is_cube_map() { 6 } else { 1 },
        format: format!("{:?}", decoder.format()),
        cube: layout.is_cube_map(),
        volume: layout.is_volume(),
        array_len,
    }
}

pub fn read_meta(path: &Path) -> AppResult<DdsMeta> {
    let bytes = read_file(path)?;
    let decoder = Decoder::new(Cursor::new(bytes)).map_err(|_| AppError::new("image_corrupt"))?;
    Ok(meta_from_decoder(&decoder))
}

fn check_size(width: u32, height: u32) -> AppResult<()> {
    if width == 0 || height == 0 {
        return Err(corrupt());
    }
    let pixels = width as u64 * height as u64;
    if pixels > MAX_PIXELS || width > 65535 || height > 65535 {
        return Err(AppError::new("image_too_large"));
    }
    Ok(())
}

fn decode_surface<R: std::io::Read>(
    decoder: &mut Decoder<R>,
    width: u32,
    height: u32,
) -> AppResult<Vec<u8>> {
    check_size(width, height)?;
    let pixels = width as u64 * height as u64;
    let mut data = vec![0u8; pixels as usize * 4];
    let size = Size::new(width, height);
    let view = ImageViewMut::new(&mut data, size, ColorFormat::RGBA_U8).ok_or_else(corrupt)?;
    decoder
        .read_surface(view)
        .map_err(|_| AppError::new("image_corrupt"))?;
    Ok(data)
}

/// Decodes a DDS file at the requested mip level and cube face.
/// Mip and face indexes outside the file fall back to 0.
pub fn decode_file(path: &Path, mip: u32, face: u32) -> AppResult<DdsImage> {
    let bytes = read_file(path)?;
    let mut decoder =
        Decoder::new(Cursor::new(bytes)).map_err(|_| AppError::new("image_corrupt"))?;
    let meta = meta_from_decoder(&decoder);
    check_size(meta.width, meta.height)?;

    if meta.cube {
        let width = meta.width;
        let height = meta.height;
        let sheet_w = width.checked_mul(4).ok_or_else(corrupt)?;
        let sheet_h = height.checked_mul(3).ok_or_else(corrupt)?;
        let sheet_pixels = sheet_w as u64 * sheet_h as u64;
        if sheet_pixels > MAX_PIXELS {
            return Err(AppError::new("image_too_large"));
        }
        let mut sheet = vec![0u8; sheet_pixels as usize * 4];
        let view = ImageViewMut::new(
            &mut sheet,
            Size::new(sheet_w, sheet_h),
            ColorFormat::RGBA_U8,
        )
        .ok_or_else(corrupt)?;
        decoder
            .read_cube_map(view)
            .map_err(|_| AppError::new("image_corrupt"))?;
        let face = face.min(5);
        let (col, row) = match face {
            0 => (2u32, 1u32), // +X
            1 => (0, 1),       // -X
            2 => (1, 0),       // +Y
            3 => (1, 2),       // -Y
            4 => (1, 1),       // +Z
            _ => (3, 1),       // -Z
        };
        let row_bytes = width as usize * 4;
        let mut rgba = Vec::with_capacity(row_bytes * height as usize);
        for y in 0..height {
            let start =
                ((row * height + y) as usize * sheet_w as usize + (col * width) as usize) * 4;
            rgba.extend_from_slice(&sheet[start..start + row_bytes]);
        }
        return Ok(DdsImage {
            width,
            height,
            rgba,
            meta,
        });
    }

    if let DataLayout::Texture(_) = decoder.layout() {
        let target_mip = mip.min(meta.mipmaps.saturating_sub(1));
        let mut level = 0u32;
        loop {
            let info = match decoder.surface_info() {
                Some(info) => info,
                None => return Err(corrupt()),
            };
            let size = info.size();
            if level == target_mip {
                let rgba = decode_surface(&mut decoder, size.width, size.height)?;
                return Ok(DdsImage {
                    width: size.width,
                    height: size.height,
                    rgba,
                    meta,
                });
            }
            if level > target_mip || decoder.skip_surface().is_err() {
                return Err(corrupt());
            }
            level += 1;
        }
    }

    // Texture arrays and volumes: show the first level 0 surface.
    let info = decoder.surface_info().ok_or_else(corrupt)?;
    let size = info.size();
    let rgba = decode_surface(&mut decoder, size.width, size.height)?;
    Ok(DdsImage {
        width: size.width,
        height: size.height,
        rgba,
        meta,
    })
}
