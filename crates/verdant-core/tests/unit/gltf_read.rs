//! Verdant glTF 2.0 reader against the `gltf` crate oracle (`tests/unit/gltf_read.rs`, `VE-92`).

use super::*;
use crate::gltf_io::{export_hd_scene_to_glb, export_skinned_character_to_glb};
use crate::standards::CatalogBundleRegistry;
use serde_json::json;

/// Packs `json` and `bin` into a GLB container.
fn glb(json: &Value, bin: &[u8]) -> Vec<u8> {
    let mut j = serde_json::to_vec(json).unwrap();
    while !j.len().is_multiple_of(4) {
        j.push(b' ');
    }
    let mut b = bin.to_vec();
    while !b.len().is_multiple_of(4) {
        b.push(0);
    }
    let total = 12 + 8 + j.len() + if b.is_empty() { 0 } else { 8 + b.len() };
    let mut out = Vec::new();
    out.extend_from_slice(b"glTF");
    out.extend_from_slice(&2u32.to_le_bytes());
    out.extend_from_slice(&(total as u32).to_le_bytes());
    out.extend_from_slice(&(j.len() as u32).to_le_bytes());
    out.extend_from_slice(b"JSON");
    out.extend_from_slice(&j);
    if !b.is_empty() {
        out.extend_from_slice(&(b.len() as u32).to_le_bytes());
        out.extend_from_slice(b"BIN\0");
        out.extend_from_slice(&b);
    }
    out
}

/// Every primitive attribute and index list read by this reader equals the `gltf` crate's.
fn agrees_with_gltf_crate(bytes: &[u8]) -> usize {
    let doc = Document::parse(bytes, None).expect("Verdant reads it");
    let (gdoc, gbufs, _) = gltf::import_slice(bytes).expect("gltf crate reads it");
    assert_eq!(doc.meshes.len(), gdoc.meshes().count());
    assert_eq!(doc.nodes.len(), gdoc.nodes().count());
    assert_eq!(doc.materials.len(), gdoc.materials().count());
    let mut checked = 0;
    for (mesh, gmesh) in doc.meshes.iter().zip(gdoc.meshes()) {
        assert_eq!(mesh.name.as_deref(), gmesh.name());
        for (prim, gprim) in mesh.primitives.iter().zip(gmesh.primitives()) {
            let r = gprim.reader(|b| gbufs.get(b.index()).map(|d| d.0.as_slice()));
            let at = |s: &str| prim.attributes.get(s).copied();
            let pos = at("POSITION").and_then(|a| doc.read_f32::<3>(a, Norm::Declared));
            assert_eq!(pos, r.read_positions().map(|i| i.collect::<Vec<_>>()));
            let nrm = at("NORMAL").and_then(|a| doc.read_f32::<3>(a, Norm::Declared));
            assert_eq!(nrm, r.read_normals().map(|i| i.collect::<Vec<_>>()));
            let uv = at("TEXCOORD_0").and_then(|a| doc.read_f32::<2>(a, Norm::Always));
            assert_eq!(
                uv,
                r.read_tex_coords(0)
                    .map(|i| i.into_f32().collect::<Vec<_>>())
            );
            let col = at("COLOR_0").and_then(|a| doc.read_rgba(a));
            assert_eq!(
                col,
                r.read_colors(0)
                    .map(|i| i.into_rgba_f32().collect::<Vec<_>>())
            );
            let w = at("WEIGHTS_0").and_then(|a| doc.read_f32::<4>(a, Norm::Always));
            assert_eq!(
                w,
                r.read_weights(0).map(|i| i.into_f32().collect::<Vec<_>>())
            );
            let j = at("JOINTS_0").and_then(|a| doc.read_u32(a)).map(|(v, _)| {
                v.chunks_exact(4)
                    .map(|c| [c[0] as u16, c[1] as u16, c[2] as u16, c[3] as u16])
                    .collect::<Vec<_>>()
            });
            assert_eq!(
                j,
                r.read_joints(0).map(|i| i.into_u16().collect::<Vec<_>>())
            );
            let ind = prim.indices.and_then(|a| doc.read_u32(a)).map(|(v, _)| v);
            assert_eq!(
                ind,
                r.read_indices().map(|i| i.into_u32().collect::<Vec<_>>())
            );
            let gm = gprim.material();
            let m = doc.material_of(prim);
            assert_eq!(
                m.base_color_factor,
                gm.pbr_metallic_roughness().base_color_factor()
            );
            assert_eq!(
                m.metallic_factor,
                gm.pbr_metallic_roughness().metallic_factor()
            );
            assert_eq!(
                m.roughness_factor,
                gm.pbr_metallic_roughness().roughness_factor()
            );
            assert_eq!(m.emissive_factor, gm.emissive_factor());
            assert_eq!(prim.material, gm.index());
            checked += 1;
        }
    }
    for (node, gnode) in doc.nodes.iter().zip(gdoc.nodes()) {
        let (t, r, s) = gnode.transform().decomposed();
        assert_eq!((node.translation, node.rotation, node.scale), (t, r, s));
        assert_eq!(node.mesh, gnode.mesh().map(|m| m.index()));
        let gc: Vec<usize> = gnode.children().map(|c| c.index()).collect();
        assert_eq!(node.children, gc);
    }
    for (skin, gskin) in doc.skins.iter().zip(gdoc.skins()) {
        let gj: Vec<usize> = gskin.joints().map(|n| n.index()).collect();
        assert_eq!(skin, &gj);
    }
    checked
}

