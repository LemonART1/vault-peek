//! Read-only binary FBX reader: geometry, node transforms, material colours and
//! embedded or neighbouring diffuse textures. Skins, animation and ASCII FBX are
//! not supported.

use std::{collections::HashMap, io::Read, path::Path};

use flate2::read::ZlibDecoder;
use glam::{Mat4, Vec3};

use super::{DrawGroup, MAX_INDICES, MAX_VERTICES, Material, Mesh, corrupt, local_resource};
use crate::error::{AppError, AppResult};

const MAGIC: &[u8] = b"Kaydara FBX Binary  \0\x1a\0";
const MAX_NODES: usize = 3_000_000;
const MAX_DEPTH: usize = 48;
const MAX_ARRAY: usize = 40_000_000;
const MAX_TEXTURE_BYTES: usize = 64 * 1024 * 1024;

#[derive(Debug)]
enum Prop {
    Int(i64),
    Float(f64),
    Text(String),
    Raw(Vec<u8>),
    Floats(Vec<f64>),
    Ints(Vec<i64>),
}

#[derive(Debug, Default)]
struct Node {
    name: String,
    props: Vec<Prop>,
    children: Vec<Node>,
}

impl Node {
    fn child(&self, name: &str) -> Option<&Node> {
        self.children.iter().find(|node| node.name == name)
    }
    fn int(&self, index: usize) -> Option<i64> {
        match self.props.get(index)? {
            Prop::Int(v) => Some(*v),
            Prop::Float(v) => Some(*v as i64),
            _ => None,
        }
    }
    fn text(&self, index: usize) -> Option<&str> {
        match self.props.get(index)? {
            Prop::Text(text) => Some(text),
            _ => None,
        }
    }
    fn floats(&self) -> &[f64] {
        match self.props.first() {
            Some(Prop::Floats(values)) => values,
            _ => &[],
        }
    }
    fn ints(&self) -> &[i64] {
        match self.props.first() {
            Some(Prop::Ints(values)) => values,
            _ => &[],
        }
    }
    /// Number list of a `Properties70` entry such as "Lcl Rotation".
    fn property(&self, name: &str) -> Option<Vec<f64>> {
        let list = self.child("Properties70")?;
        let entry = list
            .children
            .iter()
            .find(|entry| entry.name == "P" && entry.text(0) == Some(name))?;
        Some(
            entry
                .props
                .iter()
                .skip(4)
                .filter_map(|prop| match prop {
                    Prop::Float(v) => Some(*v),
                    Prop::Int(v) => Some(*v as f64),
                    _ => None,
                })
                .collect(),
        )
    }
}

struct Cursor<'a> {
    bytes: &'a [u8],
    pos: usize,
    wide: bool,
    nodes: usize,
}

