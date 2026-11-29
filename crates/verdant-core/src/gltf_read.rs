//! Verdant's own Khronos glTF 2.0 reader (`VE-92`, `AUTH-KHRONOS-GLTF2-FORMAT`).
//!
//! Reads a GLB container (glTF 2.0 §4) or a JSON `.gltf` document into the meshes, materials,
//! textures, nodes, skins, animations and scenes the importer walks, and decodes accessors
//! (§3.6.2) with their buffer views, byte strides, normalization and sparse storage. The JSON is
//! read through `serde_json::Value`, so the reader adds no typed decoder per glTF property; every
//! number the format fixes (chunk framing, component and accessor types, primitive modes, defaults)
//! is read from the locked `catalogs/khronos/gltf2-format.json`.

use std::collections::BTreeMap;
use std::mem::size_of;
use std::sync::OnceLock;

use serde_json::Value;

use crate::error::AssetValidationError;
use crate::math::{DIM_HOMOGENEOUS, DIM_SPATIAL};

/// `AUTH-KHRONOS-GLTF2-FORMAT` catalog bytes.
pub const LOCKED_GLTF2_FORMAT_JSON: &str = crate::standards::EMBEDDED_GLTF2_FORMAT_JSON;

/// An accessor component type of glTF 2.0 §3.6.2.2.
#[derive(Clone, Copy, Debug)]
struct Component {
    code: u64,
    bytes: usize,
    signed: bool,
    float: bool,
    max: f64,
}

/// The locked catalog's numbers.
struct Format {
    magic: Vec<u8>,
    version: u64,
    header_bytes: usize,
    chunk_header_bytes: usize,
    json_chunk: Vec<u8>,
    bin_chunk: Vec<u8>,
    components: BTreeMap<String, Component>,
    types: BTreeMap<String, usize>,
    modes: BTreeMap<String, u64>,
    default_mode: u64,
    targets: BTreeMap<String, u64>,
    translation: [f32; DIM_SPATIAL],
    rotation: [f32; DIM_HOMOGENEOUS],
    scale: [f32; DIM_SPATIAL],
    matrix_elements: usize,
    material: Material,
    attributes: BTreeMap<String, String>,
    paths: BTreeMap<String, String>,
}

fn f32_array<const N: usize>(v: &Value) -> Option<[f32; N]> {
    let a = v.as_array()?;
    if a.len() != N {
        return None;
    }
    let mut out = [0.0_f32; N];
    for (o, x) in out.iter_mut().zip(a) {
        *o = x.as_f64()? as f32;
    }
    Some(out)
}

