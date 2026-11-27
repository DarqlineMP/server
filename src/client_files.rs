//! The client part of a resource: files its views load, announced to every client by SHA-256 and served over HTTP from a
//! snapshot taken at the resource's start, so the bytes served are the bytes announced. See docs/protocol/resources.md
//! §ResourceFiles.

use std::collections::HashMap;
use std::path::Path;
use std::sync::{Arc, RwLock};

use sha2::{Digest, Sha256};

use crate::protocol::{
    CLIENT_FILE_HASH_LEN, CLIENT_PATH_LEN, MAX_CLIENT_FILE_SIZE, MAX_CLIENT_FILES, MAX_CLIENT_RESOURCE_SIZE,
    client_file_mime, client_path_str_ok, resource_name_str_ok,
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
}

impl ClientResource {
    /// Validates the declared set and hashes it. Every limit is checked before anything is announced.
    pub fn from_files(name: &str, generation: u32, files: Vec<(String, Vec<u8>)>) -> Result<Self, String> {
        if !resource_name_str_ok(name) {
            return Err(format!(
                "a resource with client files needs a name of [a-z0-9_-], 1..31 bytes, not '{name}'"
            ));
        }
        if files.is_empty() || files.len() > MAX_CLIENT_FILES {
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
            if bytes.len() > MAX_CLIENT_FILE_SIZE as usize {
                return Err(format!("client file '{path}' is over {MAX_CLIENT_FILE_SIZE} bytes"));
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
        Ok(Self {
            name: name.to_string(),
            generation,
            files: out,
        })
    }

    /// Reads the declared files from the resource directory. An entry that ends in `/` is a folder and stands for every
    /// file under it; the result is the same explicit set, held to the same rules.
    pub fn load(dir: &Path, name: &str, generation: u32, entries: &[String]) -> Result<Self, String> {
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
            if meta.len() > u64::from(MAX_CLIENT_FILE_SIZE) {
                return Err(format!("client file '{path}' is over {MAX_CLIENT_FILE_SIZE} bytes"));
            }
            // Before the read: a folder over the limit is not held in memory first.
            total += meta.len();
            if total > MAX_CLIENT_RESOURCE_SIZE {
                return Err(too_large(&path));
            }
            let bytes = std::fs::read(&full).map_err(|e| format!("client file '{path}': {e}"))?;
            read.push((path, bytes));
        }
        Self::from_files(name, generation, read)
    }

    pub fn file(&self, path: &str) -> Option<&ClientFile> {
        self.files.iter().find(|f| f.path == path)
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
