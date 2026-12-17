use std::{
    fs::File,
    io::Read,
    path::{Component, Path},
};

use base64::{Engine, engine::general_purpose::STANDARD};
use glam::{Mat4, Vec3};
use serde::Serialize;

mod fbx;

use crate::{
    error::{AppError, AppResult, guard},
    files::{extension_of, is_reparse_point},
};

const MAX_BYTES: u64 = 192 * 1024 * 1024;
const MAX_VERTICES: usize = 4_000_000;
const MAX_INDICES: usize = 12_000_000;

#[derive(Default)]
pub struct Mesh {
    pub positions: Vec<[f32; 3]>,
    pub normals: Vec<[f32; 3]>,
    pub uv: Vec<[f32; 2]>,
    pub indices: Vec<u32>,
    groups: Vec<DrawGroup>,
    materials: Vec<Material>,
    textures: Vec<Vec<u8>>,
}

#[derive(Serialize)]
pub struct ModelInfo {
    pub vertices: usize,
    pub triangles: usize,
    pub normals: bool,
    pub uv: bool,
    pub materials: usize,
    pub textures: usize,
    pub bounds: [[f32; 3]; 2],
}

#[derive(Serialize)]
struct Material {
    rgba: [f32; 4],
    texture: Option<usize>,
    metallic: f32,
    roughness: f32,
}

#[derive(Serialize)]
struct DrawGroup {
    offset: usize,
    count: usize,
    material: usize,
}
fn corrupt() -> AppError {
    AppError::new("model_corrupt")
}

impl Mesh {
    pub fn info(&self) -> ModelInfo {
        let mut min = [f32::INFINITY; 3];
        let mut max = [f32::NEG_INFINITY; 3];
        for point in &self.positions {
            for axis in 0..3 {
                min[axis] = min[axis].min(point[axis]);
                max[axis] = max[axis].max(point[axis]);
            }
        }
        ModelInfo {
            vertices: self.positions.len(),
            triangles: self.indices.len() / 3,
            normals: !self.normals.is_empty(),
            uv: !self.uv.is_empty(),
            materials: self.materials.len(),
            textures: self.textures.len(),
            bounds: [min, max],
        }
    }

    pub fn to_bytes(&self) -> Vec<u8> {
        let mut bytes = Vec::new();
        for count in [
            self.positions.len(),
            self.normals.len(),
            self.uv.len(),
            self.indices.len(),
        ] {
            bytes.extend_from_slice(&(count as u32).to_le_bytes());
        }
        for point in self.positions.iter().chain(&self.normals).flatten() {
            bytes.extend_from_slice(&point.to_le_bytes());
        }
        for value in self.uv.iter().flatten() {
            bytes.extend_from_slice(&value.to_le_bytes());
        }
        for value in &self.indices {
            bytes.extend_from_slice(&value.to_le_bytes());
        }
        let metadata = serde_json::json!({
            "groups": self.groups,
            "materials": self.materials,
            "textures": self.textures.iter().map(Vec::len).collect::<Vec<_>>(),
        })
        .to_string();
        bytes.extend_from_slice(&(metadata.len() as u32).to_le_bytes());
        bytes.extend_from_slice(metadata.as_bytes());
        for texture in &self.textures {
            bytes.extend_from_slice(texture);
        }
        bytes
    }
}

fn read(path: &Path) -> AppResult<Vec<u8>> {
    let file = File::open(path).map_err(|_| corrupt())?;
    let mut bytes = Vec::new();
    file.take(MAX_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| corrupt())?;
    if bytes.len() as u64 > MAX_BYTES {
        return Err(AppError::new("file_too_large"));
    }
    Ok(bytes)
}

