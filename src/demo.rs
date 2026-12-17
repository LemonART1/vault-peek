use std::{fs, path::Path};

use image::{Rgba, RgbaImage};

pub fn generate(folder: &Path) -> std::io::Result<()> {
    fs::create_dir(folder)?;
    let textures = [
        ("01 Copper tiles.png", 0),
        ("02 Slate relief.png", 1),
        ("03 Normal field.png", 2),
        ("04 Dither.png", 3),
    ];
    for (name, style) in textures {
        let texture = RgbaImage::from_fn(640, 512, |x, y| {
            let (u, v) = ((x + (y / 128 % 2) * 64) % 128, y % 128);
            let grain = ((x.wrapping_mul(2531011) ^ y.wrapping_mul(69069)) >> 10) as u8 & 15;
            let shadow = ((u.min(127 - u).min(v.min(127 - v)).min(10)) * 5) as u8;
            let pattern = ((x / 128 + y / 128) % 3) as u8 * 9;
            match style {
                0 => Rgba([
                    54 + shadow + grain + pattern,
                    29 + shadow / 2 + grain,
                    17 + shadow / 3,
                    255,
                ]),
                1 => Rgba([
                    20 + shadow / 2,
                    30 + shadow + grain,
                    44 + shadow + pattern,
                    255,
                ]),
                2 => Rgba([64 + u as u8, 64 + v as u8, 226 + grain, 255]),
                _ => Rgba([grain * 12, grain * 12, grain * 12, 255]),
            }
        });
        texture
            .save(folder.join(name))
            .map_err(std::io::Error::other)?;
    }
    fs::write(
        folder.join("05 Bevel.obj"),
        concat!(
            "v 0 1 0\nv -1 0 -1\nv 1 0 -1\nv 1 0 1\nv -1 0 1\nv 0 -1 0\n",
            "f 1 3 2\nf 1 4 3\nf 1 5 4\nf 1 2 5\nf 6 2 3\nf 6 3 4\nf 6 4 5\nf 6 5 2\n"
        ),
    )?;
    fs::write(
        folder.join("06 Import settings.json"),
        "{\n  \"asset\": \"Copper tiles\",\n  \"repeat\": true,\n  \"scale\": 1.0\n}\n",
    )?;
    fs::write(folder.join("07 Test tone.wav"), wave())?;
    Ok(())
}

fn wave() -> Vec<u8> {
    let frames = 48000u32;
    let mut data = b"RIFF".to_vec();
    data.extend((36 + frames * 2).to_le_bytes());
    data.extend(b"WAVEfmt ");
    data.extend(16u32.to_le_bytes());
    data.extend([1, 0, 1, 0]);
    data.extend(24000u32.to_le_bytes());
    data.extend(48000u32.to_le_bytes());
    data.extend([2, 0, 16, 0]);
    data.extend(b"data");
    data.extend((frames * 2).to_le_bytes());
    for i in 0..frames {
        let time = i as f32 / 24000.0;
        let tone = (time * 440.0 * std::f32::consts::TAU).sin() * (1.0 - time / 2.0);
        data.extend(((tone * 14000.0) as i16).to_le_bytes());
    }
    data
}