impl Cursor<'_> {
    fn take(&mut self, count: usize) -> AppResult<&[u8]> {
        let end = self.pos.checked_add(count).ok_or_else(corrupt)?;
        let slice = self.bytes.get(self.pos..end).ok_or_else(corrupt)?;
        self.pos = end;
        Ok(slice)
    }
    fn u32(&mut self) -> AppResult<u32> {
        Ok(u32::from_le_bytes(
            self.take(4)?.try_into().map_err(|_| corrupt())?,
        ))
    }
    fn word(&mut self) -> AppResult<usize> {
        if self.wide {
            let value = u64::from_le_bytes(self.take(8)?.try_into().map_err(|_| corrupt())?);
            usize::try_from(value).map_err(|_| corrupt())
        } else {
            Ok(self.u32()? as usize)
        }
    }

    fn array(&mut self, size: usize) -> AppResult<Vec<u8>> {
        let count = self.u32()? as usize;
        let encoding = self.u32()?;
        let stored = self.u32()? as usize;
        if count > MAX_ARRAY {
            return Err(AppError::new("preview_limit"));
        }
        let expected = count.checked_mul(size).ok_or_else(corrupt)?;
        let raw = self.take(stored)?;
        match encoding {
            0 if stored == expected => Ok(raw.to_vec()),
            1 => {
                let mut out = Vec::with_capacity(expected.min(1 << 24));
                ZlibDecoder::new(raw)
                    .take(expected as u64 + 1)
                    .read_to_end(&mut out)
                    .map_err(|_| corrupt())?;
                if out.len() == expected {
                    Ok(out)
                } else {
                    Err(corrupt())
                }
            }
            _ => Err(corrupt()),
        }
    }

    fn prop(&mut self) -> AppResult<Prop> {
        let code = self.take(1)?[0];
        let fixed = |bytes: &[u8]| -> AppResult<i64> {
            let mut buffer = [0u8; 8];
            buffer[..bytes.len()].copy_from_slice(bytes);
            Ok(i64::from_le_bytes(buffer))
        };
        Ok(match code {
            b'C' => Prop::Int(i64::from(self.take(1)?[0])),
            b'Y' => Prop::Int(i64::from(i16::from_le_bytes(
                self.take(2)?.try_into().map_err(|_| corrupt())?,
            ))),
            b'I' => Prop::Int(i64::from(i32::from_le_bytes(
                self.take(4)?.try_into().map_err(|_| corrupt())?,
            ))),
            b'L' => Prop::Int(fixed(self.take(8)?)?),
            b'F' => Prop::Float(f64::from(f32::from_le_bytes(
                self.take(4)?.try_into().map_err(|_| corrupt())?,
            ))),
            b'D' => Prop::Float(f64::from_le_bytes(
                self.take(8)?.try_into().map_err(|_| corrupt())?,
            )),
            b'S' | b'R' => {
                let length = self.u32()? as usize;
                let data = self.take(length)?;
                if code == b'S' {
                    Prop::Text(String::from_utf8_lossy(data).into_owned())
                } else {
                    Prop::Raw(data.to_vec())
                }
            }
            b'f' => Prop::Floats(
                self.array(4)?
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .map(|c| f64::from(f32::from_le_bytes(*c)))
                    .collect(),
            ),
            b'd' => Prop::Floats(
                self.array(8)?
                    .as_chunks::<8>()
                    .0
                    .iter()
                    .map(|c| f64::from_le_bytes(*c))
                    .collect(),
            ),
            b'i' => Prop::Ints(
                self.array(4)?
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .map(|c| i64::from(i32::from_le_bytes(*c)))
                    .collect(),
            ),
            b'l' => Prop::Ints(
                self.array(8)?
                    .as_chunks::<8>()
                    .0
                    .iter()
                    .map(|c| i64::from_le_bytes(*c))
                    .collect(),
            ),
            b'b' => Prop::Ints(self.array(1)?.iter().map(|b| i64::from(*b)).collect()),
            _ => return Err(corrupt()),
        })
    }

    fn node(&mut self, depth: usize) -> AppResult<Option<Node>> {
        if depth > MAX_DEPTH {
            return Err(AppError::new("preview_limit"));
        }
        let end = self.word()?;
        let count = self.word()?;
        let _list_bytes = self.word()?;
        let name_length = usize::from(self.take(1)?[0]);
        if end == 0 {
            return Ok(None);
        }
        if end > self.bytes.len() {
            return Err(corrupt());
        }
        self.nodes += 1;
        if self.nodes > MAX_NODES || count > 1 << 20 {
            return Err(AppError::new("preview_limit"));
        }
        let name = String::from_utf8_lossy(self.take(name_length)?).into_owned();
        let mut node = Node {
            name,
            ..Node::default()
        };
        for _ in 0..count {
            node.props.push(self.prop()?);
        }
        while self.pos < end {
            if end - self.pos < if self.wide { 25 } else { 13 } {
                self.pos = end;
                break;
            }
            match self.node(depth + 1)? {
                Some(child) => node.children.push(child),
                None => break,
            }
        }
        if self.pos > end {
            return Err(corrupt());
        }
        self.pos = end;
        Ok(Some(node))
    }
}