fn local_resource(root: &Path, relative: &str) -> AppResult<Vec<u8>> {
    let invalid = || AppError::new("resource_forbidden");
    if relative.len() > 4096 || relative.contains([':', '\\', '%', '?', '#']) {
        return Err(invalid());
    }
    let mut target = root.to_path_buf();
    for part in Path::new(relative).components() {
        let Component::Normal(part) = part else {
            return Err(invalid());
        };
        target.push(part);
        if is_reparse_point(&target) {
            return Err(invalid());
        }
    }
    if target == root {
        return Err(invalid());
    }
    let root = root.canonicalize().map_err(|_| invalid())?;
    let target = target.canonicalize().map_err(|_| invalid())?;
    if !target.starts_with(root) {
        return Err(invalid());
    }
    read(&target)
}

pub fn inspect(path: &Path) -> AppResult<Mesh> {
    guard("model_corrupt", || {
        let bytes = read(path)?;
        let directory = path
            .parent()
            .filter(|dir| !dir.as_os_str().is_empty())
            .unwrap_or(Path::new("."));
        let mesh = match extension_of(path).as_str() {
            "gltf" | "glb" => gltf(&bytes, directory)?,
            "obj" => obj(
                std::str::from_utf8(&bytes).map_err(|_| corrupt())?,
                directory,
            )?,
            "fbx" => fbx::parse(&bytes, directory)?,
            "stl" => stl(&bytes)?,
            "ply" => ply(std::str::from_utf8(&bytes).map_err(|_| corrupt())?)?,
            _ => return Err(AppError::new("unsupported_format")),
        };
        if mesh.indices.is_empty()
            || !mesh.indices.len().is_multiple_of(3)
            || mesh
                .positions
                .iter()
                .chain(&mesh.normals)
                .flatten()
                .chain(mesh.uv.iter().flatten())
                .any(|v| !v.is_finite())
            || mesh
                .indices
                .iter()
                .any(|i| *i as usize >= mesh.positions.len())
        {
            return Err(corrupt());
        }
        Ok(mesh)
    })
}

