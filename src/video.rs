use crate::package;
use anyhow::{Context, Result, bail, ensure};
use std::{
    os::windows::process::CommandExt,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::atomic::{AtomicBool, Ordering},
    thread,
    time::{Duration, Instant},
};
use windows::{
    Win32::{
        Foundation::{RECT, S_OK},
        Graphics::{Direct3D11::*, Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM},
        Media::MediaFoundation::*,
        System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance},
    },
    core::{BSTR, Interface, implement},
};

thread_local! {static POSTER:std::cell::Cell<bool>=const{std::cell::Cell::new(false)};}
pub fn poster_only<T>(work: impl FnOnce() -> T) -> T {
    POSTER.set(true);
    let value = work();
    POSTER.set(false);
    value
}
pub static QUIT: AtomicBool = AtomicBool::new(false);

#[implement(IMFMediaEngineNotify)]
struct Notify;
impl IMFMediaEngineNotify_Impl for Notify_Impl {
    fn EventNotify(&self, _event: u32, _p1: usize, _p2: u32) -> windows::core::Result<()> {
        Ok(())
    }
}
pub struct Movie {
    engine: IMFMediaEngine,
    pub w: u32,
    pub h: u32,
    pub converted: bool,
    last_pts: Option<i64>,
    gain: f32,
}
impl Drop for Movie {
    fn drop(&mut self) {
        unsafe {
            let _ = self.engine.Shutdown();
        }
    }
}
fn set_file(engine: &IMFMediaEngine, path: &Path) -> Result<()> {
    let name = windows::core::HSTRING::from(path.as_os_str());
    unsafe {
        let stream = MFCreateFile(
            MF_ACCESSMODE_READ,
            MF_OPENMODE_FAIL_IF_NOT_EXIST,
            MF_FILEFLAGS_NONE,
            &name,
        )?;
        engine
            .cast::<IMFMediaEngineEx>()?
            .SetSourceFromByteStream(&stream, &BSTR::from(path.to_string_lossy().as_ref()))?;
    }
    Ok(())
}
impl Movie {
    pub fn soundtrack(path: &Path) -> Result<Self> {
        unsafe {
            let mut attrs = None;
            MFCreateAttributes(&mut attrs, 1)?;
            let attrs = attrs.unwrap();
            let cb: IMFMediaEngineNotify = Notify.into();
            attrs.SetUnknown(&MF_MEDIA_ENGINE_CALLBACK, &cb)?;
            let factory: IMFMediaEngineClassFactory =
                CoCreateInstance(&CLSID_MFMediaEngineClassFactory, None, CLSCTX_INPROC_SERVER)?;
            let movie = Self {
                engine: factory.CreateInstance(MF_MEDIA_ENGINE_AUDIOONLY.0 as u32, &attrs)?,
                w: 0,
                h: 0,
                converted: false,
                last_pts: None,
                gain: 0.,
            };
            movie.engine.SetMuted(true)?;
            movie.engine.SetVolume(0.)?;
            movie.engine.SetLoop(true)?;
            set_file(&movie.engine, path)?;
            Ok(movie)
        }
    }
    pub fn open(dev: &ID3D11Device, path: &Path) -> Result<Self> {
        ensure!(path.is_file(), "Файл недоступен");
        let cache = package::cache(path, "h264-aac-v2", "mp4")?;
        if cache.is_file() {
            return Self::native(dev, &cache, true);
        }
        let first = if matches!(
            package::ext(path).as_str(),
            "gif" | "flv" | "rmvb" | "ogv" | "vob" | "mxf"
        ) {
            Err(anyhow::anyhow!("Потребуется преобразование"))
        } else {
            Self::native(dev, path, false)
        };
        match first {
            Ok(m) => Ok(m),
            Err(e) if POSTER.get() => Err(e),
            Err(e) => {
                if QUIT.load(Ordering::Relaxed) {
                    bail!("Остановлено")
                }
                convert(path, &cache).with_context(|| format!("Windows не открыла видео ({e})"))?;
                Self::native(dev, &cache, true)
            }
        }
    }
    fn native(dev: &ID3D11Device, path: &Path, converted: bool) -> Result<Self> {
        unsafe {
            let mut token = 0;
            let mut manager = None;
            MFCreateDXGIDeviceManager(&mut token, &mut manager)?;
            let manager = manager.unwrap();
            manager.ResetDevice(dev, token)?;
            let mut attrs = None;
            MFCreateAttributes(&mut attrs, 4)?;
            let attrs = attrs.unwrap();
            let cb: IMFMediaEngineNotify = Notify.into();
            attrs.SetUnknown(&MF_MEDIA_ENGINE_CALLBACK, &cb)?;
            attrs.SetUnknown(&MF_MEDIA_ENGINE_DXGI_MANAGER, &manager)?;
            attrs.SetUINT32(&MF_LOW_LATENCY, 1)?;
            attrs.SetUINT32(
                &MF_MEDIA_ENGINE_VIDEO_OUTPUT_FORMAT,
                DXGI_FORMAT_B8G8R8A8_UNORM.0 as _,
            )?;
            let factory: IMFMediaEngineClassFactory =
                CoCreateInstance(&CLSID_MFMediaEngineClassFactory, None, CLSCTX_INPROC_SERVER)?;
            let mut movie = Self {
                engine: factory.CreateInstance(MF_MEDIA_ENGINE_REAL_TIME_MODE.0 as u32, &attrs)?,
                w: 0,
                h: 0,
                converted,
                last_pts: None,
                gain: 0.,
            };
            let engine = &movie.engine;
            engine.SetMuted(true)?;
            engine.SetVolume(0.)?;
            engine.SetLoop(true)?;
            set_file(engine, path)?;
            engine.Play()?;
            let start = Instant::now();
            loop {
                if let Ok(error) = engine.GetError() {
                    bail!("Ошибка декодера {}", error.GetErrorCode())
                }
                if engine
                    .GetNativeVideoSize(Some(&mut movie.w), Some(&mut movie.h))
                    .is_ok()
                    && movie.w > 0
                    && movie.h > 0
                {
                    ensure!(
                        movie.w <= 16384 && movie.h <= 16384,
                        "Слишком большое видео"
                    );
                    return Ok(movie);
                }
                ensure!(
                    start.elapsed().as_secs() < 8 && !QUIT.load(Ordering::Relaxed),
                    "Истекло время открытия"
                );
                thread::sleep(Duration::from_millis(10));
            }
        }
    }
    pub fn update(&mut self, texture: &ID3D11Texture2D) -> Result<bool> {
        unsafe {
            if let Ok(err) = self.engine.GetError() {
                bail!("Ошибка видео {}", err.GetErrorCode())
            }
            let mut pts = 0;
            let tick = (self.engine.vtable().OnVideoStreamTick)(self.engine.as_raw(), &mut pts);
            tick.ok()?;
            if tick != S_OK || self.last_pts == Some(pts) {
                return Ok(false);
            }
            let dst = RECT {
                left: 0,
                top: 0,
                right: self.w as i32,
                bottom: self.h as i32,
            };
            self.engine.TransferVideoFrame(texture, None, &dst, None)?;
            self.last_pts = Some(pts);
            Ok(true)
        }
    }
    pub fn audio_playing(&self) -> bool {
        unsafe {
            self.engine.HasAudio().as_bool()
                && !self.engine.GetMuted().as_bool()
                && !self.engine.IsPaused().as_bool()
                && self.engine.GetCurrentTime() > 0.03
        }
    }
    pub fn has_audio(&self) -> bool {
        unsafe { self.engine.HasAudio().as_bool() }
    }
    pub fn volume(&mut self, level: f32) -> Result<()> {
        let v = level.clamp(0., 1.);
        let restart = self.w == 0 && v > 0. && unsafe { self.engine.IsPaused().as_bool() };
        if !restart && self.gain == v && (v == 0. || !unsafe { self.engine.GetMuted().as_bool() }) {
            return Ok(());
        }
        unsafe {
            if v == 0. {
                self.engine.SetMuted(true)?;
                if self.w == 0 {
                    self.engine.Pause()?;
                }
            }
            self.engine.SetVolume(v as f64)?;
            if v > 0. {
                if self.w == 0 && self.engine.IsPaused().as_bool() {
                    self.engine.Play()?;
                }
                self.engine.SetMuted(false)?;
            }
        }
        self.gain = v;
        Ok(())
    }
    pub fn pause(&self, pause: bool) {
        unsafe {
            let _ = if pause {
                self.engine.Pause()
            } else {
                self.engine.Play()
            };
        }
    }
    pub fn seek(&self, t: f32) {
        unsafe {
            let d = self.engine.GetDuration();
            if d > 0. {
                let _ = self.engine.SetCurrentTime((t as f64) % d);
            }
        }
    }
    pub fn speed(&self, s: f32) {
        unsafe {
            let _ = self.engine.SetPlaybackRate(s.clamp(0.25, 4.) as f64);
        }
    }
}
fn ffmpeg() -> Option<PathBuf> {
    std::env::split_paths(&std::env::var_os("PATH")?)
        .filter(|d| d.is_absolute())
        .map(|p| p.join("ffmpeg.exe"))
        .find(|p| p.is_file())
}
fn convert(input: &Path, out: &Path) -> Result<()> {
    let exe = ffmpeg().context("Установите FFmpeg в PATH и перезапустите EverEngine")?;
    let temp = tempfile::Builder::new()
        .suffix(".mp4")
        .tempfile_in(out.parent().unwrap())?
        .into_temp_path();
    let mut child = Command::new(exe)
        .creation_flags(0x08000000)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .args([
            "-nostdin",
            "-y",
            "-v",
            "error",
            "-protocol_whitelist",
            "file",
            "-format_whitelist",
            "mov,matroska,webm,avi,asf,mpeg,mpegts,flv,ogg,gif,mxf,hevc,av1,h264,rm",
            "-i",
        ])
        .arg(input)
        .args([
            "-map",
            "0:v:0",
            "-map",
            "0:a:0?",
            "-c:a",
            "aac",
            "-b:a",
            "160k",
            "-sn",
            "-dn",
            "-map_metadata",
            "-1",
            "-vf",
            "scale=trunc(iw/2)*2:trunc(ih/2)*2",
            "-c:v",
            "libx264",
            "-preset",
            "veryfast",
            "-crf",
            "18",
            "-pix_fmt",
            "yuv420p",
        ])
        .arg(&temp)
        .spawn()?;
    let start = Instant::now();
    loop {
        if let Some(code) = child.try_wait()? {
            ensure!(code.success(), "FFmpeg не смог преобразовать видео");
            if !out.exists() {
                temp.persist(out)?;
            }
            return Ok(());
        }
        if QUIT.load(Ordering::Relaxed) || start.elapsed().as_secs() > 1800 {
            let _ = child.kill();
            let _ = child.wait();
            bail!("Преобразование прервано")
        }
        thread::sleep(Duration::from_millis(100));
    }
}
pub fn as_mp4(path: &Path) -> Result<PathBuf> {
    let out = package::cache(path, "h264-aac-v2", "mp4")?;
    if !out.exists() {
        convert(path, &out)?;
    }
    Ok(out)
}