fn format() -> &'static Format {
    static F: OnceLock<Format> = OnceLock::new();
    F.get_or_init(|| {
        let v: Value = serde_json::from_str(LOCKED_GLTF2_FORMAT_JSON)
            .unwrap_or_else(|e| unreachable!("catalogs/khronos/gltf2-format.json is locked: {e}"));
        let n = |sec: &str, key: &str| -> u64 {
            v[sec][key].as_u64().unwrap_or_else(|| {
                unreachable!("catalogs/khronos/gltf2-format.json names {sec}.{key}")
            })
        };
        let u = |sec: &str, key: &str| usize::try_from(n(sec, key)).unwrap_or_default();
        let s = |sec: &str, key: &str| v[sec][key].as_str().unwrap_or_default().to_string();
        let map_u64 = |sec: &str| -> BTreeMap<String, u64> {
            v[sec]
                .as_object()
                .map(|o| {
                    o.iter()
                        .filter_map(|(k, x)| Some((k.clone(), x.as_u64()?)))
                        .collect()
                })
                .unwrap_or_default()
        };
        let map_str = |sec: &str| -> BTreeMap<String, String> {
            v[sec]
                .as_object()
                .map(|o| {
                    o.iter()
                        .filter_map(|(k, x)| Some((k.clone(), x.as_str()?.to_string())))
                        .collect()
                })
                .unwrap_or_default()
        };
        let components = v["componentTypes"]
            .as_array()
            .map(|a| {
                a.iter()
                    .filter_map(|c| {
                        let float = c["float"].as_bool().unwrap_or(false);
                        Some((
                            c["name"].as_str()?.to_string(),
                            Component {
                                code: c["code"].as_u64()?,
                                bytes: usize::try_from(c["bytes"].as_u64()?).ok()?,
                                signed: c["signed"].as_bool()?,
                                float,
                                max: if float { 1.0 } else { c["max"].as_f64()? },
                            },
                        ))
                    })
                    .collect()
            })
            .unwrap_or_default();
        let types = map_u64("accessorTypes")
            .into_iter()
            .map(|(k, x)| (k, usize::try_from(x).unwrap_or_default()))
            .collect();
        let modes = map_u64("primitiveModes");
        let default_mode = modes
            .get(v["defaultPrimitiveMode"].as_str().unwrap_or_default())
            .copied()
            .unwrap_or_default();
        let nd = &v["nodeDefaults"];
        let md = &v["materialDefaults"];
        Format {
            magic: s("glb", "magic").into_bytes(),
            version: n("glb", "version"),
            header_bytes: u("glb", "headerBytes"),
            chunk_header_bytes: u("glb", "chunkHeaderBytes"),
            json_chunk: s("glb", "jsonChunkType").into_bytes(),
            bin_chunk: s("glb", "binChunkType").into_bytes(),
            components,
            types,
            modes,
            default_mode,
            targets: map_u64("bufferViewTargets"),
            translation: f32_array(&nd["translation"]).unwrap_or_default(),
            rotation: f32_array(&nd["rotation"]).unwrap_or_default(),
            scale: f32_array(&nd["scale"]).unwrap_or_default(),
            matrix_elements: u("nodeDefaults", "matrixElements"),
            material: Material {
                name: None,
                base_color_factor: f32_array(&md["baseColorFactor"]).unwrap_or_default(),
                metallic_factor: md["metallicFactor"].as_f64().unwrap_or_default() as f32,
                roughness_factor: md["roughnessFactor"].as_f64().unwrap_or_default() as f32,
                emissive_factor: f32_array(&md["emissiveFactor"]).unwrap_or_default(),
                double_sided: md["doubleSided"].as_bool().unwrap_or_default(),
                base_color_texture: None,
                metallic_roughness_texture: None,
                normal_texture: None,
                emissive_texture: None,
            },
            attributes: map_str("attributes"),
            paths: map_str("animationPaths"),
        }
    })
}

/// The glTF 2.0 code of an accessor component type, by its specification name (`FLOAT`, ...).
pub fn component_code(name: &str) -> u64 {
    format()
        .components
        .get(name)
        .map(|c| c.code)
        .unwrap_or_default()
}

/// The glTF 2.0 code of a buffer view target (`ARRAY_BUFFER`, `ELEMENT_ARRAY_BUFFER`).
pub fn target_code(name: &str) -> u64 {
    format().targets.get(name).copied().unwrap_or_default()
}

/// The glTF 2.0 code of a primitive topology mode (`TRIANGLES`, ...).
pub fn mode_code(name: &str) -> u64 {
    format().modes.get(name).copied().unwrap_or_default()
}

/// The attribute semantic the catalog names for `role` (`position`, `normal`) or, for an indexed
/// semantic (`texcoord`, `color`, `joints`, `weights`), set `set`.
pub fn semantic(role: &str, set: Option<usize>) -> String {
    let base = format().attributes.get(role).cloned().unwrap_or_default();
    match set {
        Some(i) => format!("{base}{i}"),
        None => base,
    }
}

fn reject(message: impl Into<String>) -> AssetValidationError {
    AssetValidationError::GltfOracleRejected {
        oracle_message: message.into(),
    }
}

/// How integer accessor components become floats.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Norm {
    /// Normalized only when the accessor says `normalized` (positions, normals, inputs).
    Declared,
    /// Always normalized (texture coordinates, colors, weights, rotations: §3.7.2.1, §3.11).
    Always,
}

#[derive(Clone, Debug)]
struct View {
    buffer: usize,
    offset: usize,
    length: usize,
    stride: Option<usize>,
}

#[derive(Clone, Debug)]
struct SparseStore {
    count: usize,
    indices_view: usize,
    indices_offset: usize,
    indices_component: Component,
    values_view: usize,
    values_offset: usize,
}