fn gltf(bytes: &[u8], directory: &Path) -> AppResult<Mesh> {
    let document = gltf::Gltf::from_slice(bytes).map_err(|_| corrupt())?;
    let mut buffers = Vec::new();
    let mut allocated = 0usize;
    for buffer in document.buffers() {
        allocated = allocated.checked_add(buffer.length()).ok_or_else(corrupt)?;
        if allocated as u64 > MAX_BYTES || buffers.len() >= 64 {
            return Err(AppError::new("preview_limit"));
        }
        let data = match buffer.source() {
            gltf::buffer::Source::Bin => document.blob.clone().ok_or_else(corrupt)?,
            gltf::buffer::Source::Uri(uri) if uri.starts_with("data:") => {
                let encoded = uri.split_once(";base64,").ok_or_else(corrupt)?.1;
                STANDARD.decode(encoded).map_err(|_| corrupt())?
            }
            gltf::buffer::Source::Uri(uri) => local_resource(directory, uri)?,
        };
        if !(buffer.length()..=buffer.length().saturating_add(3)).contains(&data.len()) {
            return Err(corrupt());
        }
        buffers.push(data);
    }
    let mut mesh = Mesh::default();
    let mut has_normals = true;
    let mut has_uv = true;
    let meshes = scene_meshes(&document)?;
    let mut materials = std::collections::HashMap::new();
    let mut textures = std::collections::HashMap::new();
    for (primitive, world) in meshes
        .into_iter()
        .flat_map(|(mesh, world)| mesh.primitives().map(move |primitive| (primitive, world)))
    {
        let offset = mesh.indices.len();
        if primitive.mode() != gltf::mesh::Mode::Triangles {
            return Err(AppError::new("unsupported_format"));
        }
        let reader = primitive.reader(|buffer| buffers.get(buffer.index()).map(Vec::as_slice));
        let points = reader.read_positions().ok_or_else(corrupt)?;
        let count = points.len();
        let base = mesh.positions.len();
        if count > MAX_VERTICES - base {
            return Err(AppError::new("preview_limit"));
        }
        if world == Mat4::IDENTITY {
            mesh.positions.extend(points);
        } else {
            mesh.positions
                .extend(points.map(|p| world.transform_point3(Vec3::from_array(p)).to_array()));
        }
        if let Some(normals) = reader.read_normals().filter(|normal| normal.len() == count) {
            if world == Mat4::IDENTITY {
                mesh.normals.extend(normals);
            } else {
                let matrix = world.inverse().transpose();
                mesh.normals.extend(normals.map(|normal| {
                    matrix
                        .transform_vector3(Vec3::from_array(normal))
                        .normalize_or_zero()
                        .to_array()
                }));
            }
        } else {
            has_normals = false;
        }
        if let Some(uv) = reader.read_tex_coords(0) {
            let uv = uv.into_f32();
            if uv.len() == count {
                mesh.uv.extend(uv);
            } else {
                has_uv = false;
            }
        } else {
            has_uv = false;
        }
        if let Some(indices) = reader.read_indices() {
            let indices = indices.into_u32();
            if indices.len() > MAX_INDICES - mesh.indices.len() {
                return Err(AppError::new("preview_limit"));
            }
            for index in indices {
                if index as usize >= count {
                    return Err(corrupt());
                }
                mesh.indices.push(base as u32 + index);
            }
        } else {
            mesh.indices.extend(base as u32..(base + count) as u32);
        }
        if world.determinant() < 0.0 {
            for triangle in mesh.indices[offset..].as_chunks_mut::<3>().0 {
                triangle.swap(1, 2);
            }
        }
        let source = primitive.material();
        let key = source.index();
        let material = if let Some(&material) = materials.get(&key) {
            material
        } else {
            if materials.len() >= 1024 {
                return Err(AppError::new("preview_limit"));
            }
            let material = materials.len();
            let pbr = source.pbr_metallic_roughness();
            let texture = if let Some(texture) = pbr.base_color_texture() {
                let image = texture.texture().source();
                if let Some(&index) = textures.get(&image.index()) {
                    Some(index)
                } else {
                    if textures.len() >= 64 {
                        return Err(AppError::new("preview_limit"));
                    }
                    let bytes = gltf_texture(image.source(), &buffers, directory)?;
                    allocated = allocated.checked_add(bytes.len()).ok_or_else(corrupt)?;
                    if allocated as u64 > MAX_BYTES {
                        return Err(AppError::new("preview_limit"));
                    }
                    let index = mesh.textures.len();
                    textures.insert(image.index(), index);
                    mesh.textures.push(bytes);
                    Some(index)
                }
            } else {
                None
            };
            mesh.materials.push(Material {
                rgba: pbr.base_color_factor(),
                texture,
                metallic: pbr.metallic_factor(),
                roughness: pbr.roughness_factor(),
            });
            materials.insert(key, material);
            material
        };
        mesh.groups.push(DrawGroup {
            offset,
            count: mesh.indices.len() - offset,
            material,
        });
        if mesh.groups.len() > 4096 {
            return Err(AppError::new("preview_limit"));
        }
    }
    if !has_normals {
        mesh.normals.clear();
    }
    if !has_uv {
        mesh.uv.clear();
    }
    Ok(mesh)
}

fn point<'a>(mut fields: impl Iterator<Item = &'a str>) -> AppResult<[f32; 3]> {
    let mut p = [0.0; 3];
    for axis in &mut p {
        *axis = fields
            .next()
            .ok_or_else(corrupt)?
            .parse()
            .map_err(|_| corrupt())?;
    }
    Ok(p)
}

fn add_point(mesh: &mut Mesh, p: [f32; 3]) -> AppResult<()> {
    if mesh.positions.len() == MAX_VERTICES {
        return Err(AppError::new("preview_limit"));
    }
    mesh.positions.push(p);
    Ok(())
}

