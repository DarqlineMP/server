//! The developer kit: tools for resource authors that need no game. A headless world runs the server's session and
//! resource host on a virtual clock with virtual players, the test runner drives it from Lua test files, the map check
//! reads a resource's map documents, and the log buffer keeps the lines the MCP server hands out. See
//! docs/adr/0078-developer-kit.md.

use std::path::{Component, Path, PathBuf};

mod client;
pub mod logs;
mod lua_api;
pub mod map_check;
pub mod runner;
mod world;

/// The folder of the installed resource `name` under `root`, as `resource start` finds it: one folder name, holding a
/// `resource.toml`.
fn installed_resource(root: &Path, name: &str) -> Option<PathBuf> {
    let mut parts = Path::new(name).components();
    match (parts.next(), parts.next()) {
        (Some(Component::Normal(_)), None) => Some(root.join(name)).filter(|dir| dir.join("resource.toml").is_file()),
        _ => None,
    }
}