#[test]
fn exported_domain_scenes_and_a_skinned_character_read_as_the_gltf_crate_reads_them() {
    let registry = CatalogBundleRegistry::embedded().expect("embedded catalogs");
    let mut prims = 0;
    for slug in ["sunspire-regatta", "meridian-observatory"] {
        let pack = registry
            .instantiate_domain_pack(slug, Some(2))
            .expect("pack");
        let scene =
            export_hd_scene_to_glb(&pack.sector.scene, &pack.sector.meshes, &pack.hd_materials)
                .expect("scene glb");
        prims += agrees_with_gltf_crate(&scene);
        let skinned = export_skinned_character_to_glb(&pack.characters[0], &pack.hd_materials[0])
            .expect("skinned glb");
        prims += agrees_with_gltf_crate(&skinned);
    }
    assert!(prims >= 16);
}

/// Interleaved stride, normalized byte UVs and colors, a sparse accessor, byte joints,
/// short indices, a matrix node and an accessor with no buffer view.
fn crafted() -> Vec<u8> {
    let mut bin = Vec::new();
    // view 0: interleaved POSITION (f32x3) + TEXCOORD_0 (u8x2 normalized, padded to 4) = 16 B.
    let verts: [([f32; 3], [u8; 2]); 3] = [
        ([0.0, 0.0, 0.0], [0, 255]),
        ([1.0, 0.0, 0.0], [255, 0]),
        ([0.0, 1.0, 0.0], [128, 64]),
    ];
    for (p, uv) in verts {
        for c in p {
            bin.extend_from_slice(&c.to_le_bytes());
        }
        bin.extend_from_slice(&uv);
        bin.extend_from_slice(&[0, 0]);
    }
    let v1 = bin.len();
    // view 1: u16 indices.
    for i in [0u16, 1, 2] {
        bin.extend_from_slice(&i.to_le_bytes());
    }
    bin.extend_from_slice(&[0, 0]);
    let v2 = bin.len();
    // view 2: COLOR_0 u16x3 normalized.
    for c in [[65535u16, 0, 0], [0, 65535, 0], [0, 0, 32768]] {
        for x in c {
            bin.extend_from_slice(&x.to_le_bytes());
        }
    }
    bin.extend_from_slice(&[0, 0]);
    let v3 = bin.len();
    // view 3: JOINTS_0 u8x4; view 4: WEIGHTS_0 u8x4 normalized.
    bin.extend_from_slice(&[0, 1, 0, 0, 1, 0, 0, 0, 1, 1, 0, 0]);
    let v4 = bin.len();
    bin.extend_from_slice(&[255, 0, 0, 0, 128, 127, 0, 0, 0, 255, 0, 0]);
    let v5 = bin.len();
    // view 5: sparse indices (u8) [2]; view 6: sparse values f32x3.
    bin.extend_from_slice(&[2, 0, 0, 0]);
    let v6 = bin.len();
    for c in [0.5f32, 0.25, -1.0] {
        bin.extend_from_slice(&c.to_le_bytes());
    }
    let end = bin.len();
    let json = json!({
        "asset": {"version": "2.0"},
        "buffers": [{"byteLength": end}],
        "bufferViews": [
            {"buffer": 0, "byteOffset": 0, "byteLength": v1, "byteStride": 16},
            {"buffer": 0, "byteOffset": v1, "byteLength": v2 - v1},
            {"buffer": 0, "byteOffset": v2, "byteLength": v3 - v2},
            {"buffer": 0, "byteOffset": v3, "byteLength": v4 - v3},
            {"buffer": 0, "byteOffset": v4, "byteLength": v5 - v4},
            {"buffer": 0, "byteOffset": v5, "byteLength": v6 - v5},
            {"buffer": 0, "byteOffset": v6, "byteLength": end - v6}
        ],
        "accessors": [
            {"bufferView": 0, "componentType": 5126, "count": 3, "type": "VEC3",
             "min": [0.0, 0.0, 0.0], "max": [1.0, 1.0, 0.0]},
            {"bufferView": 0, "byteOffset": 12, "componentType": 5121, "normalized": true,
             "count": 3, "type": "VEC2"},
            {"bufferView": 1, "componentType": 5123, "count": 3, "type": "SCALAR"},
            {"bufferView": 2, "componentType": 5123, "normalized": true, "count": 3, "type": "VEC3"},
            {"bufferView": 3, "componentType": 5121, "count": 3, "type": "VEC4"},
            {"bufferView": 4, "componentType": 5121, "normalized": true, "count": 3, "type": "VEC4"},
            {"componentType": 5126, "count": 3, "type": "VEC3",
             "sparse": {"count": 1, "indices": {"bufferView": 5, "componentType": 5121},
                        "values": {"bufferView": 6}}}
        ],
        "meshes": [{"name": "Crafted", "primitives": [{
            "attributes": {"POSITION": 0, "TEXCOORD_0": 1, "COLOR_0": 3, "JOINTS_0": 4,
                           "WEIGHTS_0": 5, "NORMAL": 6},
            "indices": 2}]}],
        "nodes": [
            {"name": "Root", "children": [1],
             "matrix": [0.0, 1.0, 0.0, 0.0, -1.0, 0.0, 0.0, 0.0, 0.0, 0.0, 2.0, 0.0, 3.0, 4.0, 5.0, 1.0]},
            {"mesh": 0, "skin": 0, "extras": {"role": "ArticulatedRig"}}
        ],
        "skins": [{"joints": [0, 1]}],
        "scenes": [{"nodes": [0]}],
        "scene": 0
    });
    glb(&json, &bin)
}