#[derive(Clone, Debug)]
struct Accessor {
    view: Option<usize>,
    offset: usize,
    component: Component,
    normalized: bool,
    count: usize,
    width: usize,
    sparse: Option<SparseStore>,
}

/// A glTF 2.0 material (§3.9) with the specification's defaults filled in.
#[derive(Clone, Debug)]
pub struct Material {
    /// `name`.
    pub name: Option<String>,
    /// `pbrMetallicRoughness.baseColorFactor`.
    pub base_color_factor: [f32; DIM_HOMOGENEOUS],
    /// `pbrMetallicRoughness.metallicFactor`.
    pub metallic_factor: f32,
    /// `pbrMetallicRoughness.roughnessFactor`.
    pub roughness_factor: f32,
    /// `emissiveFactor`.
    pub emissive_factor: [f32; DIM_SPATIAL],
    /// `doubleSided`.
    pub double_sided: bool,
    /// Texture index of `pbrMetallicRoughness.baseColorTexture`.
    pub base_color_texture: Option<usize>,
    /// Texture index of `pbrMetallicRoughness.metallicRoughnessTexture`.
    pub metallic_roughness_texture: Option<usize>,
    /// Texture index of `normalTexture`.
    pub normal_texture: Option<usize>,
    /// Texture index of `emissiveTexture`.
    pub emissive_texture: Option<usize>,
}

/// A mesh primitive (§3.7.2).
#[derive(Clone, Debug)]
pub struct Primitive {
    /// Topology mode code.
    pub mode: u64,
    /// Material index, if any.
    pub material: Option<usize>,
    /// Attribute semantic to accessor index.
    pub attributes: BTreeMap<String, usize>,
    /// Index accessor, if any.
    pub indices: Option<usize>,
}

/// A mesh (§3.7.2).
#[derive(Clone, Debug)]
pub struct Mesh {
    /// `name`.
    pub name: Option<String>,
    /// `primitives`.
    pub primitives: Vec<Primitive>,
}

/// A node (§3.5.2) with its local transform decomposed into translation, rotation and scale.
#[derive(Clone, Debug)]
pub struct Node {
    /// `name`.
    pub name: Option<String>,
    /// `children` node indices.
    pub children: Vec<usize>,
    /// `mesh` index.
    pub mesh: Option<usize>,
    /// `skin` index.
    pub skin: Option<usize>,
    /// `extras`.
    pub extras: Option<Value>,
    /// Local translation.
    pub translation: [f32; DIM_SPATIAL],
    /// Local rotation quaternion `(x, y, z, w)`.
    pub rotation: [f32; DIM_HOMOGENEOUS],
    /// Local scale.
    pub scale: [f32; DIM_SPATIAL],
}

/// An animation channel (§3.11) resolved through its sampler.
#[derive(Clone, Debug)]
pub struct Channel {
    /// Target node.
    pub node: Option<usize>,
    /// Target path (`translation`, `rotation`, `scale`, `weights`).
    pub path: String,
    /// Sampler input accessor (keyframe times in seconds).
    pub input: usize,
    /// Sampler output accessor.
    pub output: usize,
}

/// An animation (§3.11).
#[derive(Clone, Debug)]
pub struct Animation {
    /// `name`.
    pub name: Option<String>,
    /// `channels`.
    pub channels: Vec<Channel>,
}

/// A glTF 2.0 document with its binary buffers.
#[derive(Clone, Debug)]
pub struct Document {
    /// `meshes`.
    pub meshes: Vec<Mesh>,
    /// `materials`.
    pub materials: Vec<Material>,
    /// `textures[i].source` image index.
    pub textures: Vec<Option<usize>>,
    /// `nodes`.
    pub nodes: Vec<Node>,
    /// `skins[i].joints`.
    pub skins: Vec<Vec<usize>>,
    /// `animations`.
    pub animations: Vec<Animation>,
    /// `scenes[i].nodes`.
    pub scenes: Vec<Vec<usize>>,
    /// `scene`.
    pub scene: Option<usize>,
    /// Buffer bytes, by buffer index.
    pub buffers: Vec<Vec<u8>>,
    accessors: Vec<Accessor>,
    views: Vec<View>,
}

