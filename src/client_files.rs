//! The client part of a resource: files its views load, announced to every client by SHA-256 and served over HTTP from a
//! snapshot taken at the resource's start, so the bytes served are the bytes announced. See docs/protocol/resources.md
//! §ResourceFiles.

use std::collections::HashMap;
use std::path::Path;
use std::sync::{Arc, RwLock};

use sha2::{Digest, Sha256};

use crate::protocol::{
    CLIENT_FILE_HASH_LEN, CLIENT_PATH_LEN, MAX_CLIENT_FILES, MAX_CLIENT_RESOURCE_SIZE, TEXTURE_SCREEN,
    client_file_mime, client_file_size_limit, client_path_str_ok, put_client_file_entry, resource_name_str_ok,
};
use crate::resource::files;

/// One client file as announced and served.
#[derive(Debug)]
pub struct ClientFile {
    pub path: String,
    pub sha256: [u8; CLIENT_FILE_HASH_LEN],
    pub mime: &'static str,
    pub bytes: Arc<[u8]>,
}

/// The client files of one run of a resource; another run is another `generation`.
#[derive(Debug)]
pub struct ClientResource {
    pub name: String,
    pub generation: u32,
    pub files: Vec<ClientFile>,
    /// The entries of `files` in order, as clients fetch them from `MANIFEST_PATH`, and their SHA-256.
    pub manifest: Arc<[u8]>,
    pub manifest_sha256: [u8; CLIENT_FILE_HASH_LEN],
    /// The run's object models (ADR 0074), each with its model file among `files`.
    pub models: Vec<ClientModel>,
    /// The textures of the game's models the run retextures (ADR 0082), each with its image among `files`.
    pub textures: Vec<ClientTexture>,
    /// The run's clothing items (ADR 0086), each with its mesh file among `files`.
    pub clothes: Vec<ClientClothing>,
    /// The run's images of entity textures (ADR 0087), each a file among `files`.
    pub images: Vec<ClientImage>,
    /// The run's animation blocks (ADR 0088), each a file among `files`.
    pub animations: Vec<ClientAnimationBlock>,
    /// The run's screens (ADR 0108), each with its page among `files`.
    pub screens: Vec<ClientScreen>,
    /// The run's effects (ADR 0107).
    pub effects: Vec<ClientEffect>,
    /// The run's HUD page (ADR 0123), a page among `files`.
    pub hud: Option<ClientHud>,
    /// How many of `files`, from the first, the resource lists under `[client].files`; the compiled ones follow.
    pub declared_files: usize,
}

/// Where a run serves its manifest: no client file can have this path, which has no extension.
pub const MANIFEST_PATH: &str = "manifest";

/// A model of a resource run: the game's object model it behaves as, its model file and how far it reaches.
#[derive(Debug, Clone)]
pub struct ClientModel {
    pub name: String,
    pub base: u16,
    /// Index of the model file in `files`.
    pub file: u16,
    pub reach: f32,
    /// An object model with a broken look or pieces (ADR 0083), which the gamemode may break.
    pub breakable: bool,
    /// An object model with hours of the day (ADR 0083).
    pub timed: bool,
    /// The game model it replaces (ADR 0081); None for none.
    pub replaces: Option<u16>,
    /// The replacement is shown only to the players a script chooses (ADR 0081).
    pub chosen: bool,
    /// A vehicle model's own tuning; None for other models.
    pub(crate) tuning: Option<crate::vehicle_tuning::ModelTuning>,
    /// The glb name of each material slot (ADR 0087); None for an unnamed one.
    pub material_names: Vec<Option<String>>,
    /// The SHA-256 of each image file its model file names (ADR 0074).
    pub images: Vec<[u8; CLIENT_FILE_HASH_LEN]>,
}

