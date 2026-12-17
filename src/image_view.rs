//! Image decoding, channel views, float tone mapping and thumbnail encoding.
//!
//! Every decoder runs under `guard`, so a malformed or hostile file comes back
//! as an `AppError` instead of a panic. Size checks happen before pixels are
//! allocated.

use std::fs;
use std::io::Cursor;
use std::path::Path;

use image::codecs::png::{CompressionType, FilterType, PngEncoder};
use image::{DynamicImage, ImageEncoder, ImageReader, Rgba32FImage, RgbaImage};

use crate::dds_view::{self, DdsMeta};
use crate::error::{AppError, AppResult, guard, io_error};
use crate::files::extension_of;
use crate::psd;

pub const MAX_DECODED_BYTES: u64 = 1024 * 1024 * 1024;
pub const PREVIEW_SIDE: u32 = 4096;
pub const LARGE_SIDE: u32 = 8192;
pub const MAX_FILE_BYTES: u64 = 1024 * 1024 * 1024;

#[derive(Debug)]
pub enum Pixels {
    Rgba8(Vec<u8>),
    Rgba32f(Vec<f32>),
}

#[derive(Debug)]
pub struct DecodedImage {
    pub width: u32,
    pub height: u32,
    pub pixels: Pixels,
    pub format: &'static str,
    pub color_space: &'static str,
    pub bits: u8,
    pub animated: bool,
    pub dds: Option<DdsMeta>,
    pub psd_channels: Option<u32>,
}

impl DecodedImage {
    pub fn rgba8(&self) -> Vec<u8> {
        match &self.pixels {
            Pixels::Rgba8(data) => data.clone(),
            Pixels::Rgba32f(data) => tonemap_f32_to_rgba8(data, 1.0),
        }
    }
}

