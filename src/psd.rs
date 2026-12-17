//! Minimal PSD reader for the flattened (composite) image.
//!
//! Only the merged picture stored at the end of the file is decoded. Layers,
//! masks and effects are skipped on purpose: the viewer shows what a PSD looks
//! like flattened, not its editor state.

use std::io::Read;

use crate::error::{AppError, AppResult};

pub const MAX_PIXELS: u64 = 268_435_456; // 1 GiB of RGBA pixels

#[derive(Debug)]
pub struct PsdImage {
    pub width: u32,
    pub height: u32,
    pub channels: u16,
    pub depth: u16,
    pub color_mode: u16,
    pub rgba: Vec<u8>,
}

fn corrupt() -> AppError {
    AppError::new("image_corrupt")
}

fn be_u16(data: &[u8], offset: usize) -> AppResult<u16> {
    let bytes = data.get(offset..offset + 2).ok_or_else(corrupt)?;
    Ok(u16::from_be_bytes([bytes[0], bytes[1]]))
}

fn be_u32(data: &[u8], offset: usize) -> AppResult<u32> {
    let bytes = data.get(offset..offset + 4).ok_or_else(corrupt)?;
    Ok(u32::from_be_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
}

fn skip_block(data: &[u8], offset: &mut usize) -> AppResult<()> {
    let length = be_u32(data, *offset)? as usize;
    *offset = offset.checked_add(4).ok_or_else(corrupt)?;
    *offset = offset.checked_add(length).ok_or_else(corrupt)?;
    if *offset > data.len() {
        return Err(corrupt());
    }
    Ok(())
}

/// Decodes the merged image of a PSD file. Returns `image_corrupt` for
/// malformed input and `unsupported_format` for color modes this reader does
/// not handle.
pub fn decode(data: &[u8]) -> AppResult<PsdImage> {
    if data.len() < 26 || &data[0..4] != b"8BPS" {
        return Err(corrupt());
    }
    let version = be_u16(data, 4)?;
    if version != 1 {
        return Err(AppError::new("unsupported_format"));
    }
    let channels = be_u16(data, 12)?;
    let height = be_u32(data, 14)?;
    let width = be_u32(data, 18)?;
    let depth = be_u16(data, 22)?;
    let color_mode = be_u16(data, 24)?;
    if width == 0 || height == 0 || channels == 0 || channels > 56 {
        return Err(corrupt());
    }
    let pixels = width as u64 * height as u64;
    if pixels > MAX_PIXELS || width > 65535 || height > 65535 {
        return Err(AppError::new("image_too_large"));
    }
    if !matches!(depth, 1 | 8 | 16 | 32) {
        return Err(corrupt());
    }
    if !matches!(color_mode, 1 | 2 | 3 | 4 | 8) {
        return Err(AppError::new("unsupported_psd_mode"));
    }

    let mut pos = 26usize;
    // Color mode data: palette for indexed images, otherwise skipped.
    let color_len = be_u32(data, pos)? as usize;
    let color_start = pos + 4;
    let color_end = color_start.checked_add(color_len).ok_or_else(corrupt)?;
    if color_end > data.len() {
        return Err(corrupt());
    }
    let palette = data.get(color_start..color_end).unwrap_or(&[]);
    pos = color_end;
    skip_block(data, &mut pos)?; // image resources
    skip_block(data, &mut pos)?; // layer and mask info

    let compression = be_u16(data, pos)?;
    pos += 2;
    let bytes_per_sample = match depth {
        1 => 1usize,
        8 => 1,
        16 => 2,
        _ => 4,
    };
    let plane_len = pixels as usize * bytes_per_sample;
    let raw_len = plane_len
        .checked_mul(channels as usize)
        .ok_or_else(corrupt)?;

    let planes: Vec<Vec<u8>> = match compression {
        0 => {
            let body = data.get(pos..pos + raw_len).ok_or_else(corrupt)?;
            (0..channels as usize)
                .map(|index| body[index * plane_len..(index + 1) * plane_len].to_vec())
                .collect()
        }
        1 => {
            let rows = height as usize;
            let table_bytes = channels as usize * rows * 2;
            let table = data.get(pos..pos + table_bytes).ok_or_else(corrupt)?;
            let mut cursor = pos + table_bytes;
            let mut out = Vec::with_capacity(channels as usize);
            for channel in 0..channels as usize {
                let mut plane = vec![0u8; plane_len];
                for row in 0..rows {
                    let entry = (channel * rows + row) * 2;
                    let packed_len = u16::from_be_bytes([table[entry], table[entry + 1]]) as usize;
                    let packed = data.get(cursor..cursor + packed_len).ok_or_else(corrupt)?;
                    cursor += packed_len;
                    let row_bytes = width as usize * bytes_per_sample;
                    let decoded = unpack_bits(packed, row_bytes)?;
                    let start = row * row_bytes;
                    plane[start..start + row_bytes].copy_from_slice(&decoded);
                }
                out.push(plane);
            }
            out
        }
        2 | 3 => {
            let body = data.get(pos..).ok_or_else(corrupt)?;
            let mut inflated = Vec::new();
            let mut decoder = flate2::read::ZlibDecoder::new(body);
            decoder.read_to_end(&mut inflated).map_err(|_| corrupt())?;
            if inflated.len() < raw_len {
                return Err(corrupt());
            }
            if compression == 3 {
                undo_prediction(
                    &mut inflated[..raw_len],
                    width as usize,
                    height as usize,
                    channels as usize,
                    depth,
                );
            }
            (0..channels as usize)
                .map(|index| inflated[index * plane_len..(index + 1) * plane_len].to_vec())
                .collect()
        }
        _ => return Err(AppError::new("unsupported_psd_compression")),
    };

    let rgba = compose_rgba(
        &planes,
        width as usize,
        height as usize,
        channels as usize,
        depth,
        color_mode,
        palette,
    )?;
    Ok(PsdImage {
        width,
        height,
        channels,
        depth,
        color_mode,
        rgba,
    })
}

/// PackBits RLE decoder for one row.
fn unpack_bits(packed: &[u8], expected: usize) -> AppResult<Vec<u8>> {
    let mut out = Vec::with_capacity(expected);
    let mut index = 0usize;
    while out.len() < expected {
        let control = *packed.get(index).ok_or_else(corrupt)? as i8;
        index += 1;
        if control >= 0 {
            let count = control as usize + 1;
            let slice = packed.get(index..index + count).ok_or_else(corrupt)?;
            out.extend_from_slice(slice);
            index += count;
        } else if control != -128 {
            let count = (1 - control as i32) as usize;
            let value = *packed.get(index).ok_or_else(corrupt)?;
            index += 1;
            out.extend(std::iter::repeat_n(value, count));
        }
    }
    out.truncate(expected);
    Ok(out)
}

fn undo_prediction(data: &mut [u8], width: usize, height: usize, channels: usize, depth: u16) {
    if depth == 8 && channels >= 1 {
        let row_len = width;
        for channel in 0..channels {
            let plane = &mut data[channel * row_len * height..(channel + 1) * row_len * height];
            for row in 0..height {
                let line = &mut plane[row * row_len..(row + 1) * row_len];
                for index in 1..line.len() {
                    line[index] = line[index].wrapping_add(line[index - 1]);
                }
            }
        }
    } else if depth == 16 {
        // Each row starts with a two byte predictor, then 16 bit deltas.
        let row_bytes = width * 2 + 2;
        let plane_bytes = row_bytes * height;
        for channel in 0..channels {
            let start = channel * plane_bytes;
            if start + plane_bytes > data.len() {
                break;
            }
            for row in 0..height {
                let base = start + row * row_bytes + 2;
                let mut previous = 0u16;
                for column in 0..width {
                    let at = base + column * 2;
                    let delta = u16::from_be_bytes([data[at], data[at + 1]]);
                    let value = previous.wrapping_add(delta);
                    data[at] = (value >> 8) as u8;
                    data[at + 1] = value as u8;
                    previous = value;
                }
            }
        }
    }
}

fn sample_u8(plane: &[u8], index: usize, depth: u16) -> AppResult<f32> {
    match depth {
        1 => {
            let byte = *plane.get(index / 8).ok_or_else(corrupt)?;
            Ok(if byte & (0x80 >> (index % 8)) != 0 {
                255.0
            } else {
                0.0
            })
        }
        8 => Ok(*plane.get(index).ok_or_else(corrupt)? as f32),
        16 => {
            let at = index * 2;
            let hi = *plane.get(at).ok_or_else(corrupt)?;
            let lo = *plane.get(at + 1).ok_or_else(corrupt)?;
            Ok(u16::from_be_bytes([hi, lo]) as f32 / 257.0)
        }
        32 => {
            let at = index * 4;
            let slice = plane.get(at..at + 4).ok_or_else(corrupt)?;
            let value = f32::from_be_bytes([slice[0], slice[1], slice[2], slice[3]]);
            Ok((value.clamp(0.0, 1.0)) * 255.0)
        }
        _ => Err(corrupt()),
    }
}

fn compose_rgba(
    planes: &[Vec<u8>],
    width: usize,
    height: usize,
    _channels: usize,
    depth: u16,
    color_mode: u16,
    palette: &[u8],
) -> AppResult<Vec<u8>> {
    let count = width * height;
    let mut out = vec![0u8; count * 4];
    let plane = |index: usize| -> Option<&[u8]> { planes.get(index).map(|p| p.as_slice()) };
    match color_mode {
        3 => {
            let (r, g, b) = (
                plane(0).ok_or_else(corrupt)?,
                plane(1).ok_or_else(corrupt)?,
                plane(2).ok_or_else(corrupt)?,
            );
            let a = plane(3);
            for index in 0..count {
                let out_at = index * 4;
                out[out_at] = sample_u8(r, index, depth)? as u8;
                out[out_at + 1] = sample_u8(g, index, depth)? as u8;
                out[out_at + 2] = sample_u8(b, index, depth)? as u8;
                out[out_at + 3] = match a {
                    Some(alpha) => sample_u8(alpha, index, depth)? as u8,
                    None => 255,
                };
            }
        }
        1 | 8 => {
            let gray = plane(0).ok_or_else(corrupt)?;
            let alpha = plane(1);
            for index in 0..count {
                let value = sample_u8(gray, index, depth)? as u8;
                let out_at = index * 4;
                out[out_at] = value;
                out[out_at + 1] = value;
                out[out_at + 2] = value;
                out[out_at + 3] = match alpha {
                    Some(a) => sample_u8(a, index, depth)? as u8,
                    None => 255,
                };
            }
        }
        2 => {
            let indices = plane(0).ok_or_else(corrupt)?;
            if palette.len() < 768 {
                return Err(corrupt());
            }
            for index in 0..count {
                let entry = sample_u8(indices, index, depth)? as usize;
                let at = entry * 3;
                let out_at = index * 4;
                out[out_at..out_at + 3].copy_from_slice(&palette[at..at + 3]);
                out[out_at + 3] = 255;
            }
        }
        4 => {
            let (c, m, y, k) = (
                plane(0).ok_or_else(corrupt)?,
                plane(1).ok_or_else(corrupt)?,
                plane(2).ok_or_else(corrupt)?,
                plane(3).ok_or_else(corrupt)?,
            );
            for index in 0..count {
                let cc = sample_u8(c, index, depth)?;
                let mm = sample_u8(m, index, depth)?;
                let yy = sample_u8(y, index, depth)?;
                let kk = sample_u8(k, index, depth)?;
                let out_at = index * 4;
                out[out_at] = (((255.0 - cc) * (255.0 - kk)) / 255.0) as u8;
                out[out_at + 1] = (((255.0 - mm) * (255.0 - kk)) / 255.0) as u8;
                out[out_at + 2] = (((255.0 - yy) * (255.0 - kk)) / 255.0) as u8;
                out[out_at + 3] = 255;
            }
        }
        _ => return Err(AppError::new("unsupported_psd_mode")),
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_garbage() {
        assert_eq!(decode(b"not a psd").unwrap_err().code, "image_corrupt");
    }

    #[test]
    fn unpack_bits_handles_runs_and_literals() {
        // Literal run of 2 bytes, then repeat byte 7 three times.
        let packed = [1u8, 0xAA, 0xBB, 0xFE, 0x07];
        let out = unpack_bits(&packed, 5).unwrap();
        assert_eq!(out, vec![0xAA, 0xBB, 0x07, 0x07, 0x07]);
    }
}
