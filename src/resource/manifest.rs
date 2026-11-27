//! Strict `resource.toml` manifest. Unknown fields, a bad `type`, an
//! empty script list or an unsafe script path all reject the manifest — resource
//! startup is fail-closed, so a typo aborts loudly instead of half-starting.

use std::path::{Component, Path};

use serde::Deserialize;

use super::ResourceError;
use crate::protocol::{CLIENT_PATH_LEN, MAX_CLIENT_FILES, client_path_str_ok, resource_name_str_ok};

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
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct StorageSection {
    pub migrations: MigrationsSection,
}

/// Migration files per backend, applied in list order. SQLite is the only backend.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct MigrationsSection {
    pub sqlite: Vec<String>,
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
        let files = &storage.migrations.sqlite;
        if files.is_empty() {
            return Err(ResourceError::Manifest(
                "[storage.migrations].sqlite must not be empty".into(),
            ));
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
