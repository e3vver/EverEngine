use crate::{package, video::Movie};
use anyhow::{Context, Result, ensure};
use std::{
    path::{Path, PathBuf},
    time::Instant,
};
use windows::{
    Win32::{
        Graphics::{Direct3D11::*, Dxgi::Common::*},
        Media::MediaFoundation::*,
        System::Com::StructuredStorage::PROPVARIANT,
    },
    core::{GUID, HSTRING, Interface},
};

const VIDEO: u32 = MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32;

pub enum Decoder {
    Direct(Box<Stream>),
    Standard(Movie),
}
impl Decoder {
    pub fn open(
        dev: &ID3D11Device,
        path: &Path,
        target: [u32; 2],
        start: f32,
    ) -> Result<(Self, u32, u32)> {
        if matches!(package::ext(path).as_str(), "mp4" | "m4v" | "mov") {
            match Stream::open(dev, path, start) {
                Ok(s) => {
                    let [w, h] = s.size;
                    return Ok((Self::Direct(Box::new(s)), w, h));
                }
                Err(e) => {
                    eprintln!("DXVA: {e:#}");
                }
            }
        }
        let mut m = Movie::open(dev, path)?;
        let k = (target[0] as f32 / m.w as f32).max(target[1] as f32 / m.h as f32);
        if k < 1. {
            m.w = ((m.w as f32 * k).round() as u32).max(2).next_multiple_of(2);
            m.h = ((m.h as f32 * k).round() as u32).max(2).next_multiple_of(2);
        }
        if start > 0. {
            m.seek(start);
        }
        let (w, h) = (m.w, m.h);
        Ok((Self::Standard(m), w, h))
    }
    pub fn update(&mut self, out: &ID3D11Texture2D) -> Result<bool> {
        match self {
            Self::Direct(s) => s.update(out),
            Self::Standard(m) => m.update(out),
        }
    }
    pub fn has_audio(&self) -> bool {
        match self {
            Self::Direct(s) => s.audio_path.is_some(),
            Self::Standard(m) => m.has_audio(),
        }
    }
    pub fn audio_playing(&self) -> bool {
        match self {
            Self::Direct(s) => s.audio.as_ref().is_some_and(Movie::audio_playing),
            Self::Standard(m) => m.audio_playing(),
        }
    }
    pub fn volume(&mut self, gain: f32) -> Result<()> {
        match self {
            Self::Direct(s) => {
                if gain > 0.
                    && s.audio.is_none()
                    && let Some(p) = &s.audio_path
                {
                    let m = Movie::soundtrack(p)?;
                    m.speed(s.rate as f32);
                    s.audio = Some(m);
                }
                let position = s.time();
                if let Some(a) = &mut s.audio {
                    a.volume(gain)?;
                    if gain > 0. && !s.audible && a.audio_playing() {
                        a.seek(position as f32);
                        s.audible = true;
                    }
                }
                if gain == 0. {
                    s.audible = false;
                }
                Ok(())
            }
            Self::Standard(m) => m.volume(gain),
        }
    }
    pub fn pause(&mut self, paused: bool) {
        match self {
            Self::Direct(s) => {
                s.base = s.time();
                s.origin = (!paused).then(Instant::now);
            }
            Self::Standard(m) => m.pause(paused),
        }
    }
    pub fn speed(&mut self, v: f32) {
        match self {
            Self::Direct(s) => {
                s.base = s.time();
                if s.origin.is_some() {
                    s.origin = Some(Instant::now());
                }
                s.rate = v.clamp(0.25, 4.) as f64;
                if let Some(a) = &s.audio {
                    a.speed(v)
                }
            }
            Self::Standard(m) => m.speed(v),
        }
    }
    pub fn seek(&mut self, t: f32) {
        match self {
            Self::Direct(s) => {
                s.base = (t as f64).rem_euclid(s.duration);
                s.origin = Some(Instant::now());
                s.reset = s.prev != 0. || s.base != 0. || s.pending.is_none();
                if let Some(a) = &s.audio {
                    a.seek(t)
                }
            }
            Self::Standard(m) => m.seek(t),
        }
    }
}
pub struct Stream {
    reader: IMFSourceReader,
    ctx: ID3D11DeviceContext,
    pub matrix: f32,
    pending: Option<(f64, IMFSample)>,
    size: [u32; 2],
    duration: f64,
    origin: Option<Instant>,
    rate: f64,
    base: f64,
    prev: f64,
    reset: bool,
    audio_path: Option<PathBuf>,
    audio: Option<Movie>,
    audible: bool,
}
impl Drop for Stream {
    fn drop(&mut self) {
        self.pending = None;
        unsafe {
            let _ = self.reader.Flush(VIDEO);
            let _ = self.reader.SetStreamSelection(VIDEO, false);
        }
    }
}
impl Stream {
    fn open(dev: &ID3D11Device, path: &Path, start: f32) -> Result<Self> {
        unsafe {
            let mut manager = None;
            let mut token = 0;
            MFCreateDXGIDeviceManager(&mut token, &mut manager)?;
            let manager = manager.unwrap();
            manager.ResetDevice(dev, token)?;
            let mut attrs = None;
            MFCreateAttributes(&mut attrs, 4)?;
            let attrs = attrs.unwrap();
            attrs.SetUnknown(&MF_SOURCE_READER_D3D_MANAGER, &manager)?;
            attrs.SetUINT32(&MF_LOW_LATENCY, 1)?;
            let reader = MFCreateSourceReaderFromURL(&HSTRING::from(path.as_os_str()), &attrs)?;
            let native = reader.GetNativeMediaType(VIDEO, 0)?;
            let subtype = native.GetGUID(&MF_MT_SUBTYPE)?;
            let hevc = subtype == MFVideoFormat_HEVC
                && native.GetUINT32(&MF_MT_MPEG2_PROFILE).is_ok_and(|v| v == 1)
                && !matches!(native.GetUINT32(&MF_MT_TRANSFER_FUNCTION), Ok(15 | 16));
            ensure!(subtype == MFVideoFormat_H264 || hevc, "Codec");
            ensure!(
                native.GetUINT32(&MF_MT_VIDEO_ROTATION).unwrap_or(0) == 0,
                "Rotation"
            );
            let size = native.GetUINT64(&MF_MT_FRAME_SIZE)?;
            let (w, h) = ((size >> 32) as u32, size as u32);
            ensure!(
                (2..=8192).contains(&w) && (2..=8192).contains(&h),
                "Dimensions"
            );
            let duration = u64::try_from(&reader.GetPresentationAttribute(
                MF_SOURCE_READER_MEDIASOURCE.0 as u32,
                &MF_PD_DURATION,
            )?)? as f64
                / 1e7;
            ensure!(duration > 0., "Duration");
            let audio_path = reader
                .GetNativeMediaType(MF_SOURCE_READER_FIRST_AUDIO_STREAM.0 as u32, 0)
                .is_ok()
                .then(|| path.to_owned());
            reader.SetStreamSelection(MF_SOURCE_READER_ALL_STREAMS.0 as u32, false)?;
            reader.SetStreamSelection(VIDEO, true)?;
            let mt = MFCreateMediaType()?;
            mt.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
            mt.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_NV12)?;
            reader.SetCurrentMediaType(VIDEO, None, &mt)?;
            let hd = native
                .GetUINT32(&MF_MT_YUV_MATRIX)
                .map_or(h >= 720, |v| v == 1);
            let full = native
                .GetUINT32(&MF_MT_VIDEO_NOMINAL_RANGE)
                .is_ok_and(|v| v == 1);
            ensure!(w % 2 == 0 && h % 2 == 0, "Odd video dimensions");
            let mut s = Self {
                reader,
                ctx: dev.GetImmediateContext()?,
                matrix: if hd { 1. } else { 2. } + if full { 2. } else { 0. },
                pending: None,
                size: [w, h],
                duration,
                origin: None,
                rate: 1.,
                base: 0.,
                prev: 0.,
                reset: false,
                audio_path,
                audio: None,
                audible: false,
            };
            let position = (start as f64).rem_euclid(duration);
            if position > 0. {
                s.reader.SetCurrentPosition(
                    &GUID::zeroed(),
                    &PROPVARIANT::from((position * 1e7) as i64),
                )?;
            }
            let first = s.read()?.context("Empty MP4")?;
            let (tex, _) = Self::input(&first.1)?;
            let mut desc = D3D11_TEXTURE2D_DESC::default();
            tex.GetDesc(&mut desc);
            ensure!(
                desc.Format == DXGI_FORMAT_NV12 && desc.Width >= w && desc.Height >= h,
                "NV12 texture"
            );
            if position > 0. {
                s.base = first.0.clamp((position - 0.5).max(0.), position);
            }
            s.pending = Some(first);
            s.origin = Some(Instant::now());
            Ok(s)
        }
    }
    fn input(sample: &IMFSample) -> Result<(ID3D11Texture2D, u32)> {
        unsafe {
            let buf: IMFDXGIBuffer = sample.GetBufferByIndex(0)?.cast()?;
            let mut raw = std::ptr::null_mut();
            buf.GetResource(&ID3D11Texture2D::IID, &mut raw)?;
            let tex = ID3D11Texture2D::from_raw(raw);
            Ok((tex, buf.GetSubresourceIndex()?))
        }
    }
    fn time(&self) -> f64 {
        (self.base
            + self
                .origin
                .map_or(0., |i| i.elapsed().as_secs_f64() * self.rate))
        .rem_euclid(self.duration)
    }
    fn read(&self) -> Result<Option<(f64, IMFSample)>> {
        for _ in 0..32 {
            let mut flags = 0;
            let mut pts = 0;
            let mut sample = None;
            unsafe {
                self.reader.ReadSample(
                    VIDEO,
                    0,
                    None,
                    Some(&mut flags),
                    Some(&mut pts),
                    Some(&mut sample),
                )?;
            }
            if let Some(sample) = sample {
                return Ok(Some((pts as f64 / 1e7, sample)));
            }
            if flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32 != 0 {
                return Ok(None);
            }
        }
        anyhow::bail!("Нет видеокадров")
    }
    fn update(&mut self, out: &ID3D11Texture2D) -> Result<bool> {
        let now = self.time();
        let restart = self.reset || now < self.prev;
        if restart {
            self.pending = None;
            unsafe {
                self.reader
                    .SetCurrentPosition(&GUID::zeroed(), &PROPVARIANT::from((now * 1e7) as i64))?;
            }
            self.pending = self.read()?;
            self.reset = false;
        }
        self.prev = now;
        let mut current = None;
        for _ in 0..128 {
            if self
                .pending
                .as_ref()
                .is_none_or(|(pts, _)| *pts > now + 0.002)
            {
                break;
            }
            current = self.pending.take();
            self.pending = self.read()?;
        }
        let Some((_, sample)) = current else {
            return Ok(false);
        };
        unsafe {
            let (tex, sub) = Self::input(&sample)?;
            let area = D3D11_BOX {
                right: self.size[0],
                bottom: self.size[1],
                back: 1,
                ..Default::default()
            };
            self.ctx
                .CopySubresourceRegion(out, 0, 0, 0, 0, &tex, sub, Some(&area));
        }
        Ok(true)
    }
}

