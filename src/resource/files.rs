//! The files a resource reads from its folder. A path may lead through links, but the file it ends at must be a regular
//! file inside the folder: a link out of it would hand a script, a migration or a player any file the server can read.
//! `dlmp.read_file` reads such a file whole (ADR 0131).

use std::fmt;
use std::io::{self, Read};
use std::path::{Path, PathBuf};

use mlua::{Lua, Table, Value};

use super::actions::{self, LuaPair};

/// Bytes `dlmp.read_file` reads: a file read whole still decodes with `dlmp.json.decode`.
pub(crate) const MAX_READ_LEN: usize = super::json::MAX_JSON_LEN;

/// Why a path of a resource cannot be read.
#[derive(Debug)]
pub(crate) enum Refusal {
    /// The folder or the path cannot be resolved, most often because it does not exist.
    Unreadable(io::Error),
    /// The path resolves to a place outside the folder.
    Outside,
    /// The path resolves to a directory or another file that is not a regular one.
    NotAFile,
    /// The path resolves to something that is not a directory.
    NotADirectory,
}

impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Refusal::Unreadable(e) => write!(f, "{e}"),
            Refusal::Outside => f.write_str("it resolves outside the resource folder"),
            Refusal::NotAFile => f.write_str("it is not a regular file"),
            Refusal::NotADirectory => f.write_str("it is not a directory"),
        }
    }
}

/// The real path of the regular file `path` (relative to `root`) inside the resource folder `root`.
pub(crate) fn file(root: &Path, path: impl AsRef<Path>) -> Result<PathBuf, Refusal> {
    let real = resolve(root, path.as_ref())?;
    if std::fs::metadata(&real).map_err(Refusal::Unreadable)?.is_file() {
        Ok(real)
    } else {
        Err(Refusal::NotAFile)
    }
}

/// The real path of the directory `path` (relative to `root`) inside the resource folder `root`.
pub(crate) fn directory(root: &Path, path: impl AsRef<Path>) -> Result<PathBuf, Refusal> {
    let real = resolve(root, path.as_ref())?;
    if std::fs::metadata(&real).map_err(Refusal::Unreadable)?.is_dir() {
        Ok(real)
    } else {
        Err(Refusal::NotADirectory)
    }
}

/// Installs `dlmp.read_file(path) -> text | nil, err` for the resource at `root`. It does not reach the session, so it
/// works at load time.
pub(crate) fn install(lua: &Lua, dlmp: &Table, root: Option<PathBuf>) -> mlua::Result<()> {
    dlmp.set(
        "read_file",
        // `Value`, not `String`: that coerces a number to its text, and a non-string must raise.
        lua.create_function(move |lua, path: Value| -> mlua::Result<LuaPair> {
            let Value::String(path) = path else {
                return Err(mlua::Error::RuntimeError(format!(
                    "dlmp.read_file: path must be a string, not a {}",
                    path.type_name()
                )));
            };
            let path = path.to_string_lossy();
            let read = match &root {
                Some(root) => read(root, &path),
                None => Err("this resource has no folder".to_string()),
            };
            match read {
                Ok(bytes) => Ok((Value::String(lua.create_string(&bytes)?), Value::Nil)),
                Err(e) => actions::fail(lua, &e),
            }
        })?,
    )
}

/// The bytes of the file `path` of the resource folder `root`, at most `MAX_READ_LEN`. The error names `path`, never the
/// folder's place on disk or anything the file holds.
fn read(root: &Path, path: &str) -> Result<Vec<u8>, String> {
    let relative = relative_path(path).map_err(|why| format!("invalid path '{path}': {why}"))?;
    let real = file(root, relative).map_err(|e| match e {
        Refusal::Unreadable(e) if e.kind() == io::ErrorKind::NotFound => format!("no file '{path}'"),
        e => format!("cannot read '{path}': {e}"),
    })?;
    let cannot = |e: io::Error| format!("cannot read '{path}': {e}");
    let over = || format!("cannot read '{path}': it is over {} MiB", MAX_READ_LEN / (1024 * 1024));
    let file = std::fs::File::open(&real).map_err(cannot)?;
    if file.metadata().map_err(cannot)?.len() > MAX_READ_LEN as u64 {
        return Err(over());
    }
    // The length again while reading: the file may have grown since its metadata.
    let mut bytes = Vec::new();
    file.take(MAX_READ_LEN as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(cannot)?;
    if bytes.len() > MAX_READ_LEN {
        return Err(over());
    }
    Ok(bytes)
}

/// A path a script names: segments of letters, digits, `_`, `-` and `.` joined by `/`, none of them `.` or `..`. That
/// leaves out absolute and drive paths, backslashes and the characters Windows gives a meaning of its own (`:`, `*`).
fn relative_path(path: &str) -> Result<PathBuf, &'static str> {
    if path.is_empty() {
        return Err("it is empty");
    }
    let mut relative = PathBuf::new();
    for segment in path.split('/') {
        if segment.is_empty() {
            return Err("it has an empty segment");
        }
        if segment == "." || segment == ".." {
            return Err("'.' and '..' are not allowed");
        }
        if !segment
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.'))
        {
            return Err("segments may use only letters, digits, '_', '-' and '.', and '/' separates them");
        }
        relative.push(segment);
    }
    Ok(relative)
}

fn resolve(root: &Path, path: &Path) -> Result<PathBuf, Refusal> {
    let root = root.canonicalize().map_err(Refusal::Unreadable)?;
    let real = root.join(path).canonicalize().map_err(Refusal::Unreadable)?;
    if real.starts_with(&root) {
        Ok(real)
    } else {
        Err(Refusal::Outside)
    }
}
