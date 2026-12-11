//! Writes a glTF 2.0 binary (.glb): a JSON chunk and one binary chunk holding every accessor and image.

use serde_json::{Map, Value, json};

const FLOAT: u32 = 5126;
const UNSIGNED_BYTE: u32 = 5121;
const UNSIGNED_SHORT: u32 = 5123;
const UNSIGNED_INT: u32 = 5125;
const ARRAY_BUFFER: u32 = 34962;
const ELEMENT_ARRAY_BUFFER: u32 = 34963;

/// One primitive's vertices, already in glTF axes, and its triangles (counter-clockwise from the front).
#[derive(Debug, Default, Clone)]
pub(super) struct Primitive {
    pub positions: Vec<[f32; 3]>,
    pub normals: Option<Vec<[f32; 3]>>,
    pub uvs: Option<Vec<[f32; 2]>>,
    pub joints: Option<Vec<[u8; 4]>>,
    pub weights: Option<Vec<[f32; 4]>>,
    pub indices: Vec<u32>,
    pub material: usize,
}

#[derive(Default)]
pub(super) struct Builder {
    nodes: Vec<Value>,
    roots: Vec<usize>,
    meshes: Vec<Value>,
    materials: Vec<Value>,
    textures: Vec<Value>,
    images: Vec<Value>,
    accessors: Vec<Value>,
    views: Vec<Value>,
    skins: Vec<Value>,
    bin: Vec<u8>,
}

impl Builder {
    fn view(&mut self, bytes: &[u8], target: Option<u32>) -> usize {
        while !self.bin.len().is_multiple_of(4) {
            self.bin.push(0);
        }
        let mut view = json!({ "buffer": 0, "byteOffset": self.bin.len(), "byteLength": bytes.len() });
        if let Some(target) = target {
            view["target"] = json!(target);
        }
        self.bin.extend_from_slice(bytes);
        self.views.push(view);
        self.views.len() - 1
    }

    fn floats<const N: usize>(&mut self, rows: &[[f32; N]], kind: &str, bounds: bool) -> usize {
        let bytes: Vec<u8> = rows.iter().flatten().flat_map(|v| v.to_le_bytes()).collect();
        let view = self.view(&bytes, Some(ARRAY_BUFFER));
        let mut a = json!({ "bufferView": view, "componentType": FLOAT, "count": rows.len(), "type": kind });
        if bounds && !rows.is_empty() {
            let min: [f32; N] = std::array::from_fn(|k| rows.iter().map(|r| r[k]).fold(f32::MAX, f32::min));
            let max: [f32; N] = std::array::from_fn(|k| rows.iter().map(|r| r[k]).fold(f32::MIN, f32::max));
            a["min"] = json!(min.to_vec());
            a["max"] = json!(max.to_vec());
        }
        self.accessors.push(a);
        self.accessors.len() - 1
    }

    fn bytes4(&mut self, rows: &[[u8; 4]]) -> usize {
        let bytes: Vec<u8> = rows.iter().flatten().copied().collect();
        let view = self.view(&bytes, Some(ARRAY_BUFFER));
        self.accessors
            .push(json!({ "bufferView": view, "componentType": UNSIGNED_BYTE, "count": rows.len(), "type": "VEC4" }));
        self.accessors.len() - 1
    }

    fn indices(&mut self, indices: &[u32]) -> usize {
        let short = indices.iter().all(|&i| i <= u32::from(u16::MAX));
        let bytes: Vec<u8> = if short {
            indices.iter().flat_map(|&i| (i as u16).to_le_bytes()).collect()
        } else {
            indices.iter().flat_map(|i| i.to_le_bytes()).collect()
        };
        let view = self.view(&bytes, Some(ELEMENT_ARRAY_BUFFER));
        let component = if short { UNSIGNED_SHORT } else { UNSIGNED_INT };
        self.accessors
            .push(json!({ "bufferView": view, "componentType": component, "count": indices.len(), "type": "SCALAR" }));
        self.accessors.len() - 1
    }

    /// Adds a PNG image and a texture of it; returns the texture.
    pub(super) fn texture(&mut self, name: &str, png: &[u8]) -> usize {
        let view = self.view(png, None);
        self.images
            .push(json!({ "name": name, "bufferView": view, "mimeType": "image/png" }));
        self.textures.push(json!({ "source": self.images.len() - 1 }));
        self.textures.len() - 1
    }