fn polygon(mesh: &mut Mesh, face: &[u32]) -> AppResult<()> {
    if face.len() < 3 {
        return Err(corrupt());
    }
    if (face.len() - 2) * 3 > MAX_INDICES - mesh.indices.len() {
        return Err(AppError::new("preview_limit"));
    }
    for pair in face[1..].windows(2) {
        mesh.indices.extend([face[0], pair[0], pair[1]]);
    }
    Ok(())
}

fn obj(text: &str, directory: &Path) -> AppResult<Mesh> {
    let mut mesh = Mesh::default();
    let mut face = Vec::new();
    for line in text.lines() {
        let mut fields = line
            .split('#')
            .next()
            .unwrap_or("")
            .split_ascii_whitespace();
        match fields.next() {
            Some("v") => add_point(&mut mesh, point(fields)?)?,
            Some("f") => {
                face.clear();
                for field in fields.take(8193) {
                    let index: i64 = field
                        .split('/')
                        .next()
                        .ok_or_else(corrupt)?
                        .parse()
                        .map_err(|_| corrupt())?;
                    let absolute = if index > 0 {
                        index - 1
                    } else {
                        mesh.positions.len() as i64 + index
                    };
                    if index == 0 || !(0..mesh.positions.len() as i64).contains(&absolute) {
                        return Err(corrupt());
                    }
                    face.push(absolute as u32);
                }
                if face.len() > 8192 {
                    return Err(AppError::new("preview_limit"));
                }
                polygon(&mut mesh, &face)?;
            }
            Some("mtllib") => {
                let file = fields.next().ok_or_else(corrupt)?;
                let material = local_resource(directory, file)?;
                let material = std::str::from_utf8(&material).map_err(|_| corrupt())?;
                for line in material.lines() {
                    let mut fields = line.split_ascii_whitespace();
                    if fields.next().is_some_and(|field| field.starts_with("map_"))
                        && let Some(texture) = fields.last()
                    {
                        local_resource(directory, texture)?;
                    }
                }
            }
            _ => {}
        }
    }
    Ok(mesh)
}

fn stl(bytes: &[u8]) -> AppResult<Mesh> {
    let mut mesh = Mesh::default();
    if let Some(raw) = bytes.get(80..84) {
        let count = u32::from_le_bytes(raw.try_into().map_err(|_| corrupt())?) as usize;
        if bytes.len() == 84 + count * 50 {
            if count > MAX_VERTICES / 3 {
                return Err(AppError::new("preview_limit"));
            }
            for triangle in bytes[84..].as_chunks::<50>().0 {
                for vertex in triangle[12..48].as_chunks::<12>().0 {
                    let mut p = [0.0; 3];
                    for (axis, raw) in p.iter_mut().zip(vertex.as_chunks::<4>().0) {
                        *axis = f32::from_le_bytes(*raw);
                    }
                    add_point(&mut mesh, p)?;
                }
            }
        }
    }
    if mesh.positions.is_empty() {
        let text = std::str::from_utf8(bytes).map_err(|_| corrupt())?;
        if !text.starts_with("solid")
            || !text
                .lines()
                .last()
                .is_some_and(|line| line.trim_start().starts_with("endsolid"))
        {
            return Err(corrupt());
        }
        for line in text.lines() {
            let mut fields = line.split_ascii_whitespace();
            if fields.next() == Some("vertex") {
                add_point(&mut mesh, point(fields)?)?;
            }
        }
    }
    mesh.indices.extend(0..mesh.positions.len() as u32);
    Ok(mesh)
}

