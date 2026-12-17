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
    pub bits: Option<u16>,
    pub codec: &'static str,
    pub peak: f32,
    pub peaks: Vec<f32>,
}

pub fn inspect(path: &Path) -> AppResult<AudioPreview> {
    guard("audio_corrupt", || {
        match crate::files::extension_of(path).as_str() {
            "wav" => decode_wave(path),
            "flac" => decode_flac(path),
            "ogg" => decode_vorbis(path),
            "mp3" => decode_mp3(path),
            _ => Err(AppError::new("unsupported_format")),
        }
    })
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
        bits: Some(bits),
        codec: if code == 1 { "PCM" } else { "IEEE Float" },
        peak,
        peaks,
    })
}

struct Peaks {
    rate: u32,
    channels: u16,
    bits: Option<u16>,
    codec: &'static str,
    samples: u64,
    blocks: Vec<f32>,
    start: std::time::Instant,
}

impl Peaks {
    fn new(rate: u32, channels: u16, bits: Option<u16>, codec: &'static str) -> AppResult<Self> {
        if !(100..=384000).contains(&rate) || !(1..=32).contains(&channels) {
            return Err(corrupt());
        }
        Ok(Self {
            rate,
            channels,
            bits,
            codec,
            samples: 0,
            blocks: Vec::new(),
            start: std::time::Instant::now(),
        })
    }

    fn sample(&mut self, amplitude: f32) -> AppResult<()> {
        let size = u64::from(self.rate / 100) * u64::from(self.channels);
        let index = (self.samples / size) as usize;
        if index >= 360000 {
            return Err(AppError::new("preview_limit"));
        }
        if index == self.blocks.len() {
            if self.start.elapsed().as_secs() >= 20 {
                return Err(AppError::new("preview_limit"));
            }
            self.blocks.push(0.0);
        }
        self.blocks[index] = self.blocks[index].max(amplitude.abs());
        self.samples += 1;
        Ok(())
    }

    fn finish(self) -> AppResult<AudioPreview> {
        if self.samples == 0 {
            return Err(corrupt());
        }
        let peak = self.blocks.iter().copied().fold(0.0, f32::max);
        let peaks = self
            .blocks
            .chunks(self.blocks.len().div_ceil(1024))
            .map(|block| block.iter().copied().fold(0.0, f32::max))
            .collect();
        Ok(AudioPreview {
            duration: self.samples as f64 / f64::from(self.channels) / f64::from(self.rate),
            rate: self.rate,
            channels: self.channels,
            bits: self.bits,
            codec: self.codec,
            peak,
            peaks,
        })
    }
}

fn open(path: &Path) -> AppResult<File> {
    let file = File::open(path).map_err(|error| io_error("file_not_found", error))?;
    if file.metadata().map_err(|_| corrupt())?.len() > 256 * 1024 * 1024 {
        return Err(AppError::new("file_too_large"));
    }
    Ok(file)
}

fn decode_flac(path: &Path) -> AppResult<AudioPreview> {
    let mut reader = claxon::FlacReader::new(open(path)?).map_err(|_| corrupt())?;
    let info = reader.streaminfo();
    let mut peaks = Peaks::new(
        info.sample_rate,
        info.channels as u16,
        Some(info.bits_per_sample as u16),
        "FLAC",
    )?;
    if !(1..=32).contains(&info.bits_per_sample) {
        return Err(corrupt());
    }
    let scale = (1u32 << (info.bits_per_sample - 1)) as f32;
    for sample in reader.samples() {
        peaks.sample(sample.map_err(|_| corrupt())? as f32 / scale)?;
    }
    if info
        .samples
        .is_some_and(|frames| frames != peaks.samples / u64::from(peaks.channels))
    {
        return Err(corrupt());
    }
    peaks.finish()
}

fn decode_vorbis(path: &Path) -> AppResult<AudioPreview> {
    let mut reader = lewton::inside_ogg::OggStreamReader::new(BufReader::new(open(path)?))
        .map_err(|_| corrupt())?;
    let mut peaks = Peaks::new(
        reader.ident_hdr.audio_sample_rate,
        u16::from(reader.ident_hdr.audio_channels),
        None,
        "Vorbis",
    )?;
    while let Some(packet) = reader.read_dec_packet_itl().map_err(|_| corrupt())? {
        if reader.ident_hdr.audio_sample_rate != peaks.rate
            || u16::from(reader.ident_hdr.audio_channels) != peaks.channels
        {
            return Err(AppError::new("unsupported_format"));
        }
        for sample in packet {
            peaks.sample(f32::from(sample) / 32768.0)?;
        }
    }
    peaks.finish()
}

fn decode_mp3(path: &Path) -> AppResult<AudioPreview> {
    let mut decoder = puremp3::Mp3Decoder::new(BufReader::new(open(path)?));
    let mut frame = decoder.next_frame().map_err(|_| corrupt())?;
    let channels = |header: &puremp3::FrameHeader| {
        if matches!(header.channels, puremp3::Channels::Mono) {
            1
        } else {
            2
        }
    };
    let mut peaks = Peaks::new(
        frame.header.sample_rate.hz(),
        channels(&frame.header),
        None,
        "MP3",
    )?;
    loop {
        if frame.header.sample_rate.hz() != peaks.rate || channels(&frame.header) != peaks.channels
        {
            return Err(AppError::new("unsupported_format"));
        }
        for (&left, &right) in frame.samples[0]
            .iter()
            .zip(&frame.samples[1])
            .take(frame.num_samples)
        {
            peaks.sample(left)?;
            if peaks.channels == 2 {
                peaks.sample(right)?;
            }
        }
        frame = match decoder.next_frame() {
            Ok(frame) => frame,
            Err(puremp3::Error::IoError(error))
                if error.kind() == std::io::ErrorKind::UnexpectedEof =>
            {
                break;
            }
            Err(_) => return Err(corrupt()),
        };
    }
    peaks.finish()
}