/// A texture of a game model a resource run retextures: the game model, the texture's name and its image.
#[derive(Debug, Clone)]
pub struct ClientTexture {
    pub name: String,
    /// 0 for every model of the game (ADR 0107).
    pub model: u16,
    /// A name or a pattern (ADR 0107).
    pub texture: String,
    pub source: TextureSource,
    /// The texture is shown only to the players a script chooses (ADR 0081).
    pub chosen: bool,
}

/// What a texture of a game model draws.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TextureSource {
    /// Index of the image in `files`.
    File(u16),
    /// Index of the screen in `screens` (ADR 0108).
    Screen(u8),
}

impl TextureSource {
    /// The `file` of a `ResourceTextures` entry.
    pub fn wire(self) -> u16 {
        match self {
            TextureSource::File(file) => file,
            TextureSource::Screen(index) => TEXTURE_SCREEN | u16::from(index),
        }
    }
}

/// The HUD page of a resource run (ADR 0123): its page among the run's files, and whether it draws the chat in place of
/// the client's.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClientHud {
    pub page: String,
    pub chat: bool,
}

/// A screen of a resource run (ADR 0108): its page among the run's files, none for a camera, and its size in pixels.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClientScreen {
    pub name: String,
    pub page: Option<String>,
    pub width: u16,
    pub height: u16,
}

/// An effect of a resource run (ADR 0107): the properties it declares, their first values, and the texture of a game
/// model that draws it.
#[derive(Debug, Clone, PartialEq)]
pub struct ClientEffect {
    pub name: String,
    pub properties: u8,
    pub values: crate::protocol::EffectValues,
    /// The game model, 0 for every model of the game, and its texture name or pattern that draw the effect on every
    /// entity of the model (ADR 0107); None for an effect only scripts put on entities.
    pub target: Option<(u16, String)>,
    /// The effect on the game model is shown only to the players a script chooses (ADR 0081).
    pub chosen: bool,
    pub overlay: Option<ClientOverlay>,
}

/// The overlay of an effect (ADR 0107): image `image` of the run's images over the rectangle `rect` of the texture, the
/// texture times `tint` around it.
#[derive(Debug, Clone, PartialEq)]
pub struct ClientOverlay {
    pub image: String,
    pub rect: [f32; 4],
    pub tint: [f32; 3],
}

/// The game models a texture or an effect of a resource draws on, for messages: `model` 0 is every model of the game.
pub fn game_models_named(model: u16) -> String {
    if model == 0 {
        "every game model".to_string()
    } else {
        format!("game model {model}")
    }
}

/// An image of entity textures of a resource run (ADR 0087).
#[derive(Debug, Clone)]
pub struct ClientImage {
    pub name: String,
    /// Index of the image in `files`.
    pub file: u16,
}

/// An animation block of a resource run (ADR 0088): its file and the names of its clips in the file's order.
#[derive(Debug, Clone)]
pub struct ClientAnimationBlock {
    pub name: String,
    /// Index of the block's IFP file in `files`.
    pub file: u16,
    pub clips: Vec<String>,
}

/// A clothing item of a resource run: its slot and its mesh file, a ped model file.
#[derive(Debug, Clone)]
pub struct ClientClothing {
    pub name: String,
    pub slot: u8,
    /// Index of the mesh file in `files`.
    pub file: u16,
    /// The SHA-256 of each image file its mesh names.
    pub images: Vec<[u8; CLIENT_FILE_HASH_LEN]>,
}

/// What a resource declares besides its client files, compiled: its models, the textures of game models it retextures,
/// its clothing items, its images of entity textures and the image files all of them name (ADR 0074).
#[derive(Default)]
pub(crate) struct DeclaredParts {
    pub models: Vec<crate::resource_models::DeclaredModel>,
    pub textures: Vec<crate::resource_models::DeclaredTexture>,
    pub clothes: Vec<crate::resource_models::DeclaredClothing>,
    pub images: Vec<crate::resource_models::DeclaredImage>,
    pub animations: Vec<crate::resource_animations::DeclaredBlock>,
    pub image_files: Vec<crate::resource_models::images::ImageFile>,
    pub screens: Vec<ClientScreen>,
    pub effects: Vec<ClientEffect>,
    pub hud: Option<ClientHud>,
}