fn le_u32(bytes: &[u8], at: usize) -> Option<u32> {
    let end = at.checked_add(size_of::<u32>())?;
    bytes.get(at..end)?.try_into().ok().map(u32::from_le_bytes)
}

/// A GLB chunk's type and data.
type Chunk<'a> = Option<(&'a [u8], &'a [u8])>;

/// Splits a GLB container into its JSON chunk and optional binary chunk (§4.3, §4.4).
fn split_glb(bytes: &[u8]) -> Result<(&[u8], Option<&[u8]>), AssetValidationError> {
    let f = format();
    let word = size_of::<u32>();
    let version = le_u32(bytes, f.magic.len()).ok_or_else(|| reject("GLB header truncated"))?;
    if u64::from(version) != f.version {
        return Err(reject(format!("GLB version {version} is not glTF 2")));
    }
    let declared = le_u32(bytes, f.magic.len() + word)
        .and_then(|x| usize::try_from(x).ok())
        .ok_or_else(|| reject("GLB header truncated"))?;
    if declared > bytes.len() || declared < f.header_bytes {
        return Err(reject("GLB length exceeds the payload"));
    }
    let bytes = &bytes[..declared];
    let chunk = |at: usize| -> Result<Chunk<'_>, AssetValidationError> {
        if at >= bytes.len() {
            return Ok(None);
        }
        let len = le_u32(bytes, at)
            .and_then(|x| usize::try_from(x).ok())
            .ok_or_else(|| reject("GLB chunk header truncated"))?;
        let kind = bytes
            .get(at + word..at + f.chunk_header_bytes)
            .ok_or_else(|| reject("GLB chunk header truncated"))?;
        let start = at + f.chunk_header_bytes;
        let data = start
            .checked_add(len)
            .and_then(|end| bytes.get(start..end))
            .ok_or_else(|| reject("GLB chunk exceeds the payload"))?;
        Ok(Some((kind, data)))
    };
    let (kind, json) = chunk(f.header_bytes)?.ok_or_else(|| reject("GLB has no JSON chunk"))?;
    if kind != f.json_chunk.as_slice() {
        return Err(reject("GLB first chunk is not JSON"));
    }
    let next = f.header_bytes + f.chunk_header_bytes + json.len();
    let bin = match chunk(next)? {
        Some((kind, data)) if kind == f.bin_chunk.as_slice() => Some(data),
        _ => None,
    };
    Ok((json, bin))
}

fn opt_index(v: &Value, len: usize, what: &str) -> Result<Option<usize>, AssetValidationError> {
    if v.is_null() {
        return Ok(None);
    }
    let i = v
        .as_u64()
        .and_then(|x| usize::try_from(x).ok())
        .ok_or_else(|| reject(format!("{what} is not an index")))?;
    if i >= len {
        return Err(reject(format!("{what} {i} is out of range ({len})")));
    }
    Ok(Some(i))
}

fn index(v: &Value, len: usize, what: &str) -> Result<usize, AssetValidationError> {
    opt_index(v, len, what)?.ok_or_else(|| reject(format!("{what} is missing")))
}

fn size(v: &Value, what: &str) -> Result<usize, AssetValidationError> {
    if v.is_null() {
        return Ok(0);
    }
    v.as_u64()
        .and_then(|x| usize::try_from(x).ok())
        .ok_or_else(|| reject(format!("{what} is not a size")))
}

fn array<'a>(root: &'a Value, key: &str) -> &'a [Value] {
    root[key].as_array().map_or(&[], Vec::as_slice)
}

fn name(v: &Value) -> Option<String> {
    v["name"].as_str().map(ToOwned::to_owned)
}

fn component(v: &Value, what: &str) -> Result<Component, AssetValidationError> {
    let code = v
        .as_u64()
        .ok_or_else(|| reject(format!("{what} has no componentType")))?;
    format()
        .components
        .values()
        .find(|c| c.code == code)
        .copied()
        .ok_or_else(|| reject(format!("{what} componentType {code} is not glTF 2.0")))
}

