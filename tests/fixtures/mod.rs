#![allow(dead_code)]

pub fn wave() -> Vec<u8> {
    let mut wave = b"RIFF".to_vec();
    wave.extend(16036u32.to_le_bytes());
    wave.extend(b"WAVEfmt ");
    wave.extend(16u32.to_le_bytes());
    wave.extend([1u16, 1].into_iter().flat_map(u16::to_le_bytes));
    wave.extend([8000u32, 16000].into_iter().flat_map(u32::to_le_bytes));
    wave.extend([2u16, 16].into_iter().flat_map(u16::to_le_bytes));
    wave.extend(b"data");
    wave.extend(16000u32.to_le_bytes());
    for i in 0..8000 {
        let sample = ([0, 16384i16, 0, -16384])[i % 4];
        wave.extend(sample.to_le_bytes());
    }
    wave
}

pub fn glb(triangles: usize) -> Vec<u8> {
    let count = triangles * 3;
    let json = format!(
        r#"{{"asset":{{"version":"2.0"}},"buffers":[{{"byteLength":{}}}],"bufferViews":[{{"buffer":0,"byteLength":{}}}],"accessors":[{{"bufferView":0,"componentType":5126,"count":{},"type":"VEC3","min":[0,0,0],"max":[1,1,0]}}],"meshes":[{{"primitives":[{{"attributes":{{"POSITION":0}}}}]}}]}}"#,
        count * 12,
        count * 12,
        count
    );
    let padded = json.len().next_multiple_of(4);
    let mut bytes = Vec::with_capacity(28 + padded + count * 12);
    bytes.extend(b"glTF");
    bytes.extend(
        [2, (28 + padded + count * 12) as u32, padded as u32]
            .into_iter()
            .flat_map(u32::to_le_bytes),
    );
    bytes.extend(b"JSON");
    bytes.extend(json.as_bytes());
    bytes.resize(20 + padded, b' ');
    bytes.extend(((count * 12) as u32).to_le_bytes());
    bytes.extend(b"BIN\0");
    let columns = triangles.isqrt().max(1);
    let rows = triangles.div_ceil(columns).max(1);
    let dx = 1.0 / columns as f32;
    let dy = 1.0 / rows as f32;
    for i in 0..triangles {
        let x = (i % columns) as f32 * dx;
        let y = (i / columns) as f32 * dy;
        bytes.extend(
            [x, y, 0., x + dx, y, 0., x, y + dy, 0.]
                .into_iter()
                .flat_map(f32::to_le_bytes),
        );
    }
    bytes
}

pub fn stl() -> Vec<u8> {
    let mut bytes = vec![0; 80];
    bytes.extend(1u32.to_le_bytes());
    bytes.extend(
        [0.0f32, 0., 1., 0., 0., 0., 1., 0., 0., 0., 1., 0.]
            .into_iter()
            .flat_map(f32::to_le_bytes),
    );
    bytes.extend([0; 2]);
    bytes
}

pub fn dds(kind: &[u8; 4]) -> Vec<u8> {
    let mut bytes = vec![0u8; 128];
    bytes[..4].copy_from_slice(b"DDS ");
    fn field(bytes: &mut [u8], offset: usize, value: u32) {
        bytes[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
    }
    for (offset, value) in [
        (4, 124),
        (8, 0x1007),
        (12, 4),
        (16, 4),
        (76, 32),
        (108, 0x1000),
    ] {
        field(&mut bytes, offset, value);
    }
    if kind == b"RAW " {
        for (offset, value) in [
            (80, 0x41),
            (88, 32),
            (92, 0xff),
            (96, 0xff00),
            (100, 0xff0000),
            (104, 0xff000000),
        ] {
            field(&mut bytes, offset, value);
        }
        bytes.extend([255, 0, 0, 255].repeat(16));
    } else {
        field(&mut bytes, 80, 4);
        bytes[84..88].copy_from_slice(kind);
        if kind == b"DXT5" {
            bytes.extend([255, 0, 0, 0, 0, 0, 0, 0]);
        }
        bytes.extend([0, 248, 0, 0, 0, 0, 0, 0]);
    }
    bytes
}
