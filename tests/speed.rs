use std::{fs, time::Instant};
use vault_peek::{files, image_view, model};

mod fixtures;

#[test]
#[ignore = "Synthetic release benchmark"]
fn synthetic_preview_timings() {
    let project = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let directory = tempfile::tempdir_in(project).unwrap();
    let kept = project.join("build/speed-fixtures");
    let root = if std::env::var_os("VAULT_PEEK_SAVE_BENCH_FIXTURES").is_some() {
        fs::create_dir_all(&kept).unwrap();
        &kept
    } else {
        directory.path()
    };
    let png = root.join("large.png");
    let rgba = image::RgbaImage::from_fn(4096, 4096, |x, y| {
        image::Rgba([(x / 16) as u8, (y / 16) as u8, ((x ^ y) / 16) as u8, 255])
    });
    image_view::encode_png_rgba(&png, 4096, 4096, rgba.as_raw()).unwrap();
    let glb = root.join("million.glb");
    fs::write(&glb, fixtures::glb(1_000_000)).unwrap();
    let thumbs = root.join("strip");
    fs::create_dir_all(&thumbs).unwrap();
    let pattern = image_view::encode_png(64, 64, &[200; 64 * 64 * 4]).unwrap();
    for index in 0..2000 {
        fs::write(thumbs.join(format!("tile{index}.png")), &pattern).unwrap();
    }

    let start = Instant::now();
    let image = image_view::decode_image(&png, 0, 0).unwrap();
    println!(
        "PNG 4096 decode: {:.2} ms",
        start.elapsed().as_secs_f64() * 1000.0
    );
    assert_eq!((image.width, image.height), (4096, 4096));

    let start = Instant::now();
    let mesh = model::inspect(&glb).unwrap();
    println!(
        "GLB 1M triangles parse: {:.2} ms",
        start.elapsed().as_secs_f64() * 1000.0
    );
    assert_eq!(mesh.indices.len() / 3, 1_000_000);
    let start = Instant::now();
    let binary = mesh.to_bytes();
    println!(
        "GLB binary serialization: {:.2} ms ({} bytes)",
        start.elapsed().as_secs_f64() * 1000.0,
        binary.len()
    );

    let start = Instant::now();
    let list = files::scan_folder(&thumbs, files::MAX_FILES).unwrap();
    println!(
        "Folder 2,000 files scan: {:.2} ms",
        start.elapsed().as_secs_f64() * 1000.0
    );
    assert_eq!(list.entries.len(), 2000);
    for entry in list.entries.iter().take(8) {
        image_view::thumbnail_png(&entry.path_buf(), 112).unwrap();
    }
    println!(
        "Folder scan plus first 8 thumbnails: {:.2} ms",
        start.elapsed().as_secs_f64() * 1000.0
    );
}