/// Where a run serves the mesh of its clothing item `name`.
pub(crate) fn clothing_file_path(name: &str) -> String {
    format!("_clothes/{name}.model")
}

/// Where a run serves its compiled model `name`; a client file of the resource at that path refuses the start.
pub(crate) fn model_file_path(name: &str) -> String {
    format!("_models/{name}.model")
}

/// Where a run serves the image file of SHA-256 `sha256` (ADR 0074): one path for every use of the same file.
pub(crate) fn image_file_path(sha256: &[u8; CLIENT_FILE_HASH_LEN]) -> String {
    let hex: String = sha256.iter().map(|b| format!("{b:02x}")).collect();
    format!("_images/{hex}.image")
}

/// Where a run serves its animation block `name`.
pub(crate) fn animation_file_path(name: &str) -> String {
    format!("_animations/{name}.ifp")
}

impl ClientResource {
    /// Validates the declared set and hashes it. Every limit is checked before anything is announced.
    pub fn from_files(name: &str, generation: u32, files: Vec<(String, Vec<u8>)>) -> Result<Self, String> {
        if files.is_empty() {
            return Err(format!("[client].files takes 1..{MAX_CLIENT_FILES} files"));
        }
        Self::hashed(name, generation, files)
    }

    // `from_files` with no file at all allowed: a run whose client part is screens of cameras or effects alone has none.
    fn hashed(name: &str, generation: u32, files: Vec<(String, Vec<u8>)>) -> Result<Self, String> {
        if !resource_name_str_ok(name) {
            return Err(format!(
                "a resource with client files needs a name of [a-z0-9_-], 1..31 bytes, not '{name}'"
            ));
        }
        if files.len() > MAX_CLIENT_FILES {
            return Err(format!("[client].files takes 1..{MAX_CLIENT_FILES} files"));
        }
        let mut total: u64 = 0;
        let mut out: Vec<ClientFile> = Vec::with_capacity(files.len());
        for (path, bytes) in files {
            if !client_path_str_ok(&path) {
                return Err(bad_path(&path));
            }
            if out.iter().any(|f| f.path == path) {
                return Err(format!("client file '{path}' is listed more than once"));
            }
            let limit = client_file_size_limit(&path);
            if bytes.len() > limit as usize {
                return Err(format!("client file '{path}' is over {limit} bytes"));
            }
            total += bytes.len() as u64;
            if total > MAX_CLIENT_RESOURCE_SIZE {
                return Err(too_large(&path));
            }
            let mime = client_file_mime(&path).expect("checked by client_path_str_ok");
            out.push(ClientFile {
                sha256: Sha256::digest(&bytes).into(),
                path,
                mime,
                bytes: bytes.into(),
            });
        }
        let mut manifest = Vec::new();
        for f in &out {
            put_client_file_entry(&mut manifest, &f.path, f.bytes.len() as u32, &f.sha256);
        }
        Ok(Self {
            name: name.to_string(),
            generation,
            declared_files: out.len(),
            files: out,
            manifest_sha256: Sha256::digest(&manifest).into(),
            manifest: manifest.into(),
            models: Vec::new(),
            textures: Vec::new(),
            clothes: Vec::new(),
            images: Vec::new(),
            animations: Vec::new(),
            screens: Vec::new(),
            effects: Vec::new(),
            hud: None,
        })
    }

    /// The set of `from_files` plus the compiled models and textures with the image files they name.
    #[cfg(test)]
    pub(crate) fn with_models(
        name: &str,
        generation: u32,
        files: Vec<(String, Vec<u8>)>,
        models: Vec<crate::resource_models::DeclaredModel>,
        textures: Vec<crate::resource_models::DeclaredTexture>,
        image_files: Vec<crate::resource_models::images::ImageFile>,
    ) -> Result<Self, String> {
        let parts = DeclaredParts {
            models,
            textures,
            image_files,
            ..DeclaredParts::default()
        };
        Self::with_parts(name, generation, files, parts)
    }