pub fn format_label(ext: &str) -> &'static str {
    match ext {
        "png" => "PNG",
        "jpg" | "jpeg" => "JPEG",
        "webp" => "WebP",
        "bmp" => "BMP",
        "gif" => "GIF",
        "tga" => "TGA",
        "ico" => "ICO",
        "tif" | "tiff" => "TIFF",
        "dds" => "DDS",
        "exr" => "OpenEXR",
        "hdr" => "Radiance HDR",
        "psd" => "PSD",
        _ => "Image",
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Channel {
    Rgb,
    R,
    G,
    B,
    A,
}

/// Builds the grayscale view for one channel or returns the RGB image as is.
pub fn extract_channel(rgba: &[u8], channel: Channel) -> Vec<u8> {
    if channel == Channel::Rgb {
        return rgba.to_vec();
    }
    let mut out = Vec::with_capacity(rgba.len());
    for pixel in rgba.as_chunks::<4>().0 {
        let value = match channel {
            Channel::Rgb => unreachable!(),
            Channel::R => pixel[0],
            Channel::G => pixel[1],
            Channel::B => pixel[2],
            Channel::A => pixel[3],
        };
        out.extend_from_slice(&[value, value, value, 255]);
    }
    out
}

/// Filmic curve so bright HDR values roll off instead of clipping.
pub fn tonemap_pixel(value: f32, exposure: f32) -> u8 {
    let x = (value.max(0.0) * exposure).min(65000.0);
    let mapped = (x * (2.51 * x + 0.03)) / (x * (2.43 * x + 0.59) + 0.14);
    let mapped = mapped.clamp(0.0, 1.0);
    (mapped.powf(1.0 / 2.2) * 255.0 + 0.5) as u8
}

pub fn tonemap_f32_to_rgba8(data: &[f32], exposure: f32) -> Vec<u8> {
    let mut out = Vec::with_capacity(data.len());
    for pixel in data.as_chunks::<4>().0 {
        out.push(tonemap_pixel(pixel[0], exposure));
        out.push(tonemap_pixel(pixel[1], exposure));
        out.push(tonemap_pixel(pixel[2], exposure));
        out.push(255);
    }
    out
}

pub fn check_dimensions(width: u32, height: u32) -> AppResult<()> {
    if width == 0 || height == 0 {
        return Err(AppError::new("image_corrupt"));
    }
    if width > 65535 || height > 65535 {
        return Err(AppError::new("image_too_large"));
    }
    let bytes = width as u64 * height as u64 * 4;
    if bytes > MAX_DECODED_BYTES {
        return Err(AppError::new("image_too_large"));
    }
    Ok(())
}

fn bits_from_color(color: image::ColorType) -> u8 {
    match color {
        image::ColorType::L16
        | image::ColorType::La16
        | image::ColorType::Rgb16
        | image::ColorType::Rgba16 => 16,
        image::ColorType::Rgb32F | image::ColorType::Rgba32F => 32,
        _ => 8,
    }
}

/// Decodes an image file. DDS honours `mip` and `face`; other formats ignore
/// them. EXR and HDR stay in 32 bit float linear space so the interface can
/// apply exposure on the GPU.
pub fn decode_image(path: &Path, mip: u32, face: u32) -> AppResult<DecodedImage> {
    guard("image_corrupt", || decode_image_inner(path, mip, face))
}

fn decode_image_inner(path: &Path, mip: u32, face: u32) -> AppResult<DecodedImage> {
    let ext = extension_of(path);
    if ext == "dds" {
        let dds = dds_view::decode_file(path, mip, face)?;
        return Ok(DecodedImage {
            width: dds.width,
            height: dds.height,
            pixels: Pixels::Rgba8(dds.rgba),
            format: "DDS",
            color_space: "sRGB",
            bits: 8,
            animated: false,
            dds: Some(dds.meta),
            psd_channels: None,
        });
    }
    if ext == "psd" {
        let metadata = fs::metadata(path).map_err(|error| io_error("file_not_found", error))?;
        if metadata.len() > MAX_FILE_BYTES {
            return Err(AppError::new("image_too_large"));
        }
        let bytes = fs::read(path).map_err(|error| io_error("image_corrupt", error))?;
        let psd = psd::decode(&bytes)?;
        return Ok(DecodedImage {
            width: psd.width,
            height: psd.height,
            pixels: Pixels::Rgba8(psd.rgba),
            format: "PSD",
            color_space: "sRGB",
            bits: if psd.depth == 8 { 8 } else { 16 },
            animated: false,
            dds: None,
            psd_channels: Some(psd.channels as u32),
        });
    }
    if ext == "exr" || ext == "hdr" {
        return decode_float_image(path, &ext);
    }

    let metadata = fs::metadata(path).map_err(|error| io_error("file_not_found", error))?;
    if metadata.len() > MAX_FILE_BYTES {
        return Err(AppError::new("image_too_large"));
    }
    // Header check first: a forged PNG that claims huge dimensions is refused
    // before any pixel buffer is allocated.
    let reader = ImageReader::open(path)
        .map_err(|error| io_error("image_corrupt", error))?
        .with_guessed_format()
        .map_err(|error| io_error("image_corrupt", error))?;
    if let Ok((width, height)) = reader.into_dimensions() {
        check_dimensions(width, height)?
    }
    let decoded = ImageReader::open(path)
        .map_err(|error| io_error("image_corrupt", error))?
        .with_guessed_format()
        .map_err(|error| io_error("image_corrupt", error))?
        .decode()
        .map_err(|_| AppError::new("image_corrupt"))?;
    let (width, height) = (decoded.width(), decoded.height());
    check_dimensions(width, height)?;
    let bits = bits_from_color(decoded.color());
    let rgba = decoded.into_rgba8();
    let animated = ext == "gif";
    Ok(DecodedImage {
        width,
        height,
        pixels: Pixels::Rgba8(rgba.into_raw()),
        format: format_label(&ext),
        color_space: "sRGB",
        bits,
        animated,
        dds: None,
        psd_channels: None,
    })
}

fn decode_float_image(path: &Path, ext: &str) -> AppResult<DecodedImage> {
    let metadata = fs::metadata(path).map_err(|error| io_error("file_not_found", error))?;
    if metadata.len() > MAX_FILE_BYTES {
        return Err(AppError::new("image_too_large"));
    }
    let reader = ImageReader::open(path)
        .map_err(|error| io_error("image_corrupt", error))?
        .with_guessed_format()
        .map_err(|error| io_error("image_corrupt", error))?;
    if let Ok((width, height)) = reader.into_dimensions() {
        check_dimensions(width, height)?;
    }
    let decoded = ImageReader::open(path)
        .map_err(|error| io_error("image_corrupt", error))?
        .with_guessed_format()
        .map_err(|error| io_error("image_corrupt", error))?
        .decode()
        .map_err(|_| AppError::new("image_corrupt"))?;
    let (width, height) = (decoded.width(), decoded.height());
    check_dimensions(width, height)?;
    let pixels = match decoded {
        DynamicImage::ImageRgba32F(image) => Pixels::Rgba32f(image.into_raw()),
        DynamicImage::ImageRgb32F(image) => {
            let raw = image.into_raw();
            let mut out = Vec::with_capacity(raw.len() / 3 * 4);
            for pixel in raw.as_chunks::<3>().0 {
                out.extend_from_slice(&[pixel[0], pixel[1], pixel[2], 1.0]);
            }
            Pixels::Rgba32f(out)
        }
        other => {
            let rgba = other.into_rgba8();
            let mut out = Vec::with_capacity(rgba.len() * 4);
            for &value in rgba.as_raw() {
                out.push(value as f32 / 255.0);
            }
            Pixels::Rgba32f(out)
        }
    };
    Ok(DecodedImage {
        width,
        height,
        pixels,
        format: format_label(ext),
        color_space: "Linear",
        bits: 32,
        animated: false,
        dds: None,
        psd_channels: None,
    })
}

fn fit_size(width: u32, height: u32, max_side: u32) -> (u32, u32) {
    let longest = width.max(height);
    if longest <= max_side || longest == 0 {
        return (width, height);
    }
    let scale = max_side as f64 / longest as f64;
    (
        ((width as f64 * scale).round() as u32).max(1),
        ((height as f64 * scale).round() as u32).max(1),
    )
}

pub fn downscale_rgba8(width: u32, height: u32, rgba: &[u8], max_side: u32) -> (u32, u32, Vec<u8>) {
    let (new_w, new_h) = fit_size(width, height, max_side);
    if (new_w, new_h) == (width, height) {
        return (width, height, rgba.to_vec());
    }
    let Some(image) = RgbaImage::from_raw(width, height, rgba.to_vec()) else {
        return (width, height, rgba.to_vec());
    };
    let thumb = image::imageops::thumbnail(&image, new_w, new_h);
    (new_w, new_h, thumb.into_raw())
}

pub fn downscale_rgba32f(
    width: u32,
    height: u32,
    data: &[f32],
    max_side: u32,
) -> (u32, u32, Vec<f32>) {
    let (new_w, new_h) = fit_size(width, height, max_side);
    if (new_w, new_h) == (width, height) {
        return (width, height, data.to_vec());
    }
    let Some(image) = Rgba32FImage::from_raw(width, height, data.to_vec()) else {
        return (width, height, data.to_vec());
    };
    let thumb = image::imageops::thumbnail(&image, new_w, new_h);
    (new_w, new_h, thumb.into_raw())
}

pub fn encode_png(width: u32, height: u32, rgba: &[u8]) -> AppResult<Vec<u8>> {
    let mut out = Vec::new();
    let encoder =
        PngEncoder::new_with_quality(&mut out, CompressionType::Fast, FilterType::Adaptive);
    encoder
        .write_image(rgba, width, height, image::ExtendedColorType::Rgba8)
        .map_err(|_| AppError::new("image_corrupt"))?;
    Ok(out)
}

/// Builds a small PNG preview for the filmstrip cache.
pub fn thumbnail_png(path: &Path, max_side: u32) -> AppResult<Vec<u8>> {
    guard("image_corrupt", || {
        let decoded = decode_image_inner(path, 0, 0)?;
        let (new_w, new_h, rgba) = match decoded.pixels {
            Pixels::Rgba8(data) => downscale_rgba8(decoded.width, decoded.height, &data, max_side),
            Pixels::Rgba32f(data) => {
                let (w, h, small) =
                    downscale_rgba32f(decoded.width, decoded.height, &data, max_side);
                (w, h, tonemap_f32_to_rgba8(&small, 1.0))
            }
        };
        encode_png(new_w, new_h, &rgba)
    })
}

pub fn encode_png_rgba(path: &Path, width: u32, height: u32, rgba: &[u8]) -> AppResult<()> {
    let bytes = encode_png(width, height, rgba)?;
    fs::write(path, bytes).map_err(|error| io_error("image_corrupt", error))
}

pub fn cursor_png(width: u32, height: u32, rgba: &[u8]) -> AppResult<Vec<u8>> {
    let _ = Cursor::new(&rgba);
    encode_png(width, height, rgba)
}
