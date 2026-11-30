//! Strict `resource.toml` manifest. Unknown fields, a bad `type`, an
//! empty script list or an unsafe script path all reject the manifest — resource
//! startup is fail-closed, so a typo aborts loudly instead of half-starting.

use std::collections::BTreeMap;
use std::path::{Component, Path};

use serde::Deserialize;

use super::ResourceError;
use crate::protocol::{
    CLIENT_PATH_LEN, MAX_CLIENT_FILES, MAX_RESOURCE_MODELS, client_path_str_ok, resource_name_str_ok,
};

/// The bytes of a resource's name and a model's name together: `model:` and `/` take the rest of a 64-byte catalog key.
const MAX_MODEL_KEY_NAMES: usize = 57;

/// Resource kinds the runtime accepts. `library` has the same runtime behavior
/// as `gamemode`; it documents intent for export-only/helper resources.
const ALLOWED_TYPES: [&str; 2] = ["gamemode", "library"];

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Manifest {
    pub name: String,
    #[serde(rename = "type")]
    pub kind: String,
    pub server: ServerSection,
    /// Files the resource's views load on clients; none by default.
    #[serde(default)]
    pub client: ClientSection,
    /// The resource's namespace in the server storage (ADR 0054); none without the section.
    pub storage: Option<StorageSection>,
    /// Object models the resource ships (ADR 0074), by name.
    #[serde(default)]
    pub models: BTreeMap<String, ModelSection>,
}

/// One model: a glTF binary mesh, an optional COL3 collision file, and the game's object model it behaves as.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ModelSection {
    pub mesh: String,
    pub collision: Option<String>,
    pub base: u16,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct StorageSection {
    pub migrations: MigrationsSection,
}

/// Migration files per backend, applied in list order; a resource lists those of the backends it supports.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct MigrationsSection {
    pub sqlite: Option<Vec<String>>,
    pub postgres: Option<Vec<String>>,
    pub mysql: Option<Vec<String>>,
    pub mariadb: Option<Vec<String>>,
}