    /// The set of `from_files` plus every declared part: each image file is added under `image_file_path`, each
    /// model's file under `model_file_path` and each clothing item's mesh under `clothing_file_path`; a texture and an
    /// image of entity textures name their image file, a texture of a screen its screen. A screen's page must be one of
    /// the files the resource lists.
    pub(crate) fn with_parts(
        name: &str,
        generation: u32,
        mut files: Vec<(String, Vec<u8>)>,
        parts: DeclaredParts,
    ) -> Result<Self, String> {
        let declared_files = files.len();
        let DeclaredParts {
            models,
            textures,
            clothes,
            images,
            animations,
            image_files,
            screens,
            effects,
            hud,
        } = parts;
        if let Some(h) = &hud
            && (!h.page.ends_with(".html") || !files.iter().any(|(p, _)| *p == h.page))
        {
            return Err(format!(
                "[client].hud: '{}' is not an .html page among the resource's client files",
                h.page
            ));
        }
        for screen in &screens {
            if let Some(page) = &screen.page
                && !files.iter().any(|(p, _)| p == page)
            {
                return Err(format!(
                    "screen '{}': page '{page}' is not one of the resource's client files",
                    screen.name
                ));
            }
        }
        let mut declared = Vec::with_capacity(models.len());
        for model in models {
            let path = model_file_path(&model.name);
            if files.iter().any(|(p, _)| *p == path) {
                return Err(format!(
                    "client file '{path}' is where model '{}' is served",
                    model.name
                ));
            }
            declared.push(ClientModel {
                name: model.name,
                base: model.base,
                // Below MAX_CLIENT_FILES once from_files accepts the set.
                file: files.len() as u16,
                reach: model.compiled.reach,
                breakable: model.compiled.breakable,
                timed: model.compiled.timed,
                replaces: model.replaces,
                chosen: model.chosen,
                tuning: model.compiled.tuning,
                material_names: model.compiled.material_names,
                images: model.compiled.images,
            });
            files.push((path, model.compiled.bytes));
        }
        let mut items = Vec::with_capacity(clothes.len());
        for item in clothes {
            let path = clothing_file_path(&item.name);
            if files.iter().any(|(p, _)| *p == path) {
                return Err(format!(
                    "client file '{path}' is where the mesh of clothing item '{}' is served",
                    item.name
                ));
            }
            items.push(ClientClothing {
                name: item.name,
                slot: item.slot,
                file: files.len() as u16,
                images: item.images,
            });
            files.push((path, item.mesh));
        }
        let mut blocks = Vec::with_capacity(animations.len());
        for block in animations {
            let path = animation_file_path(&block.name);
            if files.iter().any(|(p, _)| *p == path) {
                return Err(format!(
                    "client file '{path}' is where animation block '{}' is served",
                    block.name
                ));
            }
            blocks.push(ClientAnimationBlock {
                name: block.name,
                file: files.len() as u16,
                clips: block.clips,
            });
            files.push((path, block.bytes));
        }
        let mut image_index: HashMap<[u8; CLIENT_FILE_HASH_LEN], u16> = HashMap::new();
        for image in image_files {
            if image_index.contains_key(&image.sha256) {
                continue;
            }
            let path = image_file_path(&image.sha256);
            if files.iter().any(|(p, _)| *p == path) {
                return Err(format!("client file '{path}' is where a compiled image is served"));
            }
            // Below MAX_CLIENT_FILES once from_files accepts the set.
            image_index.insert(image.sha256, files.len() as u16);
            files.push((path, image.bytes));
        }
        let file_of = |image: &crate::resource_models::images::ImageRef, what: &str| {
            image_index
                .get(&image.sha256)
                .copied()
                .ok_or_else(|| format!("the image of {what} was not compiled with the resource"))
        };
        let mut retextured = Vec::with_capacity(textures.len());
        for texture in textures {
            let source = match &texture.draws {
                crate::resource_models::TextureDraws::Image(image) => {
                    TextureSource::File(file_of(image, &format!("texture '{}'", texture.name))?)
                }
                crate::resource_models::TextureDraws::Screen(screen) => TextureSource::Screen(
                    screens
                        .iter()
                        .position(|s| s.name == *screen)
                        // Below MAX_RESOURCE_SCREENS by the manifest.
                        .map(|at| at as u8)
                        .ok_or_else(|| {
                            format!("texture '{}': '{screen}' is no screen of the resource", texture.name)
                        })?,
                ),
            };
            retextured.push(ClientTexture {
                source,
                name: texture.name,
                model: texture.model,
                texture: texture.texture,
                chosen: texture.chosen,
            });
        }
        let mut declared_images = Vec::with_capacity(images.len());
        for image in images {
            declared_images.push(ClientImage {
                file: file_of(&image.image, &format!("image '{}'", image.name))?,
                name: image.name,
            });
        }
        // Every other part adds a file, and a page screen needs its page among them.
        let mut res = if screens.is_empty() && effects.is_empty() {
            Self::from_files(name, generation, files)?
        } else {
            Self::hashed(name, generation, files)?
        };
        res.models = declared;
        res.textures = retextured;
        res.clothes = items;
        res.images = declared_images;
        res.animations = blocks;
        res.screens = screens;
        res.effects = effects;
        res.hud = hud;
        res.declared_files = declared_files;
        Ok(res)
    }

