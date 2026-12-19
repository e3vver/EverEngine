use crate::model::*;
use crate::motion::{self, number, value, vector};
use anyhow::{Context, Result, bail, ensure};
use image::{GenericImageView, ImageReader};
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    fs::{self, File},
    hash::{DefaultHasher, Hash, Hasher},
    io::{Cursor, Read, Seek, SeekFrom, Write},
    path::{Path, PathBuf},
};

const LIMIT: u64 = 1024 * 1024 * 1024;
const JSON_LIMIT: u64 = 4 * 1024 * 1024;
pub const FORMATS: &[&str] = &[
    "mp4", "m4v", "mov", "mkv", "webm", "avi", "wmv", "asf", "mpg", "mpeg", "m2ts", "ts", "flv",
    "vob", "ogv", "3gp", "av1", "hevc", "mts", "gif", "mxf", "divx", "m2v", "f4v", "rmvb", "jpg",
    "jpeg", "png", "bmp", "webp", "tga", "pkg", "json", "zip",
];
pub fn ext(p: &Path) -> String {
    p.extension()
        .unwrap_or_default()
        .to_string_lossy()
        .to_lowercase()
}
pub const AUDIO: &[&str] = &["mp3", "wav", "aac", "m4a", "flac", "ogg", "wma"];
pub fn is_sound(path: &Path) -> bool {
    AUDIO.contains(&ext(path).as_str())
}
pub fn sound_file(s: &Source) -> Result<PathBuf> {
    let Source::Sound(p, key) = s else {
        bail!("Нет звука")
    };
    let Some(key) = key else {
        ensure!(is_sound(p) && p.is_file(), "Нет аудиофайла");
        return Ok(p.clone());
    };
    let path = Path::new(key);
    ensure!(is_sound(path) && safe(key), "Неизвестный тип звука");
    let out = cache(p, key, &ext(path))?;
    if !out.exists() {
        atomic_write(&out, &Package::open(p)?.read(key, 128 << 20)?)?;
    }
    Ok(out)
}
pub fn is_still(p: &Path) -> bool {
    matches!(
        ext(p).as_str(),
        "png" | "jpg" | "jpeg" | "bmp" | "webp" | "tga"
    )
}
fn stem(p: &Path) -> String {
    p.file_stem()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned()
}
fn safe(path: &str) -> bool {
    !path.is_empty()
        && path.len() <= 1024
        && !path.contains([':', '\0', '\\'])
        && path
            .split('/')
            .all(|c| !c.is_empty() && c != "." && c != ".." && !c.ends_with([' ', '.']))
}
pub fn cache(path: &Path, tag: &str, ext: &str) -> Result<PathBuf> {
    let mut id = DefaultHasher::new();
    path.hash(&mut id);
    tag.hash(&mut id);
    let meta = fs::metadata(path)?;
    meta.len().hash(&mut id);
    meta.modified()?.hash(&mut id);
    let dir = data().join("Cache");
    fs::create_dir_all(&dir)?;
    Ok(dir.join(format!("{:016x}.{ext}", id.finish())))
}
fn num(r: &mut impl Read) -> Result<u32> {
    let mut b = [0; 4];
    r.read_exact(&mut b)?;
    Ok(u32::from_le_bytes(b))
}
fn string(r: &mut impl Read) -> Result<String> {
    let n = num(r)?;
    ensure!(n <= 4096, "Слишком длинное имя");
    let mut bytes = vec![0; n as usize];
    r.read_exact(&mut bytes)?;
    Ok(String::from_utf8(bytes)?)
}
struct Package {
    file: File,
    entries: HashMap<String, (u64, u64)>,
}
impl Package {
    fn open(path: &Path) -> Result<Self> {
        let mut file = File::open(path)?;
        let len = file.metadata()?.len();
        let sig = string(&mut file)?;
        ensure!(
            sig.len() == 8
                && sig.starts_with("PKGV")
                && sig[4..].bytes().all(|c| c.is_ascii_digit()),
            "Неизвестный формат PKG"
        );
        let n = num(&mut file)?;
        ensure!((1..=32768).contains(&n), "Неверное число записей");
        let mut entries = HashMap::new();
        for _ in 0..n {
            let key = string(&mut file)?.replace('\\', "/");
            let pair = (num(&mut file)? as u64, num(&mut file)? as u64);
            ensure!(
                safe(&key) && entries.insert(key.to_lowercase(), pair).is_none(),
                "Некорректное имя в пакете"
            );
        }
        let base = file.stream_position()?;
        for (off, size) in entries.values_mut() {
            *off += base;
            ensure!(*off + *size <= len, "Пакет обрезан");
        }
        Ok(Self { file, entries })
    }
    fn read(&mut self, key: &str, max: u64) -> Result<Vec<u8>> {
        let &(off, len) = self
            .entries
            .get(&key.to_lowercase())
            .with_context(|| format!("В пакете нет {key}"))?;
        ensure!(len <= max, "Слишком большой ресурс {key}");
        self.file.seek(SeekFrom::Start(off))?;
        let mut bytes = vec![0; len as usize];
        self.file.read_exact(&mut bytes)?;
        Ok(bytes)
    }
    fn video(&mut self, key: &str) -> bool {
        let Some(&(off, len)) = self.entries.get(&key.to_lowercase()) else {
            return false;
        };
        len >= 26
            && self.file.seek(SeekFrom::Start(off + 22)).is_ok()
            && num(&mut self.file).is_ok_and(|flags| flags & 32 != 0)
    }
    fn json(&mut self, key: &str) -> Result<Value> {
        Ok(serde_json::from_slice(&self.read(key, JSON_LIMIT)?)?)
    }
}
pub enum Asset {
    Pixels {
        width: u32,
        height: u32,
        format: u32,
        bytes: Vec<u8>,
        crop: [f32; 2],
        frames: Vec<[f32; 7]>,
    },
    Movie(PathBuf),
}
fn bitmap(bytes: &[u8]) -> Result<Asset> {
    let mut reader = ImageReader::new(Cursor::new(bytes)).with_guessed_format()?;
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(16384);
    limits.max_image_height = Some(16384);
    limits.max_alloc = Some(384 << 20);
    reader.limits(limits);
    let img = reader.decode()?;
    let (width, height) = img.dimensions();
    ensure!(
        width as u64 * height as u64 <= 64_000_000,
        "Слишком большое изображение"
    );
    Ok(Asset::Pixels {
        width,
        height,
        format: 0,
        bytes: img.into_rgba8().into_raw(),
        crop: [1.; 2],
        frames: vec![],
    })
}
fn sheet(bytes: &[u8], w: u32, h: u32) -> Option<Vec<[f32; 7]>> {
    let pos = bytes.windows(9).rposition(|b| b == b"TEXS0003\0")?;
    let mut r = Cursor::new(&bytes[pos + 9..]);
    let n = num(&mut r).ok()?;
    if !(1..=4096).contains(&n) {
        return None;
    }
    num(&mut r).ok()?;
    num(&mut r).ok()?;
    let mut frames = Vec::with_capacity(n as usize);
    let mut end = 0.;
    for _ in 0..n {
        if num(&mut r).ok()? != 0 {
            return None;
        }
        let mut frame = [0.; 7];
        for v in &mut frame {
            *v = f32::from_bits(num(&mut r).ok()?);
            if !v.is_finite() {
                return None;
            }
        }
        end += frame[0].clamp(0.001, 600.);
        frame[0] = end;
        for i in [1, 3, 5] {
            frame[i] /= w as f32;
            frame[i + 1] /= h as f32;
        }
        frames.push(frame);
    }
    Some(frames)
}
fn tex(path: &Path, name: &str, bytes: &[u8]) -> Result<Asset> {
    let mut r = Cursor::new(bytes);
    let mut header = [0; 18];
    r.read_exact(&mut header)?;
    ensure!(
        &header[..4] == b"TEXV" && &header[9..13] == b"TEXI",
        "Неизвестный TEX"
    );
    let format = num(&mut r)?;
    let flags = num(&mut r)?;
    let _canvas = (num(&mut r)?, num(&mut r)?);
    let (vw, vh) = (num(&mut r)?, num(&mut r)?);
    num(&mut r)?;
    let mut block = [0; 9];
    r.read_exact(&mut block)?;
    ensure!(
        &block[..4] == b"TEXB" && (b'1'..=b'4').contains(&block[7]),
        "Версия TEXB не поддерживается"
    );
    num(&mut r)?;
    if block[7] >= b'3' {
        num(&mut r)?;
    }
    if block[7] >= b'4' {
        num(&mut r)?;
    }
    ensure!(num(&mut r)? > 0, "Нет текстур");
    let (w, h) = (num(&mut r)?, num(&mut r)?);
    ensure!(
        (1..=16384).contains(&w) && (1..=16384).contains(&h),
        "Недопустимый размер TEX"
    );
    let (compressed, raw) = if block[7] >= b'2' {
        (num(&mut r)?, num(&mut r)?)
    } else {
        (0, 0)
    };
    let n = num(&mut r)? as usize;
    let at = r.position() as usize;
    let src = bytes.get(at..at + n).context("Обрезан TEX")?;
    let decoded;
    let b = if compressed == 1 {
        ensure!(raw <= 384 << 20, "TEX превышает лимит");
        decoded = lz4_flex::block::decompress(src, raw as usize)?;
        ensure!(decoded.len() == raw as usize, "Неполный блок LZ4");
        decoded.as_slice()
    } else {
        src
    };
    if flags & 32 != 0 || b.get(4..8) == Some(b"ftyp") {
        let out = cache(path, name, "mp4")?;
        if !out.exists() {
            atomic_write(&out, b)?;
        }
        return Ok(Asset::Movie(out));
    }
    if image::guess_format(b).is_ok() {
        return bitmap(b);
    }
    let count = match format {
        4 | 6 | 7 => w.div_ceil(4) * h.div_ceil(4) * if format == 7 { 8 } else { 16 },
        0 => w * h * 4,
        8 => w * h * 2,
        9 => w * h,
        _ => bail!("Неизвестный формат TEX {format}"),
    };
    ensure!(b.len() == count as usize, "Повреждён буфер TEX");
    Ok(Asset::Pixels {
        width: w,
        height: h,
        format,
        bytes: b.to_vec(),
        frames: if flags & 4 != 0 {
            sheet(bytes, w, h).unwrap_or_default()
        } else {
            vec![]
        },
        crop: [
            (vw as f32 / w as f32).min(1.),
            (vh as f32 / h as f32).min(1.),
        ],
    })
}
pub fn asset(source: &Source) -> Result<Asset> {
    match source {
        Source::File(p) if is_still(p) => {
            ensure!(fs::metadata(p)?.len() < 384 << 20, "Файл слишком большой");
            if ext(p) == "tga" {
                let img = ImageReader::open(p)?.decode()?.into_rgba8();
                return Ok(Asset::Pixels {
                    width: img.width(),
                    height: img.height(),
                    format: 0,
                    bytes: img.into_raw(),
                    crop: [1.; 2],
                    frames: vec![],
                });
            }
            bitmap(&fs::read(p)?)
        }
        Source::File(p) => Ok(Asset::Movie(p.clone())),
        Source::Tex(p, key) => tex(p, key, &Package::open(p)?.read(key, LIMIT)?),
        _ => bail!("Слой не содержит файл"),
    }
}
pub fn upgrade_effects(lib: &mut crate::model::Library) {
    let mut cache = std::collections::HashMap::new();
    for scene in lib
        .scenes
        .iter_mut()
        .chain(lib.originals.values_mut())
        .chain(lib.active.iter_mut())
    {
        if !scene.imported {
            continue;
        }
        let Some(file) = scene.layers.iter().find_map(|l| match &l.source {
            Source::Tex(p, _) => Some(p.clone()),
            _ => None,
        }) else {
            continue;
        };
        let Some(fresh) = cache
            .entry(file.clone())
            .or_insert_with(|| from_pkg(&file, None).ok())
            .as_ref()
        else {
            continue;
        };
        let mut available: Vec<_> = fresh.layers.iter().collect();
        for layer in &mut scene.layers {
            let Some(i) = available
                .iter()
                .position(|new| new.name == layer.name && new.source == layer.source)
            else {
                continue;
            };
            let new = available.remove(i);
            if let Some(e) = &new.motion.emitter
                && layer.motion.emitter.is_some()
            {
                if layer.size == 128. && new.size > 128. {
                    layer.size = new.size;
                }
                layer.motion.emitter = Some(e.clone());
            }
            let mut passes = new.motion.passes.clone();
            let mut prior = layer.motion.passes.clone();
            for pass in &mut passes {
                if let Some(i) = prior
                    .iter()
                    .position(|old| old.kind == pass.kind && old.mask == pass.mask)
                {
                    pass.gain = prior.remove(i).gain;
                }
            }
            layer.motion.passes = passes;
        }
    }
}
fn from_pkg(path: &Path, title: Option<&str>) -> Result<Scene> {
    let mut pkg = Package::open(path)?;
    if pkg.entries.contains_key("everengine.json") {
        let mut scene: Scene = serde_json::from_slice(&pkg.read("everengine.json", JSON_LIMIT)?)?;
        scene.validate()?;
        for layer in &mut scene.layers {
            layer.glsl_enabled = false;
            if let Some((file, key)) = layer
                .motion
                .emitter
                .as_mut()
                .and_then(|e| e.material.texture.as_mut())
            {
                ensure!(
                    safe(key)
                        && key.ends_with(".tex")
                        && pkg.entries.contains_key(&key.to_lowercase()),
                    "Нет текстуры частиц"
                );
                *file = path.to_owned();
            }
            match &mut layer.source {
                Source::File(_) | Source::Sound(_, None) => bail!("Внешний путь в пакете"),
                Source::Sound(p, Some(key)) => {
                    ensure!(
                        safe(key)
                            && is_sound(Path::new(key))
                            && pkg.entries.contains_key(&key.to_lowercase()),
                        "Нет звука {key}"
                    );
                    *p = path.to_owned();
                }
                Source::Tex(p, key) => {
                    ensure!(
                        pkg.entries.contains_key(&key.to_lowercase()) && key.ends_with(".tex"),
                        "Нет ресурса {key}"
                    );
                    *p = path.to_owned();
                    layer.has_video = pkg.video(key);
                }
                _ => {}
            }
        }
        return Ok(scene);
    }
    let sc = pkg.json("scene.json")?;
    let canvas = &sc["general"]["orthogonalprojection"];
    let w = canvas["width"].as_f64().unwrap_or(1920.) as f32;
    let h = canvas["height"].as_f64().unwrap_or(1080.) as f32;
    ensure!(w > 0. && h > 0., "Пустая сцена");
    let mut layers: Vec<Layer> = vec![];
    let objects = sc["objects"]
        .as_array()
        .context("Нет объектов в scene.json")?;
    ensure!(objects.len() <= 4096, "Слишком много объектов");
    let ids: HashMap<_, _> = objects
        .iter()
        .filter_map(|o| Some((o["id"].as_u64()?, o)))
        .collect();
    let general = &sc["general"];
    let camera = if value(&general["cameraparallax"]) == true {
        number(&general["cameraparallaxamount"], 0.5)
            * number(&general["cameraparallaxmouseinfluence"], 0.5)
    } else {
        0.
    };
    let has_mask = |pkg: &Package, k: &str| pkg.entries.contains_key(&k.to_lowercase());
    for o in objects {
        let name = o["name"].as_str().unwrap_or("Слой");
        let n = name.to_lowercase();
        let sound = value(&o["sound"]);
        if let Some(key) = sound.as_str().or_else(|| sound[0].as_str()) {
            let key = key.replace('\\', "/");
            if is_sound(Path::new(&key)) && pkg.entries.contains_key(&key.to_lowercase()) {
                layers.push(Layer {
                    name: name.into(),
                    source: Source::Sound(path.to_owned(), Some(key)),
                    visible: value(&o["visible"]).as_bool().unwrap_or(true),
                    volume: (number(&o["volume"], 1.) * 100.).clamp(0., 100.) as u8,
                    ..Layer::default()
                });
            }
            continue;
        }
        if o["image"] == "models/util/fullscreenlayer.json"
            && value(&o["visible"]).as_bool() != Some(false)
            && o["effects"].as_array().is_some_and(|a| {
                a.iter().any(|e| {
                    e["file"]
                        .as_str()
                        .is_some_and(|n| n.ends_with("/ascii_art_converter/effect.json"))
                })
            })
        {
            for prev in &mut layers {
                if matches!(prev.source, Source::Tex(..)) {
                    prev.motion.effects(o, |k| has_mask(&pkg, k));
                }
            }
            continue;
        }
        let mut layer = if o["effects"].as_array().is_some_and(|a| {
            a.iter()
                .any(|e| e["file"] == "effects/lightshafts/effect.json")
        }) && o["size"].is_null()
        {
            Layer {
                style: 5,
                ..Layer::default()
            }
        } else if let Some(model) = o["image"].as_str() {
            let Ok(m) = pkg.json(model) else { continue };
            let Some(mat) = m["material"].as_str() else {
                continue;
            };
            let Ok(mat) = pkg.json(mat) else { continue };
            let Some(img) = mat["passes"][0]["textures"][0].as_str() else {
                continue;
            };
            let key = format!("materials/{img}.tex");
            if !pkg.entries.contains_key(&key.to_lowercase()) {
                continue;
            }
            Layer {
                has_video: pkg.video(&key),
                volume: (number(&o["volume"], 1.) * 100.).clamp(0., 100.) as u8,
                source: Source::Tex(path.to_owned(), key),
                ..Layer::default()
            }
        } else if let Some(pt) = o["particle"].as_str() {
            let style = if pt.contains("rain") {
                2
            } else if n.contains("heart") {
                3
            } else if pt.contains("ember") {
                1
            } else {
                0
            };
            Layer::particles(style)
        } else if !o["text"].is_null()
            && matches!(n.replace(' ', "").as_str(), "clock" | "date" | "day")
        {
            Layer {
                source: Source::Clock(if n.replace(' ', "") == "clock" {
                    0
                } else if n == "date" {
                    1
                } else {
                    2
                }),
                ..Layer::default()
            }
        } else {
            continue;
        };
        layer.name = name.into();
        let [mut x, mut y] = vector(&o["origin"], [w * 0.5, h * 0.5]);
        let [mut sx, mut sy] = vector(&o["scale"], [1., 1.]);
        let [a, b] = vector(&o["size"], [w, h]);
        let mut angle = vector(&o["angles"], [0.; 3])[2];
        layer.alpha = number(&o["alpha"], 1.) * 100.;
        layer.visible = value(&o["visible"]).as_bool().unwrap_or(true);
        layer.color = vector(&o["color"], [1.; 3]);
        layer.motion.effects(o, |k| has_mask(&pkg, k));
        layer.motion.tracks(o, w, h);
        let mut parent = o["parent"].as_u64();
        for _ in 0..16 {
            let Some(p) = parent.and_then(|id| ids.get(&id)) else {
                break;
            };
            let [px, py] = vector(&p["origin"], [w * 0.5, h * 0.5]);
            let [ux, uy] = vector(&p["scale"], [1.; 2]);
            let theta = vector(&p["angles"], [0.; 3])[2];
            let (sin, cos) = theta.sin_cos();
            (x, y) = (
                px + x * ux * cos - y * uy * sin,
                py + x * ux * sin + y * uy * cos,
            );
            sx *= ux;
            sy *= uy;
            angle += theta;
            layer.visible &= value(&p["visible"]).as_bool().unwrap_or(true);
            if p["image"].as_str().is_some_and(|s| s.contains("compose")) {
                layer.alpha *= number(&p["alpha"], 1.);
                if matches!(layer.source, Source::Tex(..)) {
                    layer.motion.effects(p, |k| has_mask(&pkg, k))
                }
            }
            parent = p["parent"].as_u64();
        }
        let align = o["alignment"].as_str().unwrap_or_default();
        if align.contains("left") {
            x += a * sx / 2.
        } else if align.contains("right") {
            x -= a * sx / 2.
        }
        if align.contains("bottom") {
            y += b * sy / 2.
        } else if align.contains("top") {
            y -= b * sy / 2.
        }
        layer.x = (x / w - 0.5) * 100.;
        layer.y = (0.5 - y / h) * 100.;
        layer.width = a * sx / w;
        layer.height = b * sy / h;
        layer.angle = -angle.to_degrees();
        layer.motion.parallax = vector(&o["parallaxDepth"], [0.; 2]).map(|v| v * camera);
        if let Some(pt) = o["particle"].as_str() {
            let def = pkg.json(pt).unwrap_or_default();
            if def["emitter"][0].is_null() {
                continue;
            }
            motion::emitter(&mut layer, o, &def, [w, h], [sx, sy]);
            let mat = def["material"]
                .as_str()
                .and_then(|key| pkg.json(key).ok())
                .unwrap_or_default();
            let pass = &mat["passes"][0];
            let tex = pass["textures"][0].as_str().unwrap_or_default();
            let key = format!("materials/{tex}.tex");
            let m = &mut layer.motion.emitter.as_mut().unwrap().material;
            m.additive = pass["blending"] == "additive";
            m.brightness = number(
                &pass["constantshadervalues"]["ui_editor_properties_overbright"],
                1.,
            )
            .clamp(0., 20.);
            if pkg.entries.contains_key(&key.to_lowercase()) {
                m.texture = Some((path.to_owned(), key));
            }
            m.shape = if tex.contains("light_shafts") || pt.contains("light_shafts") {
                1
            } else if tex.contains("chromaticdot") || pt.contains("snowflat") {
                2
            } else if tex.ends_with("/halo") {
                3
            } else {
                0
            };
        }
        if !matches!(layer.source, Source::Tex(..)) {
            layer.motion.passes.retain(|p| p.mask.is_none());
        }
        layers.push(layer);
    }
    ensure!(
        layers.iter().any(|l| matches!(l.source, Source::Tex(..))),
        "Нет поддерживаемых текстур в сцене"
    );
    let scene = Scene {
        name: title.map(String::from).unwrap_or_else(|| stem(path)),
        duration: 15.,
        aspect: w / h,
        layers,
        imported: true,
    };
    scene.validate()?;
    Ok(scene)
}
pub fn atomic_write(path: &Path, bytes: &[u8]) -> Result<()> {
    let mut tmp = tempfile::NamedTempFile::new_in(path.parent().context("Нет папки")?)?;
    tmp.write_all(bytes)?;
    tmp.flush()?;
    tmp.persist(path)?;
    Ok(())
}
pub fn preview(path: &Path) -> Result<Option<image::RgbaImage>> {
    let mut bytes = Vec::new();
    if ext(path) == "zip" {
        let mut archive = zip::ZipArchive::new(File::open(path)?)?;
        let item = archive
            .file_names()
            .find(|k| {
                k.rsplit('/')
                    .next()
                    .is_some_and(|s| matches!(s, "preview.jpg" | "preview.png" | "preview.gif"))
            })
            .map(str::to_owned);
        if let Some(key) = item {
            archive
                .by_name(&key)?
                .take(8 << 20)
                .read_to_end(&mut bytes)?;
        }
    } else if matches!(ext(path).as_str(), "json" | "pkg") {
        for name in ["preview.jpg", "preview.png", "preview.gif"] {
            let p = path.with_file_name(name);
            if p.is_file() && fs::symlink_metadata(&p)?.is_file() {
                File::open(p)?.take(8 << 20).read_to_end(&mut bytes)?;
                break;
            }
        }
    }
    if bytes.is_empty() {
        return Ok(None);
    }
    let Asset::Pixels {
        width,
        height,
        bytes,
        ..
    } = bitmap(&bytes)?
    else {
        return Ok(None);
    };
    let img = image::RgbaImage::from_raw(width, height, bytes).context("Неверное превью")?;
    Ok(Some(image::imageops::thumbnail(&img, 288, 162)))
}
fn project(path: &Path) -> Result<Scene> {
    ensure!(
        fs::metadata(path)?.len() <= JSON_LIMIT,
        "Слишком большой JSON"
    );
    let m: Value = serde_json::from_slice(&fs::read(path)?)?;
    let title = m["title"].as_str();
    let dir = path.parent().context("Нет папки")?;
    match m["type"].as_str() {
        Some("scene") => from_pkg(&dir.join("scene.pkg"), title),
        Some("video") => {
            let rel = m["file"]
                .as_str()
                .context("Нет пути к видео")?
                .replace('\\', "/");
            ensure!(safe(&rel), "Недопустимый путь к видео");
            let p = dir.join(rel);
            ensure!(
                p.canonicalize()?.starts_with(dir.canonicalize()?),
                "Выход за пределы проекта"
            );
            let mut s = media(&p)?;
            if let Some(t) = title {
                s.name = t.to_string()
            }
            Ok(s)
        }
        _ => bail!("Поддерживаются проекты video и scene"),
    }
}
fn archive(path: &Path) -> Result<Scene> {
    let mut z = zip::ZipArchive::new(File::open(path)?)?;
    ensure!(z.len() < 10000, "Слишком много файлов в ZIP");
    let mut files = Vec::new();
    for index in 0..z.len() {
        let f = z.by_index_raw(index)?;
        let key = f.name().replace('\\', "/");
        if !f.is_file()
            || f.is_symlink()
            || !safe(&key)
            || key.starts_with("__MACOSX/")
            || f.size() == 0
        {
            continue;
        }
        let suffix = ext(Path::new(&key));
        if FORMATS.contains(&suffix.as_str()) && !is_still(Path::new(&key)) && suffix != "zip" {
            files.push((index, key, f.size()));
        }
    }
    let leaf = |key: &str, name: &str| {
        key.rsplit('/')
            .next()
            .is_some_and(|s| s.eq_ignore_ascii_case(name))
    };
    let mut title = None;
    let mut selected = None;
    if let Some((index, key, size)) = files
        .iter()
        .filter(|(_, key, size)| leaf(key, "project.json") && *size <= JSON_LIMIT)
        .min_by_key(|(_, key, _)| key.matches('/').count())
    {
        let mut bytes = Vec::with_capacity(*size as usize);
        z.by_index(*index)?
            .take(JSON_LIMIT + 1)
            .read_to_end(&mut bytes)?;
        if let Ok(doc) =
            serde_json::from_slice::<Value>(bytes.strip_prefix(&[239, 187, 191]).unwrap_or(&bytes))
        {
            title = doc["title"].as_str().map(str::to_string);
            let name = match doc["type"].as_str() {
                Some("video") => doc["file"].as_str(),
                Some("scene") => Some("scene.pkg"),
                _ => None,
            };
            if let Some(field) = name {
                let field = field.replace('\\', "/");
                let field = field.strip_prefix("./").unwrap_or(&field);
                ensure!(safe(field), "Недопустимый путь проекта в ZIP");
                let wanted = format!("{}{field}", &key[..key.len() - 12]);
                selected = files.iter().find(|(_, k, _)| {
                    k.eq_ignore_ascii_case(&wanted) && ext(Path::new(k)) != "json"
                });
            }
        }
    }
    let (index, key, size) = selected
        .or_else(|| {
            files
                .iter()
                .filter(|(_, k, _)| ext(Path::new(k)) != "json")
                .max_by_key(|(_, k, size)| {
                    let path = Path::new(k);
                    let lower = stem(path).to_lowercase();
                    let preview = ["preview", "thumb", "teaser", "sample", "demo", "превью"]
                        .iter()
                        .any(|p| lower.starts_with(p));
                    let rank = if leaf(k, "scene.pkg") {
                        4
                    } else if ext(path) == "pkg" {
                        3
                    } else if preview {
                        1
                    } else {
                        2
                    };
                    (rank, *size)
                })
        })
        .context("В ZIP нет видео или сцены PKG")?;
    ensure!(*size <= LIMIT, "Файл в ZIP превышает 1 ГиБ");
    let suffix = ext(Path::new(key));
    let out = cache(path, &format!("zip-{index}-{key}"), &suffix)?;
    if !fs::metadata(&out).is_ok_and(|m| m.len() == *size) {
        let mut zf = z.by_index(*index)?;
        let mut tmp = tempfile::NamedTempFile::new_in(out.parent().unwrap())?;
        let len = std::io::copy(&mut zf.by_ref().take(*size + 1), &mut tmp)?;
        ensure!(len == *size, "Ошибка размера ZIP");
        tmp.persist(&out)?;
    }
    if suffix == "pkg" {
        from_pkg(&out, title.as_deref())
    } else {
        let mut s = media(&out)?;
        s.name = title.unwrap_or_else(|| stem(path));
        Ok(s)
    }
}
pub fn media(path: &Path) -> Result<Scene> {
    let suffix = ext(path);
    ensure!(
        path.is_file()
            && FORMATS.contains(&suffix.as_str())
            && !matches!(suffix.as_str(), "pkg" | "json" | "zip"),
        "Выберите видео или изображение"
    );
    Ok(Scene::new(
        stem(path),
        Layer {
            source: Source::File(path.into()),
            has_video: !is_still(path),
            name: stem(path),
            ..Layer::default()
        },
    ))
}
pub fn import(path: &Path) -> Result<Scene> {
    match ext(path).as_str() {
        "pkg" => {
            let meta = path.with_file_name("project.json");
            let name = if stem(path) == "scene"
                && fs::metadata(&meta).is_ok_and(|m| m.len() <= JSON_LIMIT)
            {
                fs::read(meta)
                    .ok()
                    .and_then(|b| serde_json::from_slice::<Value>(&b).ok())
                    .and_then(|v| v["title"].as_str().map(String::from))
            } else {
                None
            };
            from_pkg(path, name.as_deref())
        }
        "zip" => archive(path),
        "json" => project(path),
        _ => media(path),
    }
}
pub fn gather(path: &Path, items: &mut Vec<PathBuf>, depth: u8) {
    if depth > 4 || items.len() >= 256 {
        return;
    }
    if path.is_file() {
        if FORMATS.contains(&ext(path).as_str()) {
            items.push(path.into())
        }
        return;
    }
    let project = path.join("project.json");
    if project.is_file() {
        items.push(project);
        return;
    }
    if let Ok(files) = fs::read_dir(path) {
        for f in files.flatten().take(2048) {
            if f.file_type().is_ok_and(|t| !t.is_symlink()) {
                gather(&f.path(), items, depth + 1)
            }
        }
    }
}

