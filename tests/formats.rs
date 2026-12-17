use std::{fs, path::Path};
use vault_peek::{audio, cache, files, image_view, model, text};

mod fixtures;

fn folder() -> tempfile::TempDir {
    tempfile::tempdir_in(env!("CARGO_MANIFEST_DIR")).unwrap()
}

#[test]
fn image_pixels_and_channels() {
    let dir = folder();
    let samples = [255, 14, 40, 128, 48, 96, 64, 255];
    for ext in ["png", "tga", "bmp"] {
        let path = dir.path().join(format!("test.{ext}"));
        image::save_buffer(&path, &samples, 2, 1, image::ColorType::Rgba8).unwrap();
        let decoded = image_view::decode_image(&path, 0, 0).unwrap();
        let image_view::Pixels::Rgba8(data) = decoded.pixels else {
            panic!("expected RGBA")
        };
        assert_eq!((decoded.width, decoded.height), (2, 1));
        assert_eq!(data, samples);
        malformed(&path, |path| image_view::decode_image(path, 0, 0).is_err());
    }
    use image_view::Channel::*;
    for (channel, value) in [(R, 255), (G, 14), (B, 40), (A, 128)] {
        assert_eq!(
            image_view::extract_channel(&samples, channel)[..4],
            [value, value, value, 255]
        );
    }
    for compression in [b"RAW ", b"DXT1", b"DXT5"] {
        let path = dir.path().join("test.dds");
        fs::write(&path, fixtures::dds(compression)).unwrap();
        let decoded = image_view::decode_image(&path, 0, 0).unwrap();
        let image_view::Pixels::Rgba8(data) = decoded.pixels else {
            panic!("expected RGBA")
        };
        assert_eq!((decoded.width, decoded.height), (4, 4));
        assert_eq!(data, [255, 0, 0, 255].repeat(16));
        malformed(&path, |path| image_view::decode_image(path, 0, 0).is_err());
    }
}

fn malformed(path: &Path, rejects: impl Fn(&Path) -> bool) {
    let bytes = fs::read(path).unwrap();
    for count in [0, bytes.len() / 4, bytes.len() / 2] {
        fs::write(path, &bytes[..count]).unwrap();
        assert!(rejects(path), "{path:?} at length {count}");
    }
    let mut garbage = bytes;
    garbage[..4].fill(0xff);
    fs::write(path, garbage).unwrap();
    assert!(rejects(path), "{path:?} with a corrupt header");
}

#[test]
fn dds_dimension_bomb() {
    let dir = folder();
    let path = dir.path().join("bomb.dds");
    let mut bytes = fixtures::dds(b"DXT1");
    bytes[12..16].copy_from_slice(&65000u32.to_le_bytes());
    bytes[16..20].copy_from_slice(&65000u32.to_le_bytes());
    fs::write(&path, bytes).unwrap();
    assert!(image_view::decode_image(&path, 0, 0).is_err());
}

#[test]
fn models_and_waveform_are_read_only() {
    let dir = folder();
    let dir = dir.path();
    let paths = [
        ("triangle.glb", fixtures::glb(1)),
        ("triangle.obj", b"mtllib paint.mtl\nv 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\n".to_vec()),
        ("triangle.stl", fixtures::stl()),
        ("ascii.stl", b"solid a\nfacet normal 0 0 1\nouter loop\nvertex 0 0 0\nvertex 1 0 0\nvertex 0 1 0\nendloop\nendfacet\nendsolid a\n".to_vec()),
        ("triangle.ply", b"ply\nformat ascii 1.0\nelement vertex 3\nproperty float x\nproperty float y\nproperty float z\nelement face 1\nproperty list uchar int vertex_indices\nend_header\n0 0 0\n1 0 0\n0 1 0\n3 0 1 2\n".to_vec()),
        ("paint.mtl", b"newmtl red\nKd 1 0 0\n".to_vec()),
        ("tone.wav", fixtures::wave()),
        ("notes.json", b"{\"asset\": 42}\n".to_vec()),
    ];
    for (name, data) in &paths {
        fs::write(dir.join(name), data).unwrap();
    }
    for (name, _) in &paths[..5] {
        let mesh = model::inspect(&dir.join(name)).unwrap();
        assert_eq!((mesh.info().triangles, mesh.info().vertices), (1, 3));
    }
    let wave = audio::inspect(&dir.join("tone.wav")).unwrap();
    assert_eq!((wave.rate, wave.channels, wave.duration), (8000, 1, 1.0));
    assert!((wave.peak - 0.5).abs() < 0.001);
    assert!(wave.peaks.iter().all(|&p| (p - 0.5).abs() < 0.001));
    assert_eq!(
        text::read_text_preview(&dir.join("notes.json"))
            .unwrap()
            .lines,
        1
    );
    assert_eq!(fs::read_dir(dir).unwrap().count(), paths.len());
    for (name, data) in paths {
        assert_eq!(fs::read(dir.join(name)).unwrap(), data);
    }
    for name in ["triangle.glb", "triangle.obj", "ascii.stl", "triangle.ply"] {
        malformed(&dir.join(name), |path| model::inspect(path).is_err());
    }
    malformed(&dir.join("tone.wav"), |path| audio::inspect(path).is_err());
    fs::write(dir.join("paint.mtl"), "map_Kd ../outside.png").unwrap();
    fs::write(
        dir.join("triangle.obj"),
        "mtllib paint.mtl\nv 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3",
    )
    .unwrap();
    assert_eq!(
        model::inspect(&dir.join("triangle.obj"))
            .err()
            .unwrap()
            .code,
        "resource_forbidden"
    );
}

