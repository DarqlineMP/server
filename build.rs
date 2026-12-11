//! Build id and the Windows version resource of `darqlinemp-server.exe`. The version itself is `Cargo.toml`'s.

use std::env;
use std::fs;
use std::path::PathBuf;

fn main() {
    // Diagnostic only: CI passes the commit; it is never compared with anything.
    println!("cargo:rerun-if-env-changed=DARQLINEMP_BUILD_ID");
    let build_id = env::var("DARQLINEMP_BUILD_ID").unwrap_or_else(|_| "dev".to_string());
    println!("cargo:rustc-env=DARQLINEMP_BUILD_ID={build_id}");

    let target_os = env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    if target_os == "linux" {
        // intel_tex_2 links its prebuilt C++ ASTC encoder without the C++ runtime on Linux.
        println!("cargo:rustc-link-lib=stdc++");
    }
    if target_os != "windows" {
        return;
    }
    let version = env::var("CARGO_PKG_VERSION").expect("cargo sets CARGO_PKG_VERSION");
    let number = |key: &str| env::var(key).expect("cargo sets the version parts");
    let (major, minor, patch) = (
        number("CARGO_PKG_VERSION_MAJOR"),
        number("CARGO_PKG_VERSION_MINOR"),
        number("CARGO_PKG_VERSION_PATCH"),
    );
    let flags = if number("CARGO_PKG_VERSION_PRE").is_empty() {
        "0x0L"
    } else {
        "VS_FF_PRERELEASE"
    };
    // No personal data in the metadata: no author, user name or local path.
    let rc = format!(
        r#"#include <winver.h>
VS_VERSION_INFO VERSIONINFO
FILEVERSION {major},{minor},{patch},0
PRODUCTVERSION {major},{minor},{patch},0
FILEFLAGSMASK VS_FFI_FILEFLAGSMASK
FILEFLAGS {flags}
FILEOS VOS_NT_WINDOWS32
FILETYPE VFT_APP
FILESUBTYPE VFT2_UNKNOWN
BEGIN
    BLOCK "StringFileInfo"
    BEGIN
        BLOCK "040904B0"
        BEGIN
            VALUE "CompanyName", "DarqlineMP"
            VALUE "ProductName", "DarqlineMP"
            VALUE "FileDescription", "DarqlineMP server"
            VALUE "FileVersion", "{version}"
            VALUE "ProductVersion", "{version}"
            VALUE "InternalName", "darqlinemp-server"
            VALUE "OriginalFilename", "darqlinemp-server.exe"
            VALUE "Comments", "build {build_id}"
        END
    END
    BLOCK "VarFileInfo"
    BEGIN
        VALUE "Translation", 0x0409, 1200
    END
END
"#
    );
    let out = PathBuf::from(env::var("OUT_DIR").expect("cargo sets OUT_DIR")).join("server.rc");
    fs::write(&out, rc).expect("write server.rc");
    embed_resource::compile_for(&out, ["darqlinemp-server"], embed_resource::NONE)
        .manifest_required()
        .expect("compile the server version resource");
}