    /// Reads the declared files from the resource directory. An entry that ends in `/` is a folder and stands for every
    /// file under it; the result is the same explicit set, held to the same rules.
    pub(crate) fn load(
        dir: &Path,
        name: &str,
        generation: u32,
        entries: &[String],
        parts: DeclaredParts,
    ) -> Result<Self, String> {
        let mut paths = Vec::new();
        for entry in entries {
            match entry.strip_suffix('/') {
                Some(folder) => {
                    let listed = paths.len();
                    expand_folder(dir, folder, &mut paths)?;
                    if paths.len() == listed {
                        return Err(format!("client folder '{entry}' has no files"));
                    }
                }
                None => paths.push(entry.clone()),
            }
            too_many(&paths)?;
        }
        for (i, path) in paths.iter().enumerate() {
            if paths[..i].contains(path) {
                return Err(format!("client file '{path}' is listed more than once"));
            }
        }
        let mut read = Vec::with_capacity(paths.len());
        let mut total: u64 = 0;
        for path in paths {
            // Checked before the read: a path that is not plain could leave the directory.
            if !client_path_str_ok(&path) {
                return Err(bad_path(&path));
            }
            let full = files::file(dir, &path).map_err(|e| format!("client file '{path}': {e}"))?;
            let meta = std::fs::metadata(&full).map_err(|e| format!("client file '{path}': {e}"))?;
            let limit = client_file_size_limit(&path);
            if meta.len() > u64::from(limit) {
                return Err(format!("client file '{path}' is over {limit} bytes"));
            }
            // Before the read: a folder over the limit is not held in memory first.
            total += meta.len();
            if total > MAX_CLIENT_RESOURCE_SIZE {
                return Err(too_large(&path));
            }
            let bytes = std::fs::read(&full).map_err(|e| format!("client file '{path}': {e}"))?;
            read.push((path, bytes));
        }
        Self::with_parts(name, generation, read, parts)
    }