#[test]
fn scan_limit_filter_and_thumbnail_eviction() {
    let dir = folder();
    let root = dir.path();
    let a = root.join("a2.png");
    let b = root.join("a10.png");
    for path in [&a, &b] {
        image::save_buffer(path, &[20; 16], 2, 2, image::ColorType::Rgba8).unwrap();
    }
    let lookup = cache::key(&a).unwrap();
    fs::write(root.join("readme.txt"), "hello").unwrap();
    let list = files::scan_folder(root, 2).unwrap();
    assert!(list.truncated);
    assert_eq!(list.total_known, 3);
    let images = files::filter_entries(&list.entries, Some(files::FileKind::Image));
    assert_eq!(
        images
            .iter()
            .map(|entry| entry.name.as_str())
            .collect::<Vec<_>>(),
        ["a2.png", "a10.png"]
    );
    let bytes = image_view::thumbnail_png(&a, 112).unwrap().len() as u64;
    let thumb = cache::ThumbnailCache::new(root.join("cache"), bytes);
    thumb.get(&a).unwrap();
    thumb.get(&b).unwrap();
    assert_eq!(fs::read_dir(root.join("cache")).unwrap().count(), 1);
    thumb.clear().unwrap();
    assert_eq!(fs::read_dir(root.join("cache")).unwrap().count(), 0);
    image::save_buffer(&a, &[30; 36], 3, 3, image::ColorType::Rgba8).unwrap();
    assert_ne!(lookup, cache::key(&a).unwrap());
}
#[test]
fn mp3_silence_and_invalid_mp3() {
    let directory = folder();
    let path = directory.path().join("silence.mp3");
    let mut frame = [0; 417];
    frame[..4].copy_from_slice(&[0xff, 0xfb, 0x90, 0xc0]);
    fs::write(&path, frame.repeat(4)).unwrap();
    let wave = audio::inspect(&path).unwrap();
    assert_eq!((wave.rate, wave.channels, wave.peak), (44100, 1, 0.0));
    fs::write(&path, b"invalid MP3").unwrap();
    assert_eq!(audio::inspect(&path).unwrap_err().code, "audio_corrupt");
}
#[test]
fn gltf_textures_are_loaded_and_contained() {
    use base64::{Engine, engine::general_purpose::STANDARD};
    use serde_json::json;
    let dir = folder();
    let path = dir.path().join("material.gltf");
    let positions: Vec<_> = [0.0f32, 0., 0., 1., 0., 0., 0., 1., 0.]
        .into_iter()
        .flat_map(f32::to_le_bytes)
        .collect();
    let rgba = [120, 24, 40, 255];
    let image = image_view::encode_png(1, 1, &rgba).unwrap();
    fs::write(dir.path().join("color.png"), &image).unwrap();
    let mut scene = json!({
        "asset":{"version":"2.0"},
        "buffers":[{"byteLength":36,"uri":format!("data:application/octet-stream;base64,{}", STANDARD.encode(positions))}],
        "bufferViews":[{"buffer":0,"byteLength":36}],
        "accessors":[{"bufferView":0,"componentType":5126,"count":3,"type":"VEC3","min":[0,0,0],"max":[1,1,0]}],
        "materials":[{"pbrMetallicRoughness":{"baseColorTexture":{"index":0}}}],
        "textures":[{"source":0}], "images":[{"uri":"color.png"}],
        "meshes":[{"primitives":[{"attributes":{"POSITION":0},"material":0}]}],
        "nodes":[{"mesh":0,"translation":[3,4,5]}], "scenes":[{"nodes":[0]}], "scene":0
    });
    fs::write(&path, scene.to_string()).unwrap();
    let mesh = model::inspect(&path).unwrap();
    assert_eq!(mesh.info().bounds, [[3., 4., 5.], [4., 5., 5.]]);
    assert_eq!((mesh.info().materials, mesh.info().textures), (1, 1));
    assert!(mesh.to_bytes().ends_with(&image));
    scene["images"][0]["uri"] = json!("../outside.png");
    fs::write(&path, scene.to_string()).unwrap();
    assert_eq!(
        model::inspect(&path).err().unwrap().code,
        "resource_forbidden"
    );
}