fn parse_tree(bytes: &[u8]) -> AppResult<Vec<Node>> {
    if !bytes.starts_with(MAGIC) {
        return Err(AppError::new("unsupported_format"));
    }
    let version = u32::from_le_bytes(
        bytes
            .get(23..27)
            .ok_or_else(corrupt)?
            .try_into()
            .map_err(|_| corrupt())?,
    );
    let mut cursor = Cursor {
        bytes,
        pos: 27,
        wide: version >= 7500,
        nodes: 0,
    };
    let mut roots = Vec::new();
    while cursor.pos + 13 < bytes.len() {
        match cursor.node(0)? {
            Some(node) => roots.push(node),
            None => break,
        }
    }
    Ok(roots)
}

fn rotation(angles: &[f64], order: i64) -> Mat4 {
    let axis = |index: usize, degrees: f64| {
        let radians = degrees.to_radians() as f32;
        match index {
            0 => Mat4::from_rotation_x(radians),
            1 => Mat4::from_rotation_y(radians),
            _ => Mat4::from_rotation_z(radians),
        }
    };
    let sequence: [usize; 3] = match order {
        1 => [0, 2, 1],
        2 => [1, 2, 0],
        3 => [1, 0, 2],
        4 => [2, 0, 1],
        5 => [2, 1, 0],
        _ => [0, 1, 2],
    };
    let mut matrix = Mat4::IDENTITY;
    for index in sequence {
        matrix = axis(index, angles.get(index).copied().unwrap_or(0.0)) * matrix;
    }
    matrix
}

fn local_matrix(model: &Node) -> Mat4 {
    let triple = |name: &str, default: f32| {
        let v = model.property(name).unwrap_or_default();
        Vec3::new(
            v.first().map_or(default, |x| *x as f32),
            v.get(1).map_or(default, |x| *x as f32),
            v.get(2).map_or(default, |x| *x as f32),
        )
    };
    let order = model
        .property("RotationOrder")
        .and_then(|v| v.first().copied())
        .unwrap_or(0.0) as i64;
    let pre = model.property("PreRotation").unwrap_or_default();
    let angles = model.property("Lcl Rotation").unwrap_or_default();
    Mat4::from_translation(triple("Lcl Translation", 0.0))
        * rotation(&pre, 0)
        * rotation(&angles, order)
        * Mat4::from_scale(triple("Lcl Scaling", 1.0))
}

struct Scene<'a> {
    models: HashMap<i64, &'a Node>,
    geometries: HashMap<i64, &'a Node>,
    materials: HashMap<i64, &'a Node>,
    textures: HashMap<i64, &'a Node>,
    videos: HashMap<i64, &'a Node>,
    parent: HashMap<i64, i64>,
    model_geometry: Vec<(i64, i64)>,
    model_materials: HashMap<i64, Vec<i64>>,
    material_texture: HashMap<i64, i64>,
    texture_video: HashMap<i64, i64>,
}

impl Scene<'_> {
    fn world(&self, id: i64) -> AppResult<Mat4> {
        let mut chain = Vec::new();
        let mut at = id;
        while let Some(model) = self.models.get(&at) {
            chain.push(*model);
            if chain.len() > 256 {
                return Err(corrupt());
            }
            match self.parent.get(&at) {
                Some(next) if self.models.contains_key(next) => at = *next,
                _ => break,
            }
        }
        let mut matrix = Mat4::IDENTITY;
        for model in chain.iter().rev() {
            matrix *= local_matrix(model);
        }
        Ok(matrix)
    }
}

