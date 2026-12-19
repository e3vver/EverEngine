use crate::{
    model::{Scene, Source, data},
    package,
    render::Renderer,
    video::{self, QUIT},
};
use anyhow::{Result, bail};
use image::RgbaImage;
use std::{
    fs,
    hash::{DefaultHasher, Hash, Hasher},
    io::Cursor,
    path::PathBuf,
    sync::{
        atomic::Ordering,
        mpsc::{self, Receiver, Sender},
    },
    thread,
    time::{Duration, Instant},
};
use windows::Win32::{Media::MediaFoundation::*, System::Com::*};

pub const W: u32 = 288;
pub const H: u32 = 162;

pub fn path(scene: &Scene) -> PathBuf {
    let mut hash = DefaultHasher::new();
    "poster-2".hash(&mut hash);
    serde_json::to_vec(scene)
        .unwrap_or_default()
        .hash(&mut hash);
    for l in &scene.layers {
        if let Source::File(p) | Source::Tex(p, _) = &l.source
            && let Ok(meta) = fs::metadata(p)
        {
            meta.len().hash(&mut hash);
            meta.modified().ok().hash(&mut hash);
        }
    }
    data()
        .join("Cache")
        .join(format!("{:016x}.png", hash.finish()))
}
pub fn cache(scene: &Scene, img: &RgbaImage) -> Result<()> {
    let mut buf = Cursor::new(Vec::new());
    img.write_to(&mut buf, image::ImageFormat::Png)?;
    fs::create_dir_all(data().join("Cache"))?;
    package::atomic_write(&path(scene), buf.get_ref())
}
fn visible(img: &[u8]) -> bool {
    img.as_chunks::<4>()
        .0
        .iter()
        .step_by(7)
        .filter(|p| p[0].max(p[1]).max(p[2]) > 15)
        .take(16)
        .count()
        == 16
}
fn produce(scene: &Scene) -> Result<RgbaImage> {
    let mut r = Renderer::new(None, W, H, scene)?;
    let start = Instant::now();
    let mut best = None;
    let mut attempt = 0;
    r.seek(0.65);
    while start.elapsed() < Duration::from_secs(8) && !QUIT.load(Ordering::Relaxed) {
        if r.draw(0.65 + start.elapsed().as_secs_f32(), 0)? {
            let pixels = r.pixels()?;
            let good = visible(&pixels);
            best = RgbaImage::from_raw(W, H, pixels);
            if good || r.movie_frames == 0 {
                break;
            }
            attempt += 1;
            if attempt > 8 {
                break;
            }
            r.seek(1.7 * attempt as f32);
        }
        thread::sleep(Duration::from_millis(25));
    }
    if let Some(img) = best {
        Ok(img)
    } else {
        bail!("Нет кадра для миниатюры")
    }
}
pub struct Queue {
    send: Sender<Scene>,
    pub ready: Receiver<(Scene, RgbaImage)>,
}
impl Queue {
    pub fn new() -> Self {
        let (send, rx) = mpsc::channel::<Scene>();
        let (post, ready) = mpsc::channel();
        thread::spawn(move || {
            while let Ok(scene) = rx.recv() {
                if QUIT.load(Ordering::Relaxed) {
                    break;
                }
                let saved = path(&scene);
                let mut photo = if saved.is_file() {
                    image::open(&saved).ok().map(|img| img.into_rgba8())
                } else {
                    None
                };
                if photo.is_none() {
                    unsafe {
                        if CoInitializeEx(None, COINIT_MULTITHREADED).is_err() {
                            continue;
                        }
                        if MFStartup(MF_VERSION, MFSTARTUP_FULL).is_ok() {
                            photo = video::poster_only(|| produce(&scene)).ok();
                            let _ = MFShutdown();
                        }
                        CoUninitialize();
                    }
                    if photo.is_none()
                        && let Some(l) = scene.layers.first()
                        && let Source::File(p) = &l.source
                    {
                        photo = video::still(p).ok();
                    }
                    if let Some(img) = &photo {
                        let _ = cache(&scene, img);
                    }
                }
                if let Some(img) = photo
                    && post.send((scene, img)).is_err()
                {
                    break;
                }
            }
        });
        Self { send, ready }
    }
    pub fn request(&self, s: &Scene) {
        let _ = self.send.send(s.clone());
    }
}
