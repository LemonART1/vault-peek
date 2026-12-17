use std::{
    fs::File,
    io::{BufReader, Read, Seek, SeekFrom},
    path::Path,
};

use serde::Serialize;

use crate::error::{AppError, AppResult, guard, io_error};

#[derive(Debug, Serialize)]
pub struct AudioPreview {
    pub duration: f64,
    pub rate: u32,
    pub channels: u16,
    pub bits: u16,
    pub codec: &'static str,
    pub peak: f32,
    pub peaks: Vec<f32>,
}

pub fn inspect(path: &Path) -> AppResult<AudioPreview> {
    guard("audio_corrupt", || decode_wave(path))
}

fn corrupt() -> AppError {
    AppError::new("audio_corrupt")
}

fn read_exact<const N: usize>(input: &mut impl Read) -> AppResult<[u8; N]> {
    let mut bytes = [0; N];
    input.read_exact(&mut bytes).map_err(|_| corrupt())?;
    Ok(bytes)
}

fn decode_wave(path: &Path) -> AppResult<AudioPreview> {
    let file = File::open(path).map_err(|error| io_error("file_not_found", error))?;
    let size = file.metadata().map_err(|_| corrupt())?.len();
    let mut input = BufReader::new(file);
    if &read_exact::<4>(&mut input)? != b"RIFF" {
        return Err(corrupt());
    }
    let end = u64::from(u32::from_le_bytes(read_exact(&mut input)?)) + 8;
    if end > size || &read_exact::<4>(&mut input)? != b"WAVE" {
        return Err(corrupt());
    }
    let mut position = 12;
    let mut format = None;
    for _ in 0..4096 {
        if position + 8 > end {
            break;
        }
        let tag = read_exact::<4>(&mut input)?;
        let length = u64::from(u32::from_le_bytes(read_exact(&mut input)?));
        position += 8;
        if length > end - position {
            return Err(corrupt());
        }
        match &tag {
            b"fmt " if length >= 16 => format = Some(read_exact::<16>(&mut input)?),
            b"data" => return waveform(&mut input, format.ok_or_else(corrupt)?, length),
            _ => {}
        }
        position += length + length % 2;
        input
            .seek(SeekFrom::Start(position))
            .map_err(|_| corrupt())?;
    }
    Err(corrupt())
}

fn waveform(input: &mut impl Read, fmt: [u8; 16], length: u64) -> AppResult<AudioPreview> {
    let word = |index| u16::from_le_bytes([fmt[index], fmt[index + 1]]);
    let (code, channels, bits) = (word(0), word(2), word(14));
    let rate = u32::from_le_bytes(fmt[4..8].try_into().map_err(|_| corrupt())?);
    let width = usize::from(bits / 8);
    let frame_bytes = width * usize::from(channels);
    if !matches!((code, bits), (1, 8 | 16 | 24 | 32) | (3, 32)) {
        return Err(AppError::new("unsupported_format"));
    }
    if !(1..=32).contains(&channels)
        || rate == 0
        || word(12) as usize != frame_bytes
        || !length.is_multiple_of(frame_bytes as u64)
        || length == 0
    {
        return Err(corrupt());
    }
    if length > 256 * 1024 * 1024 {
        return Err(AppError::new("file_too_large"));
    }
    let frames = length / frame_bytes as u64;
    let buckets = frames.min(1024);
    let mut peaks = vec![0.0f32; buckets as usize];
    let mut block = vec![0; frame_bytes * 1024];
    let mut offset = 0;
    while offset < frames {
        let count = (frames - offset).min(1024) as usize;
        let data = &mut block[..count * frame_bytes];
        input.read_exact(data).map_err(|_| corrupt())?;
        for (index, frame) in data.chunks_exact(frame_bytes).enumerate() {
            let slot = ((offset + index as u64) * buckets / frames) as usize;
            for sample in frame.chunks_exact(width) {
                let amplitude = match (code, sample) {
                    (3, &[a, b, c, d]) => f32::from_le_bytes([a, b, c, d]),
                    (_, &[a]) => (f32::from(a) - 128.0) / 128.0,
                    (_, &[a, b]) => f32::from(i16::from_le_bytes([a, b])) / 32768.0,
                    (_, &[a, b, c]) => i32::from_le_bytes([0, a, b, c]) as f32 / 2147483648.0,
                    (_, &[a, b, c, d]) => i32::from_le_bytes([a, b, c, d]) as f32 / 2147483648.0,
                    _ => return Err(corrupt()),
                };
                if !amplitude.is_finite() {
                    return Err(corrupt());
                }
                peaks[slot] = peaks[slot].max(amplitude.abs());
            }
        }
        offset += count as u64;
    }
    let peak = peaks.iter().copied().fold(0.0, f32::max);
    Ok(AudioPreview {
        duration: frames as f64 / f64::from(rate),
        rate,
        channels,
        bits,
        codec: if code == 1 { "PCM" } else { "IEEE Float" },
        peak,
        peaks,
    })
}
