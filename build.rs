use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
};
fn tool(name: &str) -> PathBuf {
    let sdk =
        PathBuf::from(std::env::var_os("ProgramFiles(x86)").unwrap()).join(r"Windows Kits\10\bin");
    fs::read_dir(sdk)
        .unwrap()
        .flatten()
        .map(|d| d.path().join("x64").join(name))
        .filter(|p| p.is_file())
        .max()
        .unwrap_or_else(|| name.into())
}
fn icon(out: &Path) {
    use resvg::{tiny_skia, usvg};
    let tree = usvg::Tree::from_data(
        include_bytes!("src/icons/ever.svg"),
        &usvg::Options::default(),
    )
    .unwrap();
    let mut ico = vec![0, 0, 1, 0, 5, 0];
    let mut data = vec![];
    for size in [16u32, 32, 48, 64, 256] {
        let mut pixels = tiny_skia::Pixmap::new(size, size).unwrap();
        let k = size as f32 / 64.;
        resvg::render(
            &tree,
            tiny_skia::Transform::from_scale(k, k),
            &mut pixels.as_mut(),
        );
        let png = pixels.encode_png().unwrap();
        if size == 32 {
            fs::write(out.join("tray.png"), &png).unwrap();
        }
        ico.extend([size as u8, size as u8, 0, 0, 1, 0, 32, 0]);
        ico.extend((png.len() as u32).to_le_bytes());
        ico.extend((86 + data.len() as u32).to_le_bytes());
        data.extend(png);
    }
    ico.extend(data);
    fs::write(out.join("EverEngine.ico"), ico).unwrap();
}
fn main() {
    for file in [
        "src/icons/ever.svg",
        "src/scene.hlsl",
        "src/fonts/OFL.txt",
        "licenses",
        "LICENSE",
        "build.rs",
    ] {
        println!("cargo:rerun-if-changed={file}");
    }
    let out = PathBuf::from(std::env::var_os("OUT_DIR").unwrap());
    icon(&out);
    println!("cargo:rerun-if-changed=EverEngine.manifest");
    println!("cargo:rustc-link-arg=/MANIFEST:EMBED");
    println!("cargo:rustc-link-arg=/MANIFESTINPUT:EverEngine.manifest");
    let version = std::env::var("CARGO_PKG_VERSION").unwrap();
    let ver = version.replace('.', ",");
    let script = format!(
        r#"1 ICON "{}"
2 RCDATA "src/fonts/OFL.txt"
3 RCDATA "licenses/THIRD-PARTY.txt"
4 RCDATA "LICENSE"
5 RCDATA "licenses/LicenseRef-Slint-Royalty-free-2.0.md"
6 RCDATA "licenses/Apache-2.0.txt"
7 RCDATA "licenses/BSL-1.0.txt"
8 RCDATA "licenses/taffy-MIT.txt"
1 VERSIONINFO
FILEVERSION {ver},0
PRODUCTVERSION {ver},0
FILEOS 0x40004
FILETYPE 1
BEGIN
 BLOCK "StringFileInfo"
 BEGIN
  BLOCK "040904B0"
  BEGIN
   VALUE "ProductName", "EverEngine"
   VALUE "FileDescription", "EverEngine desktop wallpapers"
   VALUE "CompanyName", "e3vver"
   VALUE "FileVersion", "{version}"
   VALUE "ProductVersion", "{version}"
   VALUE "OriginalFilename", "EverEngine.exe"
  END
 END
 BLOCK "VarFileInfo"
 BEGIN
  VALUE "Translation", 0x409, 1200
 END
END
"#,
        out.join("EverEngine.ico")
            .to_string_lossy()
            .replace('\\', "/")
    );
    fs::write(out.join("icon.rc"), script).unwrap();
    let res = out.join("icon.res");
    assert!(
        Command::new(tool("rc.exe"))
            .args(["/nologo", "/fo"])
            .arg(&res)
            .arg(out.join("icon.rc"))
            .status()
            .unwrap()
            .success()
    );
    println!("cargo:rustc-link-arg-bins={}", res.display());
    for (name, target) in [("vertex", "vs_5_0"), ("pixel", "ps_5_0")] {
        assert!(
            Command::new(tool("fxc.exe"))
                .args([
                    "/nologo",
                    "/O3",
                    "/Qstrip_debug",
                    "/Qstrip_reflect",
                    "/T",
                    target,
                    "/E",
                    name,
                    "/Fo"
                ])
                .arg(out.join(name))
                .arg("src/scene.hlsl")
                .status()
                .unwrap()
                .success()
        );
    }
}
