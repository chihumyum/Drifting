//! The icon and the version Windows shows for `drifting.exe`: in the Start
//! menu, the taskbar, the notification area and the file's properties. GPUI
//! and dr-platform's tray take the window's icon from resource 1.

use std::path::Path;

/// The 0.1 client's, which the installer has too.
const ICON: &str = "../../../src/assets/icon.ico";

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed={ICON}");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let out = std::env::var("OUT_DIR").expect("cargo sets OUT_DIR");
    let script = Path::new(&out).join("drifting.rc");
    std::fs::write(&script, resources()).expect("OUT_DIR is writable");
    let built = embed_resource::compile(&script, embed_resource::NONE);
    if cfg!(windows) {
        built.manifest_required().unwrap();
    } else {
        // Checking the Windows code on a Mac needs no resource compiler.
        built.manifest_optional().unwrap();
    }
}

fn resources() -> String {
    // dr-platform's `Identity::product_name`, which `cargo xtask
    // check-binary` compares with this.
    let product = if std::env::var_os("CARGO_FEATURE_RELEASE_IDENTITY").is_some() {
        "Drifting"
    } else {
        "Drifting Next"
    };
    let version = std::env::var("CARGO_PKG_VERSION").unwrap();
    let part = |name: &str| std::env::var(format!("CARGO_PKG_VERSION_{name}")).unwrap();
    let numbers = format!("{},{},{},0", part("MAJOR"), part("MINOR"), part("PATCH"));
    let icon = Path::new(&std::env::var("CARGO_MANIFEST_DIR").unwrap())
        .join(ICON)
        .to_string_lossy()
        .replace('\\', "/");
    format!(
        r#"1 ICON "{icon}"
1 VERSIONINFO
FILEVERSION {numbers}
PRODUCTVERSION {numbers}
FILEOS 0x40004
FILETYPE 0x1
BEGIN
  BLOCK "StringFileInfo"
  BEGIN
    BLOCK "040904b0"
    BEGIN
      VALUE "CompanyName", "drifting"
      VALUE "FileDescription", "{product}"
      VALUE "FileVersion", "{version}"
      VALUE "LegalCopyright", "AGPL-3.0-or-later"
      VALUE "OriginalFilename", "drifting.exe"
      VALUE "ProductName", "{product}"
      VALUE "ProductVersion", "{version}"
    END
  END
  BLOCK "VarFileInfo"
  BEGIN
    VALUE "Translation", 0x409, 1200
  END
END
"#
    )
}
