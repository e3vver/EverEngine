use crate::{
    desktop::{self, Desktop},
    model::*,
    render::Renderer,
    video::QUIT,
};
use anyhow::Result;
use std::{
    io::Write,
    sync::{
        Arc, Mutex,
        atomic::Ordering,
        mpsc::{self, Receiver, Sender, TryRecvError},
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};
use windows::Win32::{Media::MediaFoundation::*, System::Com::*};

pub struct Frame {
    pub rgba: Vec<u8>,
    pub seconds: f32,
    pub focused: bool,
    pub revision: u64,
}
#[derive(Clone, Default)]
pub struct Request {
    pub scene: Option<Scene>,
    pub prefs: Prefs,
    pub paused: bool,
    pub listen: bool,
    pub revision: u64,
    pub seek: Option<f32>,
    pub focus: Option<(usize, Instant)>,
}
pub enum Report {
    Error(String),
    Audio(String),
    State(String),
    Thumb(usize, Vec<u8>),
}
pub const PREVIEW_W: u32 = 1280;
pub const PREVIEW_H: u32 = 720;

pub struct Worker {
    send: Sender<Request>,
    join: Option<JoinHandle<()>>,
    pub pointer: Arc<Mutex<[f32; 2]>>,
    pub frame: Arc<Mutex<Option<Frame>>>,
    pub events: Receiver<Report>,
}
impl Worker {
    pub fn spawn(preview: bool, stats: bool) -> Self {
        let (send, recv) = mpsc::channel();
        let (tx, events) = mpsc::channel();
        let frame = Arc::new(Mutex::new(None));
        let out = frame.clone();
        let pointer = Arc::new(Mutex::new([0.; 2]));
        let cursor = pointer.clone();
        let join = thread::spawn(move || {
            if let Err(e) = run(preview, stats, recv, &tx, out, cursor) {
                let _ = tx.send(Report::Error(format!("{e:#}")));
            }
        });
        Self {
            send,
            pointer,
            join: Some(join),
            frame,
            events,
        }
    }
    pub fn push(&self, req: Request) {
        let _ = self.send.send(req);
    }
    pub fn stop(&mut self) {
        self.push(Request::default());
        if let Some(j) = self.join.take() {
            let _ = j.join();
        }
    }
}
struct Com;
impl Drop for Com {
    fn drop(&mut self) {
        unsafe {
            let _ = MFShutdown();
            CoUninitialize();
        }
    }
}
struct Player {
    r: Renderer,
    desktop: Option<Desktop>,
    paused: bool,
    shown: bool,
    seconds: f32,
    updated: Instant,
    first: bool,
    fit: usize,
}
impl Player {
    fn new(preview: bool, s: &Scene, p: &Prefs, start: f32) -> Result<Self> {
        let desktop = if preview {
            None
        } else {
            Some(Desktop::create()?)
        };
        let (w, h) = if let Some(d) = &desktop {
            let scale = match p.quality {
                1 => 0.75,
                2 => 0.5,
                _ => 1.,
            };
            (
                (d.width as f32 * scale) as _,
                (d.height as f32 * scale) as _,
            )
        } else {
            (PREVIEW_W, PREVIEW_H)
        };
        let r = Renderer::new_at(desktop.as_ref().map(|d| d.window), w, h, s, start)?;
        Ok(Self {
            r,
            desktop,
            paused: false,
            shown: false,
            seconds: start,
            updated: Instant::now(),
            first: true,
            fit: p.fit,
        })
    }
    fn tick(&mut self, paused: bool, frame: &Mutex<Option<Frame>>, rev: u64) -> Result<bool> {
        if self.paused && (self.first || !paused) {
            self.r.pause(false);
            self.paused = false;
            self.updated = Instant::now();
        } else if !self.paused && paused && !self.first {
            self.r.pause(true);
            self.paused = true;
        }
        if self.paused && !self.first && self.r.focus.is_none() {
            return Ok(false);
        }
        let now = Instant::now();
        if !paused {
            self.seconds += now.duration_since(self.updated).as_secs_f32();
        }
        self.updated = now;
        if !self.r.draw(self.seconds, self.fit)? {
            return Ok(false);
        }
        if let Some(host) = &self.desktop {
            if !self.shown {
                host.reveal()?;
                self.shown = true;
            }
        } else {
            *frame.lock().unwrap() = Some(Frame {
                focused: self.r.focus.is_some(),
                rgba: self.r.pixels()?,
                seconds: self.seconds,
                revision: rev,
            });
        }
        self.first = false;
        if paused && !self.paused {
            self.r.pause(true);
            self.paused = true;
        }
        Ok(true)
    }
}
fn run(
    preview: bool,
    stats: bool,
    rx: Receiver<Request>,
    tx: &Sender<Report>,
    out: Arc<Mutex<Option<Frame>>>,
    cursor: Arc<Mutex<[f32; 2]>>,
) -> Result<()> {
    unsafe {
        CoInitializeEx(None, COINIT_MULTITHREADED).ok()?;
        MFStartup(MF_VERSION, MFSTARTUP_FULL)?;
    }
    let _com = Com;
    let mut req = Request::default();
    let mut player: Option<Player> = None;
    let mut due = Instant::now();
    let mut check = due;
    let mut mode = Behavior::Continue;
    let mut volume = 0.;
    let mut status = String::new();
    let mut audio = String::new();
    let mut metrics = if stats && !preview {
        Some(std::fs::File::create(data().join("frames.csv"))?)
    } else {
        None
    };
    if let Some(f) = &mut metrics {
        writeln!(f, "seconds,presented,movie_frames,state")?;
    }
    let start = Instant::now();
    let mut marker = start;
    let mut frames = 0u64;
    let mut video = 0u64;
    let mut presets = false;
    let mut pending = None;
    let mut watch = None;
    let mut frozen = false;
    let mut resume = None;
    let mut pressure = Behavior::Continue;
    while !QUIT.load(Ordering::Relaxed) {
        if !preview {
            desktop::pump();
        }
        let mut next = if pending.is_some() {
            pending.take()
        } else if req.scene.is_none() {
            match rx.recv_timeout(Duration::from_millis(500)) {
                Ok(msg) => Some(msg),
                Err(mpsc::RecvTimeoutError::Disconnected) => break,
                _ => None,
            }
        } else {
            None
        };
        loop {
            match rx.try_recv() {
                Ok(msg) => next = Some(msg),
                Err(TryRecvError::Disconnected) => return Ok(()),
                Err(_) => break,
            }
        }
        let mut changed = false;
        if let Some(n) = next {
            changed = true;
            if n.scene != req.scene {
                resume = None;
            }
            if n.scene.is_none()
                || req.prefs.quality != n.prefs.quality
                || (frozen && n.scene != req.scene)
            {
                frozen = false;
                player = None;
            }
            req = n;
            due = Instant::now();
            check = due;
        }
        let Some(scene) = &req.scene else {
            watch = None;
            status.clear();
            audio.clear();
            continue;
        };
        if preview && !presets {
            presets = true;
            if let Ok(mut r) = Renderer::new(None, 288, 162, &Scene::preset(0)) {
                for i in 0..SHADERS.len() {
                    r.update(&Scene::preset(i))?;
                    r.draw(2., 0)?;
                    let _ = tx.send(Report::Thumb(i, r.pixels()?));
                }
            }
        }
        if Instant::now() >= check {
            (mode, volume) = if preview {
                (
                    if req.paused {
                        Behavior::Pause
                    } else {
                        Behavior::Continue
                    },
                    if req.listen && !req.paused {
                        req.prefs.sound.volume.min(100) as f32 / 100.
                    } else {
                        0.
                    },
                )
            } else {
                desktop::behavior(&req.prefs, req.paused)
            };
            if req.prefs.pressure != 0 {
                pressure = watch
                    .get_or_insert_with(crate::pressure::Watch::shared)
                    .mode(req.prefs.pressure);
                if preview && pressure != Behavior::Continue {
                    pressure = Behavior::Unload;
                }
                mode = Behavior::at(mode.index().max(pressure.index()));
                if mode != Behavior::Continue {
                    volume = 0.;
                }
            } else {
                watch = None;
                pressure = Behavior::Continue;
            }
            if mode == Behavior::Unload
                || player
                    .as_ref()
                    .and_then(|p| p.desktop.as_ref())
                    .is_some_and(|d| !d.valid())
            {
                if let Some(p) = player.take()
                    && p.r.scene == *scene
                {
                    resume = Some(p.seconds);
                }
                frozen = false;
            }
            check = Instant::now() + Duration::from_millis(330);
        }
        let result = (|| -> Result<()> {
            if mode == Behavior::Unload {
                return Ok(());
            }
            if !preview
                && mode == Behavior::Pause
                && let Some(p) = &mut player
                && p.shown
                && p.r.scene == *scene
            {
                if !frozen {
                    p.r.freeze();
                    frozen = true;
                }
                due = Instant::now() + Duration::from_millis(250);
                return Ok(());
            }
            if player.is_none() {
                player = Some(Player::new(
                    preview,
                    scene,
                    &req.prefs,
                    resume.take().unwrap_or_default(),
                )?);
                due = Instant::now();
            }
            let p = player.as_mut().unwrap();
            if frozen {
                p.r.load_at(scene, p.seconds)?;
                p.updated = Instant::now();
                p.first = true;
                frozen = false;
            }
            if changed {
                if preview {
                    p.r.focus = req.focus;
                    p.first = true;
                }
                let different = p.r.scene != *scene;
                if different && !preview {
                    p.seconds = 0.;
                    p.updated = Instant::now();
                }
                if different || p.fit != req.prefs.fit {
                    p.r.update(scene)?;
                    p.fit = req.prefs.fit;
                    p.first = true;
                }
                if let Some(t) = req.seek {
                    p.r.seek(t);
                    p.seconds = t;
                    p.updated = Instant::now();
                    p.first = true;
                }
            }
            if preview {
                p.r.hover(*cursor.lock().unwrap());
            }
            if preview || p.shown {
                p.r.volume(volume)?;
            }
            if Instant::now() >= due {
                let fps = if preview {
                    req.prefs.hz().min(30)
                } else {
                    req.prefs.hz()
                };
                let t = Duration::from_secs_f64(1. / fps as f64);
                due += t;
                let before = p.r.movie_frames;
                if p.tick(mode == Behavior::Pause, &out, req.revision)? {
                    frames += 1;
                }
                video += p.r.movie_frames - before;
                if due + 2 * t < Instant::now() {
                    due = Instant::now() + t;
                }
                if (p.paused || p.r.idle()) && !p.first && p.r.focus.is_none() {
                    due = Instant::now() + Duration::from_millis(250);
                }
            }
            Ok(())
        })();
        if let Err(e) = result {
            player = None;
            let _ = tx.send(Report::Error(format!("{e:#}")));
            req.scene = None;
            continue;
        }
        if !preview || req.listen {
            let sound = &req.prefs.sound;
            let info = if mode != Behavior::Continue {
                "Обои на паузе или выгружены"
            } else if !sound.enabled && !preview {
                "Звук выключен"
            } else if sound.volume == 0 {
                "Общая громкость на нуле"
            } else {
                match player.as_ref().and_then(|p| p.r.audio_available()) {
                    None => "Нет аудиодорожки. Добавьте музыку в редакторе",
                    Some(false) => "В редакторе отключён звук слоя",
                    Some(true) if volume == 0. => {
                        "Сейчас звук отключён правилом для окон или батареи"
                    }
                    Some(true) if player.as_ref().is_some_and(|p| p.r.audio_playing()) => {
                        "Аудиодорожка воспроизводится"
                    }
                    Some(true) => "Ожидание запуска аудиодорожки",
                }
            };
            if audio != info || changed {
                audio = info.into();
                let _ = tx.send(Report::Audio(audio.clone()));
            }
        }
        let label = match mode {
            Behavior::Pause if pressure == Behavior::Pause => "Пауза · GPU",
            Behavior::Unload if pressure == Behavior::Unload => "Выгружено · GPU",
            Behavior::Pause => "Пауза",
            Behavior::Unload => "Выгружено",
            Behavior::Continue if player.as_ref().is_some_and(|p| p.r.converted) => "Через FFmpeg",
            _ => "Воспроизведение",
        };
        if status != label || (changed && preview && mode == Behavior::Unload) {
            status = label.into();
            let _ = tx.send(Report::State(status.clone()));
        }
        if marker.elapsed() >= Duration::from_secs(1) {
            if let Some(f) = &mut metrics {
                writeln!(
                    f,
                    "{:.4},{frames},{video},{}",
                    start.elapsed().as_secs_f64(),
                    mode.index()
                )?;
            }
            marker = Instant::now();
        }
        let wait = if mode == Behavior::Unload || frozen {
            Duration::from_millis(250)
        } else {
            due.saturating_duration_since(Instant::now())
                .min(Duration::from_millis(40))
        };
        if wait > Duration::from_millis(35) {
            match rx.recv_timeout(wait) {
                Ok(msg) => pending = Some(msg),
                Err(mpsc::RecvTimeoutError::Disconnected) => break,
                _ => {}
            }
        } else {
            thread::sleep(wait);
        }
    }
    Ok(())
}

pub fn benchmark() -> Result<()> {
    let config: Library = serde_json::from_slice(&std::fs::read(data().join("library.json"))?)?;
    let mut metrics = std::fs::File::create(data().join("frames.csv"))?;
    writeln!(metrics, "seconds,presented,movie_frames,state")?;
    unsafe {
        CoInitializeEx(None, COINIT_MULTITHREADED).ok()?;
        MFStartup(MF_VERSION, MFSTARTUP_FULL)?;
    }
    let _com = Com;
    let active = if let Some(path) = std::env::args_os().nth(2) {
        Some(crate::package::import(&std::path::absolute(path)?)?)
    } else {
        config.active
    };
    let Some(scene) = active else {
        thread::sleep(Duration::from_secs(90));
        return Ok(());
    };
    let test_pause = std::env::args_os()
        .nth(3)
        .is_some_and(|s| s == "--freeze-test");
    let mut frozen = false;
    let mut r = Renderer::new(None, 1920, 1080, &scene)?;
    let start = Instant::now();
    let mut mark = start;
    let mut next = start;
    let step = Duration::from_secs_f64(1. / config.prefs.hz() as f64);
    let mut frames = 0u64;
    while start.elapsed().as_secs() < 90 {
        let elapsed = start.elapsed().as_secs_f32();
        let pause = test_pause && (5.0..10.0).contains(&elapsed);
        if pause != frozen {
            if pause {
                r.freeze();
            } else {
                r.load_at(&scene, 5.)?;
            }
            frozen = pause;
        }
        let t = if test_pause && elapsed >= 10. {
            elapsed - 5.
        } else {
            elapsed
        };
        if !frozen && r.draw(t, 0)? {
            r.flush();
            frames += 1;
        }
        if mark.elapsed() >= Duration::from_secs(1) {
            writeln!(
                metrics,
                "{:.4},{frames},{},{}",
                start.elapsed().as_secs_f64(),
                r.movie_frames,
                u8::from(frozen)
            )?;
            mark = Instant::now();
        }
        next += step;
        if next + step * 2 < Instant::now() {
            next = Instant::now() + step;
        }
        thread::sleep(next.saturating_duration_since(Instant::now()));
    }
    Ok(())
}