pub(super) fn parse(bytes: &[u8], directory: &Path) -> AppResult<Mesh> {
    let roots = parse_tree(bytes)?;
    let find = |name: &str| roots.iter().find(|node| node.name == name);
    let up_axis = find("GlobalSettings")
        .and_then(|settings| settings.property("UpAxis"))
        .and_then(|v| v.first().copied())
        .unwrap_or(1.0) as i64;
    let up_sign = find("GlobalSettings")
        .and_then(|settings| settings.property("UpAxisSign"))
        .and_then(|v| v.first().copied())
        .unwrap_or(1.0);
    let orient = match (up_axis, up_sign < 0.0) {
        (2, false) => Mat4::from_rotation_x(-std::f32::consts::FRAC_PI_2),
        (2, true) => Mat4::from_rotation_x(std::f32::consts::FRAC_PI_2),
        (0, false) => Mat4::from_rotation_z(std::f32::consts::FRAC_PI_2),
        (0, true) => Mat4::from_rotation_z(-std::f32::consts::FRAC_PI_2),
        _ => Mat4::IDENTITY,
    };
    let objects = find("Objects").ok_or_else(corrupt)?;
    let mut scene = Scene {
        models: HashMap::new(),
        geometries: HashMap::new(),
        materials: HashMap::new(),
        textures: HashMap::new(),
        videos: HashMap::new(),
        parent: HashMap::new(),
        model_geometry: Vec::new(),
        model_materials: HashMap::new(),
        material_texture: HashMap::new(),
        texture_video: HashMap::new(),
    };
    for node in &objects.children {
        let Some(id) = node.int(0) else { continue };
        let table = match node.name.as_str() {
            "Model" => &mut scene.models,
            "Geometry" => &mut scene.geometries,
            "Material" => &mut scene.materials,
            "Texture" => &mut scene.textures,
            "Video" => &mut scene.videos,
            _ => continue,
        };
        table.insert(id, node);
    }
    if let Some(connections) = find("Connections") {
        for link in connections.children.iter().filter(|c| c.name == "C") {
            let (Some(kind), Some(child), Some(parent)) = (link.text(0), link.int(1), link.int(2))
            else {
                continue;
            };
            if scene.models.contains_key(&child) && kind == "OO" {
                scene.parent.insert(child, parent);
            } else if scene.geometries.contains_key(&child) && scene.models.contains_key(&parent) {
                scene.model_geometry.push((parent, child));
            } else if scene.materials.contains_key(&child) && scene.models.contains_key(&parent) {
                scene.model_materials.entry(parent).or_default().push(child);
            } else if scene.textures.contains_key(&child) && scene.materials.contains_key(&parent) {
                let channel = link.text(3).unwrap_or("").to_ascii_lowercase();
                if channel.contains("diffuse") || channel.contains("base") {
                    scene.material_texture.insert(parent, child);
                }
            } else if scene.videos.contains_key(&child) && scene.textures.contains_key(&parent) {
                scene.texture_video.insert(parent, child);
            }
        }
    }
    if scene.model_geometry.is_empty() {
        // Geometry that no model points at still shows up in the origin.
        let mut orphans: Vec<_> = scene.geometries.keys().copied().collect();
        orphans.sort_unstable();
        scene.model_geometry = orphans.into_iter().map(|g| (0, g)).collect();
    }
    scene
        .model_geometry
        .sort_by_key(|(model, geometry)| (*model, *geometry));

    let mut mesh = Mesh::default();
    let mut has_normals = true;
    let mut has_uv = true;
    let mut material_slot: HashMap<i64, usize> = HashMap::new();
    let mut texture_slot: HashMap<i64, usize> = HashMap::new();
    let mut default_material = None;
    let mut texture_bytes = 0usize;
    let mut resolve_material = |mesh: &mut Mesh, id: Option<i64>| -> AppResult<usize> {
        let Some(id) = id else {
            return Ok(*default_material.get_or_insert_with(|| {
                mesh.materials.push(Material {
                    rgba: [0.8, 0.8, 0.8, 1.0],
                    texture: None,
                    metallic: 0.0,
                    roughness: 0.8,
                });
                mesh.materials.len() - 1
            }));
        };
        if let Some(slot) = material_slot.get(&id) {
            return Ok(*slot);
        }
        if mesh.materials.len() >= 1024 {
            return Err(AppError::new("preview_limit"));
        }
        let node = scene.materials.get(&id).ok_or_else(corrupt)?;
        let color = node
            .property("DiffuseColor")
            .or_else(|| node.property("Diffuse"))
            .filter(|v| v.len() >= 3)
            .map_or([0.8, 0.8, 0.8], |v| [v[0] as f32, v[1] as f32, v[2] as f32]);
        let texture = scene.material_texture.get(&id).and_then(|texture| {
            if let Some(slot) = texture_slot.get(texture) {
                return Some(*slot);
            }
            let data = texture_data(&scene, *texture, directory)?;
            if mesh.textures.len() >= 32 || texture_bytes + data.len() > MAX_TEXTURE_BYTES {
                return None;
            }
            texture_bytes += data.len();
            mesh.textures.push(data);
            texture_slot.insert(*texture, mesh.textures.len() - 1);
            Some(mesh.textures.len() - 1)
        });
        mesh.materials.push(Material {
            rgba: if texture.is_some() {
                [1.0, 1.0, 1.0, 1.0]
            } else {
                [color[0], color[1], color[2], 1.0]
            },
            texture,
            metallic: 0.0,
            roughness: 0.8,
        });
        let slot = mesh.materials.len() - 1;
        material_slot.insert(id, slot);
        Ok(slot)
    };

    for (model_id, geometry_id) in scene.model_geometry.clone() {
        let geometry = scene.geometries.get(&geometry_id).ok_or_else(corrupt)?;
        if geometry.text(2) != Some("Mesh") {
            continue;
        }
        let world = orient
            * if model_id == 0 {
                Mat4::IDENTITY
            } else {
                scene.world(model_id)?
            };
        let normal_matrix = world.inverse().transpose();
        let flip = world.determinant() < 0.0;
        let vertices = geometry.child("Vertices").map_or(&[][..], Node::floats);
        let polygons = geometry
            .child("PolygonVertexIndex")
            .map_or(&[][..], Node::ints);
        if vertices.len() < 3 || polygons.len() < 3 {
            continue;
        }
        let normal_layer = geometry.child("LayerElementNormal");
        let uv_layer = geometry.child("LayerElementUV");
        let material_layer = geometry.child("LayerElementMaterial");
        let attribute = |layer: Option<&Node>,
                         data: &str,
                         index: &str,
                         width: usize,
                         corner: usize,
                         vertex: usize|
         -> Option<Vec<f64>> {
            let layer = layer?;
            let values = layer.child(data)?.floats();
            let by_vertex = layer
                .child("MappingInformationType")
                .and_then(|n| n.text(0))
                .is_some_and(|m| m.starts_with("ByVert"));
            let slot = if by_vertex { vertex } else { corner };
            let slot = match layer.child(index) {
                Some(list) if !list.ints().is_empty() => {
                    usize::try_from(*list.ints().get(slot)?).ok()?
                }
                _ => slot,
            };
            values
                .get(slot * width..slot * width + width)
                .map(<[f64]>::to_vec)
        };
        let mut model_slots: Vec<usize> = Vec::new();
        for id in scene.model_materials.get(&model_id).into_iter().flatten() {
            model_slots.push(resolve_material(&mut mesh, Some(*id))?);
        }
        if model_slots.is_empty() {
            model_slots.push(resolve_material(&mut mesh, None)?);
        }
        let per_polygon_material: Vec<i64> = material_layer
            .filter(|layer| {
                layer
                    .child("MappingInformationType")
                    .and_then(|n| n.text(0))
                    == Some("ByPolygon")
            })
            .and_then(|layer| layer.child("Materials"))
            .map(|n| n.ints().to_vec())
            .unwrap_or_default();

        let mut buckets: Vec<Vec<u32>> = vec![Vec::new(); model_slots.len()];
        let mut corners: Vec<u32> = Vec::new();
        let mut polygon_index = 0usize;
        let start_vertices = mesh.positions.len();
        for (corner, raw) in polygons.iter().enumerate() {
            let vertex = if *raw < 0 { !*raw } else { *raw };
            let vertex = usize::try_from(vertex).map_err(|_| corrupt())?;
            let position = vertices
                .get(vertex * 3..vertex * 3 + 3)
                .ok_or_else(corrupt)?;
            if mesh.positions.len() >= MAX_VERTICES {
                return Err(AppError::new("preview_limit"));
            }
            let point = world.transform_point3(Vec3::new(
                position[0] as f32,
                position[1] as f32,
                position[2] as f32,
            ));
            mesh.positions.push(point.to_array());
            match attribute(normal_layer, "Normals", "NormalsIndex", 3, corner, vertex) {
                Some(n) => mesh.normals.push(
                    normal_matrix
                        .transform_vector3(Vec3::new(n[0] as f32, n[1] as f32, n[2] as f32))
                        .normalize_or_zero()
                        .to_array(),
                ),
                None => has_normals = false,
            }
            match attribute(uv_layer, "UV", "UVIndex", 2, corner, vertex) {
                Some(uv) => mesh.uv.push([uv[0] as f32, 1.0 - uv[1] as f32]),
                None => has_uv = false,
            }
            corners.push((mesh.positions.len() - 1) as u32);
            if *raw < 0 {
                if corners.len() >= 3 {
                    let material = per_polygon_material
                        .get(polygon_index)
                        .and_then(|m| usize::try_from(*m).ok())
                        .filter(|m| *m < buckets.len())
                        .unwrap_or(0);
                    let bucket = &mut buckets[material];
                    let total: usize = mesh.indices.len() + bucket.len();
                    if (corners.len() - 2) * 3 > MAX_INDICES.saturating_sub(total) {
                        return Err(AppError::new("preview_limit"));
                    }
                    for pair in corners[1..].windows(2) {
                        if flip {
                            bucket.extend([corners[0], pair[1], pair[0]]);
                        } else {
                            bucket.extend([corners[0], pair[0], pair[1]]);
                        }
                    }
                }
                corners.clear();
                polygon_index += 1;
            }
        }
        if mesh.positions.len() == start_vertices {
            continue;
        }
        for (bucket, material) in buckets.into_iter().zip(&model_slots) {
            if bucket.is_empty() {
                continue;
            }
            let offset = mesh.indices.len();
            mesh.indices.extend(bucket);
            mesh.groups.push(DrawGroup {
                offset,
                count: mesh.indices.len() - offset,
                material: *material,
            });
        }
        if mesh.groups.len() > 4096 {
            return Err(AppError::new("preview_limit"));
        }
    }
    if mesh.indices.is_empty() {
        return Err(corrupt());
    }
    if !has_normals {
        mesh.normals.clear();
    }
    if !has_uv {
        mesh.uv.clear();
    }
    Ok(mesh)
}

fn texture_data(scene: &Scene<'_>, texture: i64, directory: &Path) -> Option<Vec<u8>> {
    let node = scene.textures.get(&texture)?;
    if let Some(video) = scene
        .texture_video
        .get(&texture)
        .and_then(|id| scene.videos.get(id))
        && let Some(Prop::Raw(data)) = video.child("Content").and_then(|c| c.props.first())
        && !data.is_empty()
    {
        return Some(data.clone());
    }
    let name = ["RelativeFilename", "FileName"]
        .into_iter()
        .filter_map(|key| node.child(key).and_then(|n| n.text(0)))
        .find(|text| !text.is_empty())?;
    let file = name.rsplit(['/', '\\']).next()?;
    local_resource(directory, file).ok()
}