    /// This run with its models compiled again (ADR 0074): the same generation, and every file at its index, so the
    /// announced parts stay valid. A model's file takes the new bytes in its place; an image file only models named is
    /// what a new image takes the place of, else the new image goes at the end. Also returns the names of the models
    /// whose file changed. Fails, naming the model, when the models differ in anything a running start keeps: their
    /// names, a base, what one replaces and for whom, whether one breaks, or a vehicle model's paintjobs and frames; and
    /// when the files would break a limit of a resource.
    pub(crate) fn with_reloaded_models(
        &self,
        models: Vec<crate::resource_models::DeclaredModel>,
        image_files: Vec<crate::resource_models::images::ImageFile>,
    ) -> Result<(ClientResource, Vec<String>), String> {
        const RESTART: &str = "that takes a restart of the resource";
        for old in &self.models {
            if !models.iter().any(|m| m.name == old.name) {
                return Err(format!("model '{}' is no longer declared: {RESTART}", old.name));
            }
        }
        let mut files: Vec<ClientFile> = self
            .files
            .iter()
            .map(|f| ClientFile {
                path: f.path.clone(),
                sha256: f.sha256,
                mime: f.mime,
                bytes: f.bytes.clone(),
            })
            .collect();
        let mut declared = Vec::with_capacity(self.models.len());
        let mut changed = Vec::new();
        for model in models {
            let name = model.name;
            let Some(old) = self.models.iter().find(|m| m.name == name) else {
                return Err(format!("model '{name}' is new: {RESTART}"));
            };
            let differs = |what: &str| Err(format!("model '{name}': {what} changed: {RESTART}"));
            if model.base != old.base {
                return differs("its base");
            }
            if model.replaces != old.replaces || model.chosen != old.chosen {
                return differs("what it replaces or who sees it");
            }
            if model.compiled.breakable != old.breakable {
                return differs("whether it breaks");
            }
            if model.compiled.timed != old.timed {
                return differs("whether it has hours of the day");
            }
            if model.compiled.tuning != old.tuning {
                return differs("its paintjobs or frames");
            }
            let sha256: [u8; CLIENT_FILE_HASH_LEN] = Sha256::digest(&model.compiled.bytes).into();
            let at = usize::from(old.file);
            if files[at].sha256 != sha256 {
                files[at].sha256 = sha256;
                files[at].bytes = model.compiled.bytes.into();
                changed.push(name.clone());
            }
            declared.push(ClientModel {
                name,
                reach: model.compiled.reach,
                material_names: model.compiled.material_names,
                images: model.compiled.images,
                ..old.clone()
            });
        }
        // The images the parts that stay as they are name keep their places.
        let mut needed: std::collections::HashSet<[u8; CLIENT_FILE_HASH_LEN]> = declared
            .iter()
            .flat_map(|m| m.images.iter().copied())
            .chain(self.clothes.iter().flat_map(|c| c.images.iter().copied()))
            .collect();
        for file in self
            .textures
            .iter()
            .filter_map(|t| match t.source {
                TextureSource::File(file) => Some(file),
                TextureSource::Screen(_) => None,
            })
            .chain(self.images.iter().map(|i| i.file))
        {
            needed.insert(files[usize::from(file)].sha256);
        }
        // A file the resource lists itself stays, whatever its path.
        let mut free: Vec<usize> = files
            .iter()
            .enumerate()
            .skip(self.declared_files)
            .filter(|(_, f)| f.path == image_file_path(&f.sha256) && !needed.contains(&f.sha256))
            .map(|(i, _)| i)
            .rev()
            .collect();
        for image in image_files {
            if !needed.contains(&image.sha256) || files.iter().any(|f| f.sha256 == image.sha256) {
                continue;
            }
            let path = image_file_path(&image.sha256);
            if files.iter().any(|f| f.path == path) {
                return Err(format!("client file '{path}' is where a compiled image is served"));
            }
            let file = ClientFile {
                mime: client_file_mime(&path).expect("an image file path"),
                path,
                sha256: image.sha256,
                bytes: image.bytes.into(),
            };
            match free.pop() {
                Some(at) => files[at] = file,
                None => files.push(file),
            }
        }
        if files.len() > MAX_CLIENT_FILES {
            return Err(format!(
                "the models' images would take the resource past {MAX_CLIENT_FILES} client files: {RESTART}"
            ));
        }
        if files.iter().map(|f| f.bytes.len() as u64).sum::<u64>() > MAX_CLIENT_RESOURCE_SIZE {
            return Err(format!(
                "the models' images would take the client files over {MAX_CLIENT_RESOURCE_SIZE} bytes in all: \
                 {RESTART}"
            ));
        }
        let mut manifest = Vec::new();
        for f in &files {
            put_client_file_entry(&mut manifest, &f.path, f.bytes.len() as u32, &f.sha256);
        }
        let reloaded = ClientResource {
            name: self.name.clone(),
            generation: self.generation,
            files,
            manifest_sha256: Sha256::digest(&manifest).into(),
            manifest: manifest.into(),
            models: declared,
            textures: self.textures.clone(),
            clothes: self.clothes.clone(),
            images: self.images.clone(),
            animations: self.animations.clone(),
            screens: self.screens.clone(),
            effects: self.effects.clone(),
            hud: self.hud.clone(),
            declared_files: self.declared_files,
        };
        Ok((reloaded, changed))
    }