impl MigrationsSection {
    /// The list for `backend` (`Storage::backend`), None when the resource has none for it.
    pub(crate) fn of(&self, backend: &str) -> Option<&[String]> {
        match backend {
            "sqlite" => self.sqlite.as_deref(),
            "postgres" => self.postgres.as_deref(),
            "mysql" => self.mysql.as_deref(),
            "mariadb" => self.mariadb.as_deref(),
            _ => None,
        }
    }
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ClientSection {
    /// Files, and folders (`"ui/"`) that stand for every file under them. The start resolves the folders, so what a
    /// client downloads is still an explicit list.
    #[serde(default)]
    pub files: Vec<String>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ServerSection {
    pub scripts: Vec<String>,
    /// Global function names this resource exposes to others. Resolved
    /// to live globals right after the scripts run; a declared-but-missing name is
    /// a fail-closed start error. Empty by default.
    #[serde(default)]
    pub exports: Vec<String>,
    /// Resources that must be running before this one starts: drives the topological start order; a missing or failed
    /// dependency fails the dependent explicitly.
    #[serde(default)]
    pub dependencies: Vec<String>,
}

/// Parses and validates manifest text. Directory-name agreement is checked by `load`.
pub(crate) fn parse(text: &str) -> Result<Manifest, ResourceError> {
    let manifest: Manifest = toml::from_str(text).map_err(|e| ResourceError::Manifest(format!("parse error: {e}")))?;
    if manifest.name.is_empty() {
        return Err(ResourceError::Manifest("resource name must not be empty".into()));
    }
    if !ALLOWED_TYPES.contains(&manifest.kind.as_str()) {
        return Err(ResourceError::Manifest(format!(
            "unsupported resource type '{}' (allowed: {})",
            manifest.kind,
            ALLOWED_TYPES.join(", ")
        )));
    }
    if manifest.server.scripts.is_empty() {
        return Err(ResourceError::Manifest("[server].scripts must not be empty".into()));
    }
    for script in &manifest.server.scripts {
        if !is_safe_relative(script) {
            return Err(ResourceError::Manifest(format!(
                "script path '{script}' must be a plain relative path inside the resource"
            )));
        }
    }
    if !manifest.client.files.is_empty() && !resource_name_str_ok(&manifest.name) {
        return Err(ResourceError::Manifest(format!(
            "a resource with client files needs a name of [a-z0-9_-], 1..31 bytes, not '{}'",
            manifest.name
        )));
    }
    for (i, file) in manifest.client.files.iter().enumerate() {
        if let Some(folder) = file.strip_suffix('/') {
            if !client_folder_str_ok(folder) {
                return Err(ResourceError::Manifest(format!(
                    "client folder '{file}' must be a relative path of [a-z0-9_.-] segments, up to 95 bytes"
                )));
            }
        } else if !client_path_str_ok(file) {
            return Err(ResourceError::Manifest(format!(
                "client file '{file}' must be a relative path of [a-z0-9_.-] segments, 1..95 bytes, with an allowed \
                 extension"
            )));
        }
        if manifest.client.files[..i].contains(file) {
            return Err(ResourceError::Manifest(format!(
                "client file '{file}' is listed more than once"
            )));
        }
    }
    if manifest.client.files.len() > MAX_CLIENT_FILES {
        return Err(ResourceError::Manifest(format!(
            "[client].files takes at most {MAX_CLIENT_FILES} files"
        )));
    }
    if !manifest.models.is_empty() && !resource_name_str_ok(&manifest.name) {
        return Err(ResourceError::Manifest(format!(
            "a resource with [models] needs a name of [a-z0-9_-], 1..31 bytes, not '{}'",
            manifest.name
        )));
    }
    if manifest.models.len() > MAX_RESOURCE_MODELS {
        return Err(ResourceError::Manifest(format!(
            "[models] takes at most {MAX_RESOURCE_MODELS} models"
        )));
    }
    for (name, model) in &manifest.models {
        if !resource_name_str_ok(name) {
            return Err(ResourceError::Manifest(format!(
                "model '{name}' needs a name of [a-z0-9_-], 1..31 bytes"
            )));
        }
        // The Studio names it `model:<resource>/<model>`, which a catalog key holds in 64 bytes.
        if manifest.name.len() + name.len() > MAX_MODEL_KEY_NAMES {
            return Err(ResourceError::Manifest(format!(
                "model '{name}': the resource and model names together take up to {MAX_MODEL_KEY_NAMES} bytes"
            )));
        }
        for file in std::iter::once(&model.mesh).chain(&model.collision) {
            if !is_safe_relative(file) {
                return Err(ResourceError::Manifest(format!(
                    "model '{name}': path '{file}' must be a plain relative path inside the resource"
                )));
            }
        }
    }
    for (i, name) in manifest.server.exports.iter().enumerate() {
        if name.is_empty() {
            return Err(ResourceError::Manifest("export name must not be empty".into()));
        }
        if manifest.server.exports[..i].contains(name) {
            return Err(ResourceError::Manifest(format!(
                "export '{name}' is declared more than once"
            )));
        }
    }
    for (i, dep) in manifest.server.dependencies.iter().enumerate() {
        if dep.is_empty() {
            return Err(ResourceError::Manifest("dependency name must not be empty".into()));
        }
        if *dep == manifest.name {
            return Err(ResourceError::Manifest(format!(
                "resource '{dep}' cannot depend on itself"
            )));
        }
        if manifest.server.dependencies[..i].contains(dep) {
            return Err(ResourceError::Manifest(format!(
                "dependency '{dep}' is listed more than once"
            )));
        }
    }
    if let Some(storage) = &manifest.storage {
        // The name is the namespace's file name.
        if !resource_name_str_ok(&manifest.name) {
            return Err(ResourceError::Manifest(format!(
                "a resource with [storage] needs a name of [a-z0-9_-], 1..31 bytes, not '{}'",
                manifest.name
            )));
        }
        let lists = [
            ("sqlite", &storage.migrations.sqlite),
            ("postgres", &storage.migrations.postgres),
            ("mysql", &storage.migrations.mysql),
            ("mariadb", &storage.migrations.mariadb),
        ];
        if lists.iter().all(|(_, files)| files.is_none()) {
            return Err(ResourceError::Manifest(
                "[storage.migrations] needs a list for at least one of sqlite, postgres, mysql and mariadb".into(),
            ));
        }
        for (backend, files) in lists {
            let Some(files) = files else { continue };
            if files.is_empty() {
                return Err(ResourceError::Manifest(format!(
                    "[storage.migrations].{backend} must not be empty"
                )));
            }
            for (i, file) in files.iter().enumerate() {
                if !is_safe_relative(file) {
                    return Err(ResourceError::Manifest(format!(
                        "migration path '{file}' must be a plain relative path inside the resource"
                    )));
                }
                if files[..i].contains(file) {
                    return Err(ResourceError::Manifest(format!(
                        "migration '{file}' is listed more than once"
                    )));
                }
            }
        }
    }
    Ok(manifest)
}

/// Loads `resource.toml` from a resource directory. The manifest name must match
/// the directory name — a mismatch is almost certainly a copy-paste bug.
pub(crate) fn load(dir: &Path) -> Result<Manifest, ResourceError> {
    let failed = |e: &dyn std::fmt::Display| ResourceError::Io(format!("{}: {e}", dir.join("resource.toml").display()));
    let path = super::files::file(dir, "resource.toml").map_err(|e| failed(&e))?;
    let text = std::fs::read_to_string(&path).map_err(|e| failed(&e))?;
    let manifest = parse(&text)?;
    let dir_name = dir
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_default();
    if manifest.name != dir_name {
        return Err(ResourceError::Manifest(format!(
            "manifest name '{}' does not match resource directory '{dir_name}'",
            manifest.name
        )));
    }
    Ok(manifest)
}

/// A folder of client files without its trailing `/`: the segments of a client file path, with no extension to check.
fn client_folder_str_ok(folder: &str) -> bool {
    (1..CLIENT_PATH_LEN).contains(&folder.len())
        && folder.split('/').all(|seg| {
            !seg.is_empty()
                && seg != "."
                && seg != ".."
                && seg
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'_' | b'.' | b'-'))
        })
}

/// No absolute paths, no `..`, no drive/root prefixes — scripts stay inside the resource dir.
fn is_safe_relative(path: &str) -> bool {
    let p = Path::new(path);
    !path.is_empty() && p.components().all(|c| matches!(c, Component::Normal(_)))
}