/// Decomposes a column-major node matrix into translation, rotation and scale.
fn decompose(
    m: &[f32],
) -> (
    [f32; DIM_SPATIAL],
    [f32; DIM_HOMOGENEOUS],
    [f32; DIM_SPATIAL],
) {
    let w = DIM_HOMOGENEOUS;
    let col = |c: usize| [m[c * w], m[c * w + 1], m[c * w + 1 + 1]];
    let (two, three) = (1 + 1, DIM_SPATIAL);
    let translation = col(three);
    let mut axes = [col(0), col(1), col(two)];
    let len = |a: [f32; DIM_SPATIAL]| (a[0] * a[0] + a[1] * a[1] + a[two] * a[two]).sqrt();
    let [x, y, z] = axes;
    let det = x[0] * (y[1] * z[two] - z[1] * y[two]) - y[0] * (x[1] * z[two] - z[1] * x[two])
        + z[0] * (x[1] * y[two] - y[1] * x[two]);
    let scale = [len(x), len(y), det.signum() * len(z)];
    for (a, s) in axes.iter_mut().zip(scale) {
        for e in a.iter_mut() {
            *e *= 1.0 / s;
        }
    }
    let [x, y, z] = axes;
    let half = 1.0_f32 / (1.0 + 1.0);
    let trace = x[0] + y[1] + z[two];
    let (qw, qx, qy, qz);
    if trace >= 0.0 {
        let s = (1.0 + trace).sqrt();
        qw = half * s;
        let s = half / s;
        qx = (y[two] - z[1]) * s;
        qy = (z[0] - x[two]) * s;
        qz = (x[1] - y[0]) * s;
    } else if x[0] > y[1] && x[0] > z[two] {
        let s = ((x[0] - y[1] - z[two]) + 1.0).sqrt();
        qx = half * s;
        let s = half / s;
        qy = (y[0] + x[1]) * s;
        qz = (x[two] + z[0]) * s;
        qw = (y[two] - z[1]) * s;
    } else if y[1] > z[two] {
        let s = ((y[1] - x[0] - z[two]) + 1.0).sqrt();
        qy = half * s;
        let s = half / s;
        qz = (z[1] + y[two]) * s;
        qx = (y[0] + x[1]) * s;
        qw = (z[0] - x[two]) * s;
    } else {
        let s = ((z[two] - x[0] - y[1]) + 1.0).sqrt();
        qz = half * s;
        let s = half / s;
        qx = (x[two] + z[0]) * s;
        qy = (z[1] + y[two]) * s;
        qw = (x[1] - y[0]) * s;
    }
    (translation, [qx, qy, qz, qw], scale)
}