    pub fn file(&self, path: &str) -> Option<&ClientFile> {
        self.files.iter().find(|f| f.path == path)
    }

    /// The bytes of the files together.
    pub fn size(&self) -> u64 {
        self.files.iter().map(|f| f.bytes.len() as u64).sum()
    }
}

/// Adds every file under `folder` (a path relative to `dir`, no trailing slash) to `out`, in name order. A file that
/// breaks the path rules refuses the whole set by name: nothing is skipped, so the folder holds exactly what clients
/// download.
fn expand_folder(dir: &Path, folder: &str, out: &mut Vec<String>) -> Result<(), String> {
    let failed = |e: &dyn std::fmt::Display| format!("client folder '{folder}/': {e}");
    let real = files::directory(dir, folder).map_err(|e| failed(&e))?;
    let mut names = Vec::new();
    for entry in std::fs::read_dir(&real).map_err(|e| failed(&e))? {
        let name = entry.map_err(|e| failed(&e))?.file_name();
        names.push(
            name.into_string()
                .map_err(|name| format!("client folder '{folder}/' holds '{}', not a UTF-8 name", name.display()))?,
        );
    }
    names.sort_unstable();
    for name in names {
        let path = format!("{folder}/{name}");
        // Through links, like the read, which then holds whatever the path ends at to the resource folder.
        let meta = std::fs::metadata(real.join(&name)).map_err(|e| format!("client file '{path}': {e}"))?;
        if meta.is_dir() {
            // Also what ends a folder that links to one above it.
            if path.len() >= CLIENT_PATH_LEN {
                return Err(format!(
                    "client folder '{path}/' is nested past the path limit of {} bytes (a link to a folder above it?)",
                    CLIENT_PATH_LEN - 1
                ));
            }
            expand_folder(dir, &path, out)?;
        } else {
            if !client_path_str_ok(&path) {
                return Err(bad_path(&path));
            }
            out.push(path);
            too_many(out)?;
        }
    }
    Ok(())
}

fn too_many(paths: &[String]) -> Result<(), String> {
    match paths.get(MAX_CLIENT_FILES) {
        Some(path) => Err(format!(
            "client file '{path}' is one too many: [client].files takes at most {MAX_CLIENT_FILES} files"
        )),
        None => Ok(()),
    }
}

fn too_large(path: &str) -> String {
    format!("client file '{path}' takes the client files over {MAX_CLIENT_RESOURCE_SIZE} bytes in all")
}

fn bad_path(path: &str) -> String {
    format!(
        "client file '{path}' must be a relative path of [a-z0-9_.-] segments, 1..95 bytes, with an allowed extension"
    )
}

/// The client files the HTTP endpoint serves: the running resources', by name. The resource host writes it, the endpoint
/// only reads.
pub type ClientFileStore = Arc<RwLock<HashMap<String, Arc<ClientResource>>>>;