fn ply(text: &str) -> AppResult<Mesh> {
    let mut lines = text.lines();
    if lines.next() != Some("ply") || lines.next() != Some("format ascii 1.0") {
        return Err(corrupt());
    }
    let mut vertices = 0;
    let mut faces = 0;
    let mut mesh = Mesh::default();
    loop {
        let line = lines.next().ok_or_else(corrupt)?;
        if let Some(count) = line.strip_prefix("element vertex ") {
            vertices = count.parse().map_err(|_| corrupt())?;
        } else if let Some(count) = line.strip_prefix("element face ") {
            faces = count.parse().map_err(|_| corrupt())?;
        } else if line == "end_header" {
            break;
        }
    }
    if vertices > MAX_VERTICES || faces > MAX_INDICES / 3 {
        return Err(AppError::new("preview_limit"));
    }
    for _ in 0..vertices {
        add_point(
            &mut mesh,
            point(lines.next().ok_or_else(corrupt)?.split_ascii_whitespace())?,
        )?;
    }
    for _ in 0..faces {
        let mut fields = lines.next().ok_or_else(corrupt)?.split_ascii_whitespace();
        let count: usize = fields
            .next()
            .ok_or_else(corrupt)?
            .parse()
            .map_err(|_| corrupt())?;
        if count > 8192 {
            return Err(AppError::new("preview_limit"));
        }
        let face = fields
            .take(count)
            .map(|field| field.parse().map_err(|_| corrupt()))
            .collect::<AppResult<Vec<u32>>>()?;
        if face.len() != count {
            return Err(corrupt());
        }
        polygon(&mut mesh, &face)?;
    }
    Ok(mesh)
}

fn scene_meshes(document: &gltf::Document) -> AppResult<Vec<(gltf::Mesh<'_>, Mat4)>> {
    let Some(scene) = document
        .default_scene()
        .or_else(|| document.scenes().next())
    else {
        return Ok(document
            .meshes()
            .map(|mesh| (mesh, Mat4::IDENTITY))
            .collect());
    };
    let mut stack: Vec<_> = scene.nodes().map(|node| (node, Mat4::IDENTITY)).collect();
    let mut meshes = Vec::new();
    let mut visited = 0;
    while let Some((node, parent)) = stack.pop() {
        visited += 1;
        if visited + stack.len() > 16384 {
            return Err(AppError::new("preview_limit"));
        }
        let world = parent * Mat4::from_cols_array_2d(&node.transform().matrix());
        if !world.is_finite() {
            return Err(corrupt());
        }
        if let Some(mesh) = node.mesh() {
            meshes.push((mesh, world));
        }
        stack.extend(node.children().map(|child| (child, world)));
    }
    Ok(meshes)
}

fn gltf_texture(
    source: gltf::image::Source<'_>,
    buffers: &[Vec<u8>],
    directory: &Path,
) -> AppResult<Vec<u8>> {
    let bytes = match source {
        gltf::image::Source::View { view, .. } => {
            let start = view.offset();
            let end = start.checked_add(view.length()).ok_or_else(corrupt)?;
            buffers
                .get(view.buffer().index())
                .and_then(|data| data.get(start..end))
                .ok_or_else(corrupt)?
                .to_vec()
        }
        gltf::image::Source::Uri { uri, .. } if uri.starts_with("data:") => {
            let encoded = uri.split_once(";base64,").ok_or_else(corrupt)?.1;
            STANDARD.decode(encoded).map_err(|_| corrupt())?
        }
        gltf::image::Source::Uri { uri, .. } => local_resource(directory, uri)?,
    };
    let format = image::guess_format(&bytes).map_err(|_| corrupt())?;
    if !matches!(
        format,
        image::ImageFormat::Png | image::ImageFormat::Jpeg | image::ImageFormat::WebP
    ) {
        return Err(AppError::new("unsupported_format"));
    }
    let (width, height) = image::ImageReader::with_format(std::io::Cursor::new(&bytes), format)
        .into_dimensions()
        .map_err(|_| corrupt())?;
    if u64::from(width) * u64::from(height) > 64 * 1024 * 1024 {
        return Err(AppError::new("preview_limit"));
    }
    Ok(bytes)
}