fn push_num(w: &mut impl Write, n: u32) -> Result<()> {
    w.write_all(&n.to_le_bytes())?;
    Ok(())
}
fn push_str(w: &mut impl Write, s: &str) -> Result<()> {
    push_num(w, s.len() as u32)?;
    w.write_all(s.as_bytes())?;
    Ok(())
}
fn wrap(w: u32, h: u32, video: bool, size: u32) -> Result<Vec<u8>> {
    let mut b = b"TEXV0005\0TEXI0001\0".to_vec();
    for x in [0, if video { 34 } else { 2 }, w, h, w, h, 0] {
        push_num(&mut b, x)?;
    }
    b.extend(b"TEXB0004\0");
    for x in [1, if video { u32::MAX } else { 13 }, 0, 1, w, h, 0, 0, size] {
        push_num(&mut b, x)?;
    }
    Ok(b)
}
struct Writer {
    stream: File,
    index: Vec<(String, u32, u32)>,
}
impl Writer {
    fn add(&mut self, key: &str, head: &[u8], reader: &mut impl Read) -> Result<()> {
        let at = self.stream.stream_position()?;
        self.stream.write_all(head)?;
        std::io::copy(&mut reader.take(LIMIT + 1), &mut self.stream)?;
        let end = self.stream.stream_position()?;
        ensure!(end <= LIMIT, "Пакет превышает 1 ГиБ");
        self.index.push((key.into(), at as u32, (end - at) as u32));
        Ok(())
    }
    fn json(&mut self, key: &str, value: &impl serde::Serialize) -> Result<()> {
        let bytes = serde_json::to_vec(value)?;
        ensure!(bytes.len() as u64 <= JSON_LIMIT, "Слишком большой проект");
        self.add(key, &[], &mut bytes.as_slice())
    }
    fn finish(mut self, path: &Path) -> Result<()> {
        let mut out = tempfile::NamedTempFile::new_in(path.parent().unwrap())?;
        push_str(&mut out, "PKGV0024")?;
        push_num(&mut out, self.index.len() as u32)?;
        for (k, o, l) in self.index {
            push_str(&mut out, &k)?;
            push_num(&mut out, o)?;
            push_num(&mut out, l)?;
        }
        self.stream.rewind()?;
        std::io::copy(&mut self.stream, &mut out)?;
        out.flush()?;
        out.persist(path)?;
        Ok(())
    }
}
pub fn export(scene: &Scene, path: &Path, cover: Option<&[u8]>) -> Result<()> {
    scene.validate()?;
    ensure!(ext(path) == "pkg", "Выберите файл .pkg");
    let mut out = Writer {
        stream: tempfile::tempfile_in(path.parent().context("Нет папки")?)?,
        index: vec![],
    };
    let mut local = scene.clone();
    let mut objects = vec![];
    let mut has_image = false;
    let mut add_image = |out: &mut Writer, id: usize, base: &str, layer: &Layer| -> Result<()> {
        let mat = format!("materials/{base}.json");
        let model = format!("models/{base}.json");
        out.json(&mat,&json!({"passes":[{"shader":"genericimage4","blending":"translucent","cullmode":"nocull","depthtest":"disabled","depthwrite":"disabled","textures":[base]}]}))?;
        out.json(&model, &json!({"material":mat,"autosize":true}))?;
        let w = 1080. * scene.aspect;
        objects.push(json!({"id":id+1,"image":model,"name":layer.name,"visible":layer.visible,"alpha":layer.alpha*0.01,
            "origin":format!("{} {} 0",w*(0.5+layer.x*0.01),1080.*(0.5-layer.y*0.01)),
            "size":format!("{} {}",w*layer.width,1080.*layer.height),
            "scale":format!("{} {} 1",layer.zoom*0.01,layer.zoom*0.01),
            "angles":format!("0 0 {}",-layer.angle.to_radians())
        }));
        Ok(())
    };
    for (i, l) in local.layers.iter_mut().enumerate() {
        let base = format!("ever_{i}");
        let key = format!("materials/{base}.tex");
        if let Some((file, name)) = l
            .motion
            .emitter
            .as_mut()
            .and_then(|e| e.material.texture.as_mut())
        {
            let bytes = Package::open(file)?.read(name, LIMIT)?;
            *name = format!("materials/{base}_sprite.tex");
            out.add(name, &[], &mut bytes.as_slice())?;
            file.clear();
        }
        match &l.source {
            Source::Sound(..) => {
                let file = sound_file(&l.source)?;
                ensure!(
                    fs::metadata(&file)?.len() <= 128 << 20,
                    "Звук превышает 128 МиБ"
                );
                let sound = format!("sounds/{base}.{}", ext(&file));
                out.add(&sound, &[], &mut File::open(file)?)?;
                l.source = Source::Sound(PathBuf::new(), Some(sound));
                continue;
            }
            Source::File(p) if is_still(p) => {
                let img = ImageReader::open(p)?.decode()?;
                let mut png = Cursor::new(Vec::new());
                img.write_to(&mut png, image::ImageFormat::Png)?;
                out.add(
                    &key,
                    &wrap(img.width(), img.height(), false, png.get_ref().len() as u32)?,
                    &mut png.into_inner().as_slice(),
                )?;
            }
            Source::File(p) => {
                let file = if matches!(ext(p).as_str(), "mp4" | "mov" | "m4v") {
                    p.clone()
                } else {
                    crate::video::as_mp4(p)?
                };
                let mut src = File::open(&file)?;
                let len = src.metadata()?.len();
                ensure!(len < LIMIT, "Видео превышает 1 ГиБ");
                out.add(&key, &wrap(1920, 1080, true, len as u32)?, &mut src)?;
            }
            Source::Tex(p, item) => {
                let mut pkg = Package::open(p)?;
                for (j, pass) in l.motion.passes.iter_mut().enumerate() {
                    if let Some(mask) = &mut pass.mask {
                        let &(at, len) = pkg
                            .entries
                            .get(&mask.to_lowercase())
                            .context("Не найдена маска")?;
                        pkg.file.seek(SeekFrom::Start(at))?;
                        *mask = format!("materials/{base}_mask_{j}.tex");
                        out.add(mask, &[], &mut (&mut pkg.file).take(len))?;
                    }
                }
                let &(at, len) = pkg
                    .entries
                    .get(&item.to_lowercase())
                    .context("Не найдена текстура")?;
                pkg.file.seek(SeekFrom::Start(at))?;
                out.add(&key, &[], &mut pkg.file.take(len))?;
            }
            _ => continue,
        }
        l.source = Source::Tex(PathBuf::new(), key);
        add_image(&mut out, i, &base, l)?;
        has_image = true;
    }
    if !has_image {
        let bytes = cover.context("Дождитесь первого кадра")?;
        let mut png = Cursor::new(Vec::new());
        image::write_buffer_with_format(
            &mut png,
            bytes,
            crate::runtime::PREVIEW_W,
            crate::runtime::PREVIEW_H,
            image::ColorType::Rgba8,
            image::ImageFormat::Png,
        )?;
        out.add(
            "materials/cover.tex",
            &wrap(
                crate::runtime::PREVIEW_W,
                crate::runtime::PREVIEW_H,
                false,
                png.get_ref().len() as u32,
            )?,
            &mut png.into_inner().as_slice(),
        )?;
        add_image(
            &mut out,
            0,
            "cover",
            &Layer {
                name: scene.name.clone(),
                ..Layer::default()
            },
        )?;
    }
    out.json("everengine.json", &local)?;
    out.json("scene.json",&json!({"camera":{"center":"0 0 -1","eye":"0 0 0","up":"0 1 0"},
        "general":{"orthogonalprojection":{"width":(1080.*scene.aspect) as u32,"height":1080}},"objects":objects}))?;
    out.finish(path)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn fixture(path: &Path, entries: &[(&str, &[u8])]) -> Result<()> {
        let mut archive = zip::ZipWriter::new(File::create(path)?);
        for (name, data) in entries {
            archive.start_file(*name, zip::write::SimpleFileOptions::default())?;
            archive.write_all(data)?;
        }
        archive.finish()?;
        Ok(())
    }
    #[test]
    fn zip_wallpapers() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let file = dir.path().join("nested.zip");
        fixture(
            &file,
            &[
                ("folder/preview.mp4", b"very long preview"),
                ("folder/Video.MP4", b"film"),
                ("setup.exe", b"excluded"),
            ],
        )?;
        let scene = import(&file)?;
        let Source::File(p) = &scene.layers[0].source else {
            panic!()
        };
        assert_eq!(fs::read(p)?, b"film");
        let file = dir.path().join("with-project.zip");
        fixture(
            &file,
            &[
                (
                    "sub/PROJECT.JSON",
                    br#"{"type":"video","title":"Forest","file":"a.webm"}"#,
                ),
                ("sub/A.WEBM", b"webm"),
                ("b.mp4", b"larger movie"),
            ],
        )?;
        let scene = import(&file)?;
        assert_eq!(scene.name, "Forest");
        let Source::File(p) = &scene.layers[0].source else {
            panic!()
        };
        assert_eq!(fs::read(p)?, b"webm");
        let path = dir.path().join("a.pkg");
        let original = Scene::preset(3);
        export(
            &original,
            &path,
            Some(&vec![
                0;
                (crate::runtime::PREVIEW_W * crate::runtime::PREVIEW_H * 4)
                    as usize
            ]),
        )?;
        let file = dir.path().join("pkg.zip");
        fixture(
            &file,
            &[
                ("deep/SCENE.PKG", &fs::read(path)?),
                ("teaser.mp4", b"trailer"),
            ],
        )?;
        assert_eq!(import(&file)?, original);
        let file = dir.path().join("bad.zip");
        fixture(&file, &[("../bad.mp4", b"broken"), ("helper.exe", b"x")])?;
        assert!(import(&file).is_err());
        Ok(())
    }
    #[test]
    fn bad_paths() {
        for p in [
            "../secret",
            "d:/tmp",
            "/bin",
            "a\\b",
            "x/./a",
            "file:stream",
            "../../..",
            "a/.. /b",
        ] {
            assert!(!safe(p))
        }
        assert!(safe("materials/风景 1.tex"));
    }
    #[test]
    fn rejects_truncated() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("broken.pkg");
        for b in [
            &b"\x08\0\0\0PKGV0024\x01\0\0\0"[..],
            &u32::MAX.to_le_bytes(),
            b"",
        ] {
            fs::write(&p, b).unwrap();
            assert!(import(&p).is_err());
        }
        assert!(tex(&p, "x", b"TEX").is_err());
    }
    #[test]
    fn roundtrip() -> Result<()> {
        let d = tempfile::tempdir()?;
        let p = d.path().join("image.png");
        image::save_buffer(&p, &[17, 23, 42, 255], 1, 1, image::ColorType::Rgba8)?;
        let mut s = media(&p)?;
        let mut part = Layer::particles(3);
        part.add_key(1.);
        part.zoom = 140.;
        part.add_key(4.);
        s.layers.push(part);
        let path = d.path().join("обои.pkg");
        export(&s, &path, None)?;
        fs::remove_file(p)?;
        let opened = import(&path)?;
        assert_eq!(opened.layers[1], s.layers[1]);
        assert!(!String::from_utf8_lossy(&fs::read(&path)?).contains("Users"));
        let Asset::Pixels { bytes, .. } = asset(&opened.layers[0].source)? else {
            panic!()
        };
        assert_eq!(bytes, [17, 23, 42, 255]);
        Ok(())
    }
    #[test]
    fn rejects_external_reference() -> Result<()> {
        let d = tempfile::tempdir()?;
        let path = d.path().join("unsafe.pkg");
        let mut w = Writer {
            stream: tempfile::tempfile()?,
            index: vec![],
        };
        let scene = Scene::new(
            "x".into(),
            Layer {
                source: Source::File("C:/tmp/file.mp4".into()),
                ..Layer::default()
            },
        );
        w.json("everengine.json", &scene)?;
        w.finish(&path)?;
        assert!(import(&path).is_err());
        Ok(())
    }
}