    /// Adds a material as glTF JSON; returns it.
    pub(super) fn material(&mut self, material: Value) -> usize {
        self.materials.push(material);
        self.materials.len() - 1
    }

    /// Adds a mesh of `primitives`; returns it.
    pub(super) fn mesh(&mut self, name: &str, primitives: &[Primitive]) -> usize {
        let mut list = Vec::with_capacity(primitives.len());
        for p in primitives {
            let mut attributes = Map::new();
            attributes.insert("POSITION".into(), json!(self.floats(&p.positions, "VEC3", true)));
            if let Some(n) = &p.normals {
                attributes.insert("NORMAL".into(), json!(self.floats(n, "VEC3", false)));
            }
            if let Some(uv) = &p.uvs {
                attributes.insert("TEXCOORD_0".into(), json!(self.floats(uv, "VEC2", false)));
            }
            if let Some(j) = &p.joints {
                attributes.insert("JOINTS_0".into(), json!(self.bytes4(j)));
            }
            if let Some(w) = &p.weights {
                attributes.insert("WEIGHTS_0".into(), json!(self.floats(w, "VEC4", false)));
            }
            let indices = self.indices(&p.indices);
            list.push(json!({ "attributes": attributes, "indices": indices, "material": p.material }));
        }
        self.meshes.push(json!({ "name": name, "primitives": list }));
        self.meshes.len() - 1
    }

    /// Adds a node with a column-major `matrix` (identity left out) under `parent`, or as a root; returns it.
    pub(super) fn node(&mut self, name: &str, matrix: &[f32; 16], parent: Option<usize>) -> usize {
        let mut node = json!({ "name": name });
        if *matrix != super::IDENTITY {
            node["matrix"] = json!(matrix);
        }
        self.nodes.push(node);
        let i = self.nodes.len() - 1;
        match parent {
            Some(p) => {
                let children = self.nodes[p]
                    .as_object_mut()
                    .expect("a node")
                    .entry("children")
                    .or_insert_with(|| json!([]));
                children.as_array_mut().expect("a list").push(json!(i));
            }
            None => self.roots.push(i),
        }
        i
    }

    pub(super) fn set_mesh(&mut self, node: usize, mesh: usize, skin: Option<usize>) {
        self.nodes[node]["mesh"] = json!(mesh);
        if let Some(skin) = skin {
            self.nodes[node]["skin"] = json!(skin);
        }
    }

    /// Adds a skin of the `joints` nodes with their inverse bind matrices; returns it.
    pub(super) fn skin(&mut self, joints: &[usize], inverse_binds: &[[f32; 16]]) -> usize {
        let ibm = self.floats(inverse_binds, "MAT4", false);
        self.skins.push(json!({ "joints": joints, "inverseBindMatrices": ibm }));
        self.skins.len() - 1
    }

    /// How many materials and images the glb has.
    pub(super) fn counts(&self) -> (usize, usize) {
        (self.materials.len(), self.images.len())
    }

    /// The glb file.
    pub(super) fn finish(mut self) -> Vec<u8> {
        while !self.bin.len().is_multiple_of(4) {
            self.bin.push(0);
        }
        let mut root = json!({
            "asset": { "version": "2.0", "generator": "darqlinemp-server import-model" },
            "scene": 0,
            "scenes": [{ "nodes": self.roots }],
            "nodes": self.nodes,
            "buffers": [{ "byteLength": self.bin.len() }],
            "bufferViews": self.views,
            "accessors": self.accessors,
        });
        for (key, list) in [
            ("meshes", self.meshes),
            ("materials", self.materials),
            ("textures", self.textures),
            ("images", self.images),
            ("skins", self.skins),
        ] {
            if !list.is_empty() {
                root[key] = Value::Array(list);
            }
        }
        let mut text = serde_json::to_vec(&root).expect("JSON of plain values");
        while !text.len().is_multiple_of(4) {
            text.push(b' ');
        }
        let total = 12 + 8 + text.len() + 8 + self.bin.len();
        let mut out = Vec::with_capacity(total);
        out.extend_from_slice(b"glTF");
        out.extend_from_slice(&2u32.to_le_bytes());
        out.extend_from_slice(&(total as u32).to_le_bytes());
        out.extend_from_slice(&(text.len() as u32).to_le_bytes());
        out.extend_from_slice(b"JSON");
        out.extend_from_slice(&text);
        out.extend_from_slice(&(self.bin.len() as u32).to_le_bytes());
        out.extend_from_slice(b"BIN\0");
        out.extend_from_slice(&self.bin);
        out
    }
}
