use std::io::Write;

use flate2::{Compression, write::ZlibEncoder};
use vault_peek::model;

struct Writer {
    out: Vec<u8>,
}

impl Writer {
    fn new() -> Self {
        let mut out = b"Kaydara FBX Binary  \0\x1a\0".to_vec();
        out.extend(7400u32.to_le_bytes());
        Self { out }
    }

    fn node(&mut self, name: &str, props: &[Vec<u8>], children: impl FnOnce(&mut Self)) {
        let start = self.out.len();
        self.out.extend([0u8; 12]);
        self.out.push(name.len() as u8);
        self.out.extend(name.as_bytes());
        let list_start = self.out.len();
        for prop in props {
            self.out.extend(prop);
        }
        let list_len = (self.out.len() - list_start) as u32;
        let before = self.out.len();
        children(self);
        if self.out.len() > before {
            self.out.extend([0u8; 13]);
        }
        let end = self.out.len() as u32;
        self.out[start..start + 4].copy_from_slice(&end.to_le_bytes());
        self.out[start + 4..start + 8].copy_from_slice(&(props.len() as u32).to_le_bytes());
        self.out[start + 8..start + 12].copy_from_slice(&list_len.to_le_bytes());
    }
}

fn long(value: i64) -> Vec<u8> {
    let mut bytes = vec![b'L'];
    bytes.extend(value.to_le_bytes());
    bytes
}

fn text(value: &str) -> Vec<u8> {
    let mut bytes = vec![b'S'];
    bytes.extend((value.len() as u32).to_le_bytes());
    bytes.extend(value.as_bytes());
    bytes
}

fn double(value: f64) -> Vec<u8> {
    let mut bytes = vec![b'D'];
    bytes.extend(value.to_le_bytes());
    bytes
}

fn doubles(values: &[f64], compress: bool) -> Vec<u8> {
    let raw: Vec<u8> = values.iter().flat_map(|v| v.to_le_bytes()).collect();
    array(b'd', values.len(), raw, compress)
}

fn ints(values: &[i32]) -> Vec<u8> {
    let raw: Vec<u8> = values.iter().flat_map(|v| v.to_le_bytes()).collect();
    array(b'i', values.len(), raw, false)
}

fn array(code: u8, count: usize, raw: Vec<u8>, compress: bool) -> Vec<u8> {
    let (encoding, stored) = if compress {
        let mut encoder = ZlibEncoder::new(Vec::new(), Compression::default());
        encoder.write_all(&raw).unwrap();
        (1u32, encoder.finish().unwrap())
    } else {
        (0u32, raw)
    };
    let mut bytes = vec![code];
    bytes.extend((count as u32).to_le_bytes());
    bytes.extend(encoding.to_le_bytes());
    bytes.extend((stored.len() as u32).to_le_bytes());
    bytes.extend(stored);
    bytes
}

fn triangle_file() -> Vec<u8> {
    let mut file = Writer::new();
    file.node("Objects", &[], |w| {
        w.node(
            "Geometry",
            &[long(1), text("Geometry::tri"), text("Mesh")],
            |w| {
                w.node(
                    "Vertices",
                    &[doubles(&[0., 0., 0., 1., 0., 0., 0., 1., 0.], true)],
                    |_| {},
                );
                w.node("PolygonVertexIndex", &[ints(&[0, 1, -3])], |_| {});
            },
        );
        w.node("Model", &[long(2), text("Model::tri"), text("Mesh")], |w| {
            w.node("Properties70", &[], |w| {
                w.node(
                    "P",
                    &[
                        text("Lcl Translation"),
                        text("Lcl Translation"),
                        text(""),
                        text("A"),
                        double(10.0),
                        double(0.0),
                        double(0.0),
                    ],
                    |_| {},
                );
            });
        });
    });
    file.node("Connections", &[], |w| {
        w.node("C", &[text("OO"), long(1), long(2)], |_| {});
        w.node("C", &[text("OO"), long(2), long(0)], |_| {});
    });
    file.out
}

#[test]
fn fbx_geometry_and_model_transform_are_read() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("triangle.fbx");
    std::fs::write(&path, triangle_file()).unwrap();
    let mesh = model::inspect(&path).unwrap();
    assert_eq!(mesh.indices.len(), 3);
    assert_eq!(mesh.positions.len(), 3);
    let x: Vec<f32> = mesh.positions.iter().map(|p| p[0]).collect();
    assert!(x.contains(&10.0) && x.contains(&11.0));
}

#[test]
fn damaged_fbx_never_panics() {
    let folder = tempfile::tempdir().unwrap();
    let original = triangle_file();
    for cut in 0..original.len() {
        let path = folder.path().join("cut.fbx");
        std::fs::write(&path, &original[..cut]).unwrap();
        let _ = model::inspect(&path);
    }
    for index in 27..original.len() {
        let mut bytes = original.clone();
        bytes[index] ^= 0xff;
        let path = folder.path().join("flip.fbx");
        std::fs::write(&path, bytes).unwrap();
        let _ = model::inspect(&path);
    }
}