#[test]
fn strides_normalization_sparse_and_matrices_read_as_the_gltf_crate_reads_them() {
    let bytes = crafted();
    assert_eq!(agrees_with_gltf_crate(&bytes), 1);
    let doc = Document::parse(&bytes, None).unwrap();
    let normals = doc.read_f32::<3>(6, Norm::Declared).unwrap();
    assert_eq!(normals, vec![[0.0; 3], [0.0; 3], [0.5, 0.25, -1.0]]);
    assert_eq!(doc.unreadable_accessor(), None);
}

#[test]
fn malformed_payloads_are_refused() {
    let good = crafted();
    let mut v3 = good.clone();
    v3[4] = 3;
    assert!(Document::parse(&v3, None).is_err(), "GLB version 3");
    let mut short = good.clone();
    short[8..12].copy_from_slice(&(good.len() as u32 + 4).to_le_bytes());
    assert!(
        Document::parse(&short, None).is_err(),
        "declared length past the payload"
    );

    let base = json!({"asset": {"version": "2.0"}, "buffers": [{"byteLength": 4}],
        "bufferViews": [{"buffer": 0, "byteLength": 4}]});
    let with = |k: &str, v: Value| {
        let mut j = base.clone();
        j[k] = v;
        glb(&j, &[0, 0, 0, 0])
    };
    let bad_index = with(
        "meshes",
        json!([{"primitives": [{"attributes": {"POSITION": 9}}]}]),
    );
    assert!(
        Document::parse(&bad_index, None).is_err(),
        "attribute index out of range"
    );
    let bad_type = with(
        "accessors",
        json!([{"bufferView": 0, "componentType": 5124, "count": 1, "type": "SCALAR"}]),
    );
    assert!(
        Document::parse(&bad_type, None).is_err(),
        "5124 is not a glTF 2.0 component type"
    );
    let overrun = with(
        "accessors",
        json!([{"bufferView": 0, "componentType": 5126, "count": 2, "type": "SCALAR"}]),
    );
    let doc = Document::parse(&overrun, None).unwrap();
    assert_eq!(doc.unreadable_accessor(), Some(0), "accessor past its view");
    assert!(crate::gltf_io::validate_glb_bytes(&overrun).is_err());
    let no_asset = glb(&json!({"buffers": []}), &[]);
    assert!(
        Document::parse(&no_asset, None).is_err(),
        "asset.version is required"
    );
    let uri = glb(
        &json!({"asset": {"version": "2.0"}, "buffers": [{"byteLength": 4, "uri": "x.bin"}]}),
        &[],
    );
    assert!(
        Document::parse(&uri, None).is_err(),
        "external buffers need a resolver"
    );
}

#[test]
fn catalog_codes_are_the_specification_codes() {
    assert_eq!(component_code("FLOAT"), 5126);
    assert_eq!(component_code("UNSIGNED_SHORT"), 5123);
    assert_eq!(component_code("UNSIGNED_INT"), 5125);
    assert_eq!(target_code("ARRAY_BUFFER"), 34962);
    assert_eq!(target_code("ELEMENT_ARRAY_BUFFER"), 34963);
    assert_eq!(mode_code("TRIANGLES"), 4);
    assert_eq!(semantic("texcoord", Some(0)), "TEXCOORD_0");
    assert_eq!(Document::path("rotation"), "rotation");
}