#[test]
#[ignore = "requires FFmpeg and Media Foundation"]
fn mp4_sound() -> Result<()> {
    use std::{os::windows::process::CommandExt, process::Command, thread, time::Duration};
    use windows::Win32::{Graphics::Direct3D::*, System::Com::*};
    let temp = tempfile::tempdir()?;
    let path = temp.path().join("Музыка № 1.mp4");
    let metering = std::env::var_os("EVERENGINE_TEST_METER").is_some();
    let status = Command::new("ffmpeg.exe")
        .creation_flags(0x08000000)
        .args([
            "-loglevel",
            "error",
            "-f",
            "lavfi",
            "-i",
            "color=size=640x360:rate=30",
            "-f",
            "lavfi",
            "-i",
            if metering {
                "sine=frequency=110:sample_rate=44100,volume=0.0008"
            } else {
                "anullsrc=r=44100:cl=stereo"
            },
            "-t",
            "3",
            "-c:v",
            "libx264",
            "-c:a",
            "aac",
        ])
        .arg(&path)
        .status()?;
    ensure!(status.success(), "No audio fixture");
    let real = std::env::var_os("EVERENGINE_TEST_AAC");
    let path = real.as_ref().map(std::path::PathBuf::from).unwrap_or(path);
    unsafe {
        CoInitializeEx(None, COINIT_MULTITHREADED).ok()?;
        MFStartup(MF_VERSION, MFSTARTUP_FULL)?;
        let mut dev = None;
        D3D11CreateDevice(
            None,
            D3D_DRIVER_TYPE_HARDWARE,
            Default::default(),
            D3D11_CREATE_DEVICE_VIDEO_SUPPORT,
            None,
            D3D11_SDK_VERSION,
            Some(&mut dev),
            None,
            None,
        )?;
        let device = dev.unwrap();
        let _ = device
            .GetImmediateContext()?
            .cast::<ID3D11Multithread>()?
            .SetMultithreadProtected(true);
        let (mut decoder, _, _) = Decoder::open(&device, &path, [640, 360], 0.)?;
        let running = Decoder::audio_playing;
        assert!(decoder.has_audio());
        for gain in [0.4, 0., 0.22] {
            let gain = if real.is_some() { gain * 0.0001 } else { gain };
            for _ in 0..120 {
                decoder.volume(gain)?;
                if running(&decoder) == (gain > 0.) {
                    break;
                }
                thread::sleep(Duration::from_millis(20));
            }
            assert_eq!(running(&decoder), gain > 0.);
            if metering {
                println!("meter {gain}");
                thread::sleep(Duration::from_millis(1500));
            }
        }
        println!(
            "AAC play / mute / resume on DXVA = {}",
            matches!(decoder, Decoder::Direct(_))
        );
        drop(decoder);
        MFShutdown()?;
        CoUninitialize();
    }
    Ok(())
}