impl Document {
    /// Reads a GLB or JSON glTF 2.0 payload. `buffers`, when given, are the payload's buffers as
    /// another loader resolved them; otherwise each buffer must be the GLB binary chunk.
    pub fn parse(
        bytes: &[u8],
        buffers: Option<Vec<Vec<u8>>>,
    ) -> Result<Self, AssetValidationError> {
        let f = format();
        let (json, bin) = if bytes.starts_with(&f.magic) {
            split_glb(bytes)?
        } else {
            (bytes, None)
        };
        let root: Value = serde_json::from_slice(json).map_err(|e| reject(e.to_string()))?;
        if !root.is_object() {
            return Err(reject("glTF root is not an object"));
        }
        if !root["asset"]["version"].is_string() {
            return Err(reject("glTF asset.version is missing"));
        }

        let json_buffers = array(&root, "buffers");
        let buffers = match buffers {
            Some(b) if b.len() == json_buffers.len() => b,
            Some(_) => return Err(reject("resolved buffers do not match glTF buffers")),
            None => {
                let mut out = Vec::with_capacity(json_buffers.len());
                for b in json_buffers {
                    let len = size(&b["byteLength"], "buffer.byteLength")?;
                    if !b["uri"].is_null() {
                        return Err(reject(
                            "external URI buffers are not supported in wasm32 GLB loader",
                        ));
                    }
                    let blob = bin.unwrap_or_default();
                    if blob.len() < len {
                        return Err(reject(
                            "GLB binary chunk shorter than declared buffer length",
                        ));
                    }
                    out.push(blob[..len].to_vec());
                }
                out
            }
        };

        let mut views = Vec::new();
        for v in array(&root, "bufferViews") {
            let buffer = index(&v["buffer"], buffers.len(), "bufferView.buffer")?;
            let view = View {
                buffer,
                offset: size(&v["byteOffset"], "bufferView.byteOffset")?,
                length: size(&v["byteLength"], "bufferView.byteLength")?,
                stride: match size(&v["byteStride"], "bufferView.byteStride")? {
                    0 => None,
                    s => Some(s),
                },
            };
            if view
                .offset
                .checked_add(view.length)
                .is_none_or(|end| end > buffers[buffer].len())
            {
                return Err(reject("bufferView exceeds its buffer"));
            }
            views.push(view);
        }

        let mut accessors = Vec::new();
        for a in array(&root, "accessors") {
            let ty = a["type"].as_str().unwrap_or_default();
            let width = *f
                .types
                .get(ty)
                .ok_or_else(|| reject(format!("accessor type {ty:?} is not glTF 2.0")))?;
            let sp = &a["sparse"];
            let sparse = if sp.is_null() {
                None
            } else {
                Some(SparseStore {
                    count: size(&sp["count"], "sparse.count")?,
                    indices_view: index(
                        &sp["indices"]["bufferView"],
                        views.len(),
                        "sparse.indices",
                    )?,
                    indices_offset: size(
                        &sp["indices"]["byteOffset"],
                        "sparse.indices.byteOffset",
                    )?,
                    indices_component: component(
                        &sp["indices"]["componentType"],
                        "sparse.indices",
                    )?,
                    values_view: index(&sp["values"]["bufferView"], views.len(), "sparse.values")?,
                    values_offset: size(&sp["values"]["byteOffset"], "sparse.values.byteOffset")?,
                })
            };
            accessors.push(Accessor {
                view: opt_index(&a["bufferView"], views.len(), "accessor.bufferView")?,
                offset: size(&a["byteOffset"], "accessor.byteOffset")?,
                component: component(&a["componentType"], "accessor")?,
                normalized: a["normalized"].as_bool().unwrap_or(false),
                count: size(&a["count"], "accessor.count")?,
                width,
                sparse,
            });
        }

        let images = array(&root, "images").len();
        let mut textures = Vec::new();
        for t in array(&root, "textures") {
            textures.push(opt_index(&t["source"], images, "texture.source")?);
        }
        let tex = |v: &Value, what: &str| opt_index(&v["index"], textures.len(), what);

        let mut materials = Vec::new();
        for m in array(&root, "materials") {
            let pbr = &m["pbrMetallicRoughness"];
            let d = &f.material;
            materials.push(Material {
                name: name(m),
                base_color_factor: f32_array(&pbr["baseColorFactor"])
                    .unwrap_or(d.base_color_factor),
                metallic_factor: pbr["metallicFactor"]
                    .as_f64()
                    .map_or(d.metallic_factor, |x| x as f32),
                roughness_factor: pbr["roughnessFactor"]
                    .as_f64()
                    .map_or(d.roughness_factor, |x| x as f32),
                emissive_factor: f32_array(&m["emissiveFactor"]).unwrap_or(d.emissive_factor),
                double_sided: m["doubleSided"].as_bool().unwrap_or(d.double_sided),
                base_color_texture: tex(&pbr["baseColorTexture"], "baseColorTexture")?,
                metallic_roughness_texture: tex(
                    &pbr["metallicRoughnessTexture"],
                    "metallicRoughnessTexture",
                )?,
                normal_texture: tex(&m["normalTexture"], "normalTexture")?,
                emissive_texture: tex(&m["emissiveTexture"], "emissiveTexture")?,
            });
        }

        let mut meshes = Vec::new();
        for m in array(&root, "meshes") {
            let mut primitives = Vec::new();
            for p in array(m, "primitives") {
                let mut attributes = BTreeMap::new();
                if let Some(obj) = p["attributes"].as_object() {
                    for (k, v) in obj {
                        attributes.insert(k.clone(), index(v, accessors.len(), k)?);
                    }
                } else {
                    return Err(reject("mesh primitive has no attributes"));
                }
                primitives.push(Primitive {
                    mode: p["mode"].as_u64().unwrap_or(f.default_mode),
                    material: opt_index(&p["material"], materials.len(), "primitive.material")?,
                    attributes,
                    indices: opt_index(&p["indices"], accessors.len(), "primitive.indices")?,
                });
            }
            meshes.push(Mesh {
                name: name(m),
                primitives,
            });
        }

        let json_nodes = array(&root, "nodes");
        let skin_count = array(&root, "skins").len();
        let mut nodes = Vec::new();
        for n in json_nodes {
            let mut children = Vec::new();
            for c in array(n, "children") {
                children.push(index(c, json_nodes.len(), "node.children")?);
            }
            let (translation, rotation, scale) = match n["matrix"].as_array() {
                Some(m) if m.len() == f.matrix_elements => {
                    let flat: Vec<f32> = m
                        .iter()
                        .map(|x| x.as_f64().unwrap_or_default() as f32)
                        .collect();
                    decompose(&flat)
                }
                _ => (
                    f32_array(&n["translation"]).unwrap_or(f.translation),
                    f32_array(&n["rotation"]).unwrap_or(f.rotation),
                    f32_array(&n["scale"]).unwrap_or(f.scale),
                ),
            };
            nodes.push(Node {
                name: name(n),
                children,
                mesh: opt_index(&n["mesh"], meshes.len(), "node.mesh")?,
                skin: opt_index(&n["skin"], skin_count, "node.skin")?,
                extras: (!n["extras"].is_null()).then(|| n["extras"].clone()),
                translation,
                rotation,
                scale,
            });
        }

        let mut skins = Vec::new();
        for s in array(&root, "skins") {
            let mut joints = Vec::new();
            for j in array(s, "joints") {
                joints.push(index(j, nodes.len(), "skin.joints")?);
            }
            skins.push(joints);
        }

        let mut animations = Vec::new();
        for a in array(&root, "animations") {
            let samplers = array(a, "samplers");
            let mut channels = Vec::new();
            for c in array(a, "channels") {
                let s = &samplers[index(&c["sampler"], samplers.len(), "channel.sampler")?];
                channels.push(Channel {
                    node: opt_index(&c["target"]["node"], nodes.len(), "channel.target.node")?,
                    path: c["target"]["path"].as_str().unwrap_or_default().to_string(),
                    input: index(&s["input"], accessors.len(), "sampler.input")?,
                    output: index(&s["output"], accessors.len(), "sampler.output")?,
                });
            }
            animations.push(Animation {
                name: name(a),
                channels,
            });
        }

        let mut scenes = Vec::new();
        for s in array(&root, "scenes") {
            let mut roots = Vec::new();
            for n in array(s, "nodes") {
                roots.push(index(n, nodes.len(), "scene.nodes")?);
            }
            scenes.push(roots);
        }
        let scene = opt_index(&root["scene"], scenes.len(), "scene")?;

        Ok(Self {
            meshes,
            materials,
            textures,
            nodes,
            skins,
            animations,
            scenes,
            scene,
            buffers,
            accessors,
            views,
        })
    }

