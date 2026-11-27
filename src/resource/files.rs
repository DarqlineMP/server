//! The files a resource reads from its folder. A path may lead through links, but the file it ends at must be a regular
//! file inside the folder: a link out of it would hand a script, a migration or a player any file the server can read.

use std::fmt;
use std::io;
use std::path::{Path, PathBuf};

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

fn resolve(root: &Path, path: &Path) -> Result<PathBuf, Refusal> {
    let root = root.canonicalize().map_err(Refusal::Unreadable)?;
    let real = root.join(path).canonicalize().map_err(Refusal::Unreadable)?;
    if real.starts_with(&root) {
        Ok(real)
    } else {
        Err(Refusal::Outside)
    }
}
