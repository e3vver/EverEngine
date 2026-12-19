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
    pub revision: u64,
}
#[derive(Clone, Default)]
pub struct Request {
    pub scene: Option<Scene>,
    pub prefs: Prefs,
    pub paused: bool,
    pub revision: u64,
    pub seek: Option<f32>,
}
pub enum Report {
    Error(String),
    State(String),
    Thumb(usize, Vec<u8>),
}
pub const PREVIEW_W: u32 = 800;
pub const PREVIEW_H: u32 = 450;

pub struct Worker {
    send: Sender<Request>,
    join: Option<JoinHandle<()>>,
    pub frame: Arc<Mutex<Option<Frame>>>,
    pub events: Receiver<Report>,
}
impl Worker {
    pub fn spawn(preview: bool, stats: bool) -> Self {
        let (send, recv) = mpsc::channel();
        let (tx, events) = mpsc::channel();
        let frame = Arc::new(Mutex::new(None));
        let out = frame.clone();
        let join = thread::spawn(move || {
            if let Err(e) = run(preview, stats, recv, &tx, out) {
                let _ = tx.send(Report::Error(format!("{e:#}")));
            }
        });
        Self {
            send,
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
    fn new(preview: bool, s: &Scene, p: &Prefs) -> Result<Self> {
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
        let r = Renderer::new(desktop.as_ref().map(|d| d.window), w, h, s)?;
        Ok(Self {
            r,
            desktop,
            paused: false,
            shown: false,
            seconds: 0.,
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
        if self.paused && !self.first {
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
            if n.scene.is_none() || req.prefs.quality != n.prefs.quality {
                player = None;
            }
            req = n;
            due = Instant::now();
            check = due;
        }
        let Some(scene) = &req.scene else {
            status.clear();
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
                    0.,
                )
            } else {
                desktop::behavior(&req.prefs, req.paused)
            };
            if mode == Behavior::Unload
                || player
                    .as_ref()
                    .and_then(|p| p.desktop.as_ref())
                    .is_some_and(|d| !d.valid())
            {
                player = None;
            }
            check = Instant::now() + Duration::from_millis(330);
        }
        let result = (|| -> Result<()> {
            if mode == Behavior::Unload {
                return Ok(());
            }
            if player.is_none() {
                player = Some(Player::new(preview, scene, &req.prefs)?);
                due = Instant::now();
            }
            let p = player.as_mut().unwrap();
            if changed {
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
            if !preview && p.shown {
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
                if (p.paused || p.r.idle()) && !p.first {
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
        let label = match mode {
            Behavior::Pause => "Пауза",
            Behavior::Unload => "Выгружено",
            Behavior::Continue if player.as_ref().is_some_and(|p| p.r.converted) => "Через FFmpeg",
            _ => "Воспроизведение",
        };
        if status != label {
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
        let wait = if mode == Behavior::Unload {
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
    let mut r = Renderer::new(None, 1920, 1080, &scene)?;
    let start = Instant::now();
    let mut mark = start;
    let mut next = start;
    let step = Duration::from_secs_f64(1. / config.prefs.hz() as f64);
    let mut frames = 0u64;
    while start.elapsed().as_secs() < 90 {
        if r.draw(start.elapsed().as_secs_f32(), 0)? {
            r.flush();
            frames += 1;
        }
        if mark.elapsed() >= Duration::from_secs(1) {
            writeln!(
                metrics,
                "{:.4},{frames},{},0",
                start.elapsed().as_secs_f64(),
                r.movie_frames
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