    /// The material a primitive renders with: its own, or the specification's default.
    pub fn material_of(&self, prim: &Primitive) -> &Material {
        prim.material
            .and_then(|i| self.materials.get(i))
            .unwrap_or(&format().material)
    }

    /// The image a texture samples.
    pub fn texture_source(&self, texture: Option<usize>) -> Option<usize> {
        texture.and_then(|t| self.textures.get(t).copied().flatten())
    }

    /// The animation path the catalog names for `role`.
    pub fn path(role: &str) -> &'static str {
        format().paths.get(role).map_or("", String::as_str)
    }

    fn component_value(c: Component, b: &[u8]) -> Option<f64> {
        let raw = b.get(..c.bytes)?;
        Some(if c.float {
            f64::from(f32::from_le_bytes(raw.try_into().ok()?))
        } else if c.bytes == size_of::<u8>() {
            if c.signed {
                f64::from(i8::from_le_bytes(raw.try_into().ok()?))
            } else {
                f64::from(raw[0])
            }
        } else if c.bytes == size_of::<u16>() {
            if c.signed {
                f64::from(i16::from_le_bytes(raw.try_into().ok()?))
            } else {
                f64::from(u16::from_le_bytes(raw.try_into().ok()?))
            }
        } else if c.signed {
            f64::from(i32::from_le_bytes(raw.try_into().ok()?))
        } else {
            f64::from(u32::from_le_bytes(raw.try_into().ok()?))
        })
    }

    /// Reads `count` tightly packed or strided elements of `width` components from a view.
    fn read_view(
        &self,
        view: usize,
        offset: usize,
        stride: Option<usize>,
        c: Component,
        width: usize,
        count: usize,
    ) -> Option<Vec<f64>> {
        let v = self.views.get(view)?;
        let data = self
            .buffers
            .get(v.buffer)?
            .get(v.offset..v.offset + v.length)?;
        let elem = c.bytes.checked_mul(width)?;
        let step = stride.unwrap_or(elem);
        let mut out = Vec::with_capacity(count.checked_mul(width)?);
        for i in 0..count {
            let base = offset.checked_add(i.checked_mul(step)?)?;
            let bytes = data.get(base..base.checked_add(elem)?)?;
            for j in 0..width {
                out.push(Self::component_value(c, &bytes[j * c.bytes..])?);
            }
        }
        Some(out)
    }

    /// Every component of accessor `acc`, as stored, sparse substitutions applied.
    fn raw(&self, acc: usize) -> Option<(Vec<f64>, &Accessor)> {
        let a = self.accessors.get(acc)?;
        let mut out = match a.view {
            Some(v) => self.read_view(
                v,
                a.offset,
                self.views.get(v)?.stride,
                a.component,
                a.width,
                a.count,
            )?,
            None => vec![0.0; a.count.checked_mul(a.width)?],
        };
        if let Some(sp) = &a.sparse {
            let idx = self.read_view(
                sp.indices_view,
                sp.indices_offset,
                None,
                sp.indices_component,
                1,
                sp.count,
            )?;
            let vals = self.read_view(
                sp.values_view,
                sp.values_offset,
                None,
                a.component,
                a.width,
                sp.count,
            )?;
            for (k, &target) in idx.iter().enumerate() {
                let t = target as usize;
                let dst = out.get_mut(t * a.width..(t + 1) * a.width)?;
                dst.copy_from_slice(vals.get(k * a.width..(k + 1) * a.width)?);
            }
        }
        Some((out, a))
    }

    /// The first accessor whose elements do not fit its buffer view, if any.
    pub fn unreadable_accessor(&self) -> Option<usize> {
        (0..self.accessors.len()).find(|&i| self.raw(i).is_none())
    }

    /// Accessor `acc` as floats in elements of `N` components.
    pub fn read_f32<const N: usize>(&self, acc: usize, norm: Norm) -> Option<Vec<[f32; N]>> {
        let (raw, a) = self.raw(acc)?;
        if a.width != N {
            return None;
        }
        let c = a.component;
        let scale = !c.float && (norm == Norm::Always || a.normalized);
        Some(
            raw.chunks_exact(N)
                .map(|e| {
                    let mut o = [0.0_f32; N];
                    for (d, &x) in o.iter_mut().zip(e) {
                        *d = if scale {
                            let v = (x as f32) * (c.max as f32).recip();
                            if c.signed {
                                v.max(-1.0)
                            } else {
                                v
                            }
                        } else {
                            x as f32
                        };
                    }
                    o
                })
                .collect(),
        )
    }

    /// Accessor `acc` as unsigned integers (indices, joints), every component flat.
    pub fn read_u32(&self, acc: usize) -> Option<(Vec<u32>, usize)> {
        let (raw, a) = self.raw(acc)?;
        if a.component.float || a.component.signed {
            return None;
        }
        Some((raw.into_iter().map(|x| x as u32).collect(), a.width))
    }

    /// Vertex colors of accessor `acc` as RGBA floats (an RGB accessor gets alpha one).
    pub fn read_rgba(&self, acc: usize) -> Option<Vec<[f32; DIM_HOMOGENEOUS]>> {
        if let Some(rgba) = self.read_f32::<DIM_HOMOGENEOUS>(acc, Norm::Always) {
            return Some(rgba);
        }
        self.read_f32::<DIM_SPATIAL>(acc, Norm::Always)
            .map(|rgb| rgb.into_iter().map(|[r, g, b]| [r, g, b, 1.0]).collect())
    }
}

#[cfg(test)]
#[path = "../tests/unit/gltf_read.rs"]
mod tests;
