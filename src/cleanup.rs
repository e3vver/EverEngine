use crate::{model::*, package, posters};
use std::{
    collections::HashSet,
    fs,
    path::{Path, PathBuf},
};

fn sources(scene: &Scene) -> impl Iterator<Item = &PathBuf> {
    scene.layers.iter().filter_map(|l| match &l.source {
        Source::File(p) | Source::Tex(p, _) | Source::Sound(p, _) => Some(p),
        _ => l
            .motion
            .emitter
            .as_ref()
            .and_then(|e| e.material.texture.as_ref().map(|t| &t.0)),
    })
}
fn managed(p: &Path) -> bool {
    p.file_stem()
        .and_then(|n| n.to_str())
        .is_some_and(|s| s.len() == 16 && s.bytes().all(|c| c.is_ascii_hexdigit()))
}
fn extracted(p: &Path) -> Option<PathBuf> {
    let mut archive = zip::ZipArchive::new(fs::File::open(p).ok()?).ok()?;
    if archive.len() >= 10000 {
        return None;
    }
    for index in 0..archive.len() {
        let f = archive.by_index_raw(index).ok()?;
        let key = f.name().replace('\\', "/");
        let suffix = package::ext(Path::new(&key));
        if !suffix.chars().all(|c| c.is_ascii_alphanumeric()) {
            continue;
        }
        let target = package::cache(p, &format!("zip-{index}-{key}"), &suffix).ok()?;
        if target.is_file() {
            return Some(target);
        }
    }
    None
}
pub fn release(lib: &Library, removed: &Scene, original: Option<&Scene>) {
    let remaining = lib
        .scenes
        .iter()
        .chain(lib.originals.values())
        .chain(&lib.active);
    let used: HashSet<_> = remaining.clone().flat_map(sources).collect();
    let old = std::iter::once(removed).chain(original);
    let store = data().join("Store");
    let cache = data().join("Cache");
    let mut files = HashSet::new();
    let mut unpacked = HashSet::new();
    for scene in old {
        let poster = posters::path(scene);
        if !remaining.clone().any(|s| s == scene) {
            files.insert(poster);
        }
        for p in sources(scene).filter(|p| !used.contains(p)) {
            if !managed(p) {
                continue;
            }
            if p.parent() == Some(&store)
                && matches!(package::ext(p).as_str(), "mp4" | "pkg" | "webm")
            {
                files.insert(p.clone());
            }
            if p.parent() == Some(&cache) {
                unpacked.insert(p.clone());
            }
        }
    }
    if !unpacked.is_empty()
        && let Ok(entries) = fs::read_dir(&store)
    {
        for e in entries.flatten() {
            let p = e.path();
            if managed(&p)
                && package::ext(&p) == "zip"
                && !used.contains(&p)
                && let Some(out) = extracted(&p)
                && unpacked.contains(&out)
            {
                files.extend([p, out]);
            }
        }
    }
    let converted: Vec<_> = files
        .iter()
        .filter_map(|p| package::cache(p, "h264-aac-v2", "mp4").ok())
        .collect();
    files.extend(converted);
    for p in files {
        if !used.contains(&p) {
            let _ = fs::remove_file(p);
        }
    }
}
#[test]
fn shared_and_external() -> anyhow::Result<()> {
    let dir = data().join("Store");
    fs::create_dir_all(&dir)?;
    let p = dir.join("aaaaaaaaaaaaaaaa.mp4");
    let external = data().join("bbbbbbbbbbbbbbbb.mp4");
    for path in [&p, &external] {
        fs::write(path, b"media")?;
    }
    let mut scene = Scene::preset(0);
    scene.layers[0].source = Source::File(p.clone());
    let mut lib = Library::default();
    lib.scenes.push(scene.clone());
    release(&lib, &scene, None);
    assert!(p.exists());
    lib.scenes.pop();
    release(&lib, &scene, None);
    assert!(!p.exists());
    scene.layers[0].source = Source::File(external.clone());
    release(&lib, &scene, None);
    assert!(external.exists());
    Ok(())
}
#[test]
#[ignore = "offscreen D3D and ZIP fixture"]
fn cycles() -> anyhow::Result<()> {
    use windows::Win32::{Media::MediaFoundation::*, System::Com::*};
    let Some(root) = std::env::var_os("EVERENGINE_TEST_MEDIA") else {
        return Ok(());
    };
    let input = PathBuf::from(root).join("irbis.zip");
    if !input.is_file() {
        return Ok(());
    }
    unsafe {
        CoInitializeEx(None, COINIT_MULTITHREADED).ok()?;
        MFStartup(MF_VERSION, MFSTARTUP_FULL)?;
    }
    let dir = data().join("Store");
    fs::create_dir_all(&dir)?;
    let lib = Library::default();
    let count = std::env::var("EVERENGINE_CYCLES")
        .ok()
        .and_then(|n| n.parse::<usize>().ok())
        .unwrap_or(12);
    for i in 0..count {
        let p = dir.join(format!("{i:016x}.zip"));
        fs::copy(&input, &p)?;
        let scene = package::import(&p)?;
        let mut r = crate::render::Renderer::new(None, 800, 450, &scene)?;
        for j in 0..8 {
            r.draw(j as f32 / 30., 0)?;
            std::thread::sleep(std::time::Duration::from_millis(32));
        }
        drop(r);
        release(&lib, &scene, None);
        assert!(!p.exists() && sources(&scene).all(|p| !p.exists()));
        println!("released {i}");
    }
    unsafe {
        MFShutdown()?;
        CoUninitialize();
    }
    Ok(())
}