pub fn still(p: &Path) -> Result<image::RgbaImage> {
    let exe = ffmpeg().context("Нет FFmpeg")?;
    let out = Command::new(exe)
        .creation_flags(0x08000000)
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .args([
            "-nostdin",
            "-v",
            "error",
            "-protocol_whitelist",
            "file",
            "-format_whitelist",
            "mov,matroska,webm,avi,asf,mpeg,mpegts,flv,ogg,gif,mxf,hevc,av1,h264,rm",
            "-i",
        ])
        .arg(p)
        .args([
            "-an",
            "-sn",
            "-dn",
            "-frames:v",
            "1",
            "-vf",
            "scale=288:162:force_original_aspect_ratio=increase,crop=288:162",
            "-f",
            "rawvideo",
            "-pix_fmt",
            "rgba",
            "pipe:1",
        ])
        .output()?;
    image::RgbaImage::from_raw(288, 162, out.stdout).context("Нет кадра")
}

#[test]
#[ignore = "offscreen Media Foundation volume test with silence"]
fn silent_track() -> Result<()> {
    use windows::Win32::System::Com::*;
    unsafe {
        CoInitializeEx(None, COINIT_MULTITHREADED).ok()?;
        MFStartup(MF_VERSION, MFSTARTUP_FULL)?;
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("silence.wav");
        let mut wav = b"RIFF".to_vec();
        wav.extend(32036u32.to_le_bytes());
        wav.extend(b"WAVEfmt ");
        wav.extend(16u32.to_le_bytes());
        wav.extend([1, 0, 1, 0]);
        wav.extend(16000u32.to_le_bytes());
        wav.extend(32000u32.to_le_bytes());
        wav.extend([2, 0, 16, 0]);
        wav.extend(b"data");
        wav.extend(32000u32.to_le_bytes());
        wav.resize(32044, 0);
        std::fs::write(&path, &wav)?;
        let mut audio = Movie::soundtrack(&path)?;
        assert!(audio.engine.GetMuted().as_bool());
        audio.volume(0.35)?;
        for _ in 0..100 {
            if audio.engine.HasAudio().as_bool() {
                break;
            }
            thread::sleep(Duration::from_millis(20));
        }
        assert!(audio.engine.HasAudio().as_bool());
        assert!(!audio.engine.GetMuted().as_bool());
        assert!((audio.engine.GetVolume() - 0.35).abs() < 0.001);
        audio.volume(0.0875)?;
        assert!((audio.engine.GetVolume() - 0.0875).abs() < 0.001);
        audio.volume(0.)?;
        assert!(audio.engine.GetMuted().as_bool());
        assert_eq!(audio.engine.GetVolume(), 0.);
        drop(audio);
        use crate::model::*;
        let mut scene = Scene::preset(0);
        scene.layers.push(Layer {
            source: Source::Sound(path.clone(), None),
            volume: 43,
            ..Layer::default()
        });
        let p = dir.path().join("audio.pkg");
        package::export(
            &scene,
            &p,
            Some(&vec![
                0;
                (crate::runtime::PREVIEW_W * crate::runtime::PREVIEW_H * 4)
                    as usize
            ]),
        )?;
        std::fs::remove_file(path)?;
        let doc = package::import(&p)?;
        let l = doc.layers.last().unwrap();
        assert_eq!(l.volume, 43);
        assert_eq!(std::fs::read(package::sound_file(&l.source)?)?, wav);
        MFShutdown()?;
        CoUninitialize();
    }
    Ok(())
}
