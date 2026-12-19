use crate::{
    model::*,
    package::{self, Asset},
    stream::Decoder,
    video::Movie,
};
use anyhow::{Context, Result, ensure};
use std::{
    collections::HashMap,
    path::PathBuf,
    time::{Instant, SystemTime, UNIX_EPOCH},
};
const UNIFORMS: usize = 528;
fn pointer() -> [f32; 2] {
    use windows::Win32::{Foundation::POINT, UI::WindowsAndMessaging::*};
    unsafe {
        let mut p = POINT::default();
        if GetCursorPos(&mut p).is_err() {
            return [0.; 2];
        }
        let x = (p.x - GetSystemMetrics(SM_XVIRTUALSCREEN)) as f32
            / GetSystemMetrics(SM_CXVIRTUALSCREEN).max(1) as f32;
        let y = (p.y - GetSystemMetrics(SM_YVIRTUALSCREEN)) as f32
            / GetSystemMetrics(SM_CYVIRTUALSCREEN).max(1) as f32;
        [x - 0.5, y - 0.5]
    }
}
use windows::{
    Win32::{
        Foundation::{HMODULE, HWND},
        Graphics::{
            Direct3D::*,
            Direct3D11::*,
            Dxgi::{Common::*, *},
        },
    },
    core::Interface,
};

struct Texture {
    surface: ID3D11Texture2D,
    view: ID3D11ShaderResourceView,
    uv: Option<ID3D11ShaderResourceView>,
    crop: [f32; 2],
    frames: Vec<[f32; 7]>,
    aspect: f32,
    movie: Option<Decoder>,
    ready: bool,
}
fn minute() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
        / 60
}
impl Texture {
    fn new(device: &ID3D11Device, asset: Asset, target: [u32; 2], start: f32) -> Result<Self> {
        let mut movie = None;
        let mut init = None;
        let (w, h, fmt, crop) = match &asset {
            Asset::Movie(p) => {
                let (m, mw, mh) = Decoder::open(device, p, target, start)?;
                let size = (
                    mw,
                    mh,
                    if matches!(m, Decoder::Direct(_)) {
                        DXGI_FORMAT_NV12
                    } else {
                        DXGI_FORMAT_B8G8R8A8_UNORM
                    },
                    [1., 1.],
                );
                movie = Some(m);
                size
            }
            Asset::Pixels {
                width: w,
                height: h,
                format,
                bytes,
                crop,
                ..
            } => {
                let (fmt, pitch) = match format {
                    4 => (DXGI_FORMAT_BC2_UNORM, w.div_ceil(4) * 16),
                    6 => (DXGI_FORMAT_BC3_UNORM, w.div_ceil(4) * 16),
                    7 => (DXGI_FORMAT_BC1_UNORM, w.div_ceil(4) * 8),
                    8 => (DXGI_FORMAT_R8G8_UNORM, w * 2),
                    9 => (DXGI_FORMAT_R8_UNORM, *w),
                    _ => (DXGI_FORMAT_R8G8B8A8_UNORM, w * 4),
                };
                init = Some(D3D11_SUBRESOURCE_DATA {
                    pSysMem: bytes.as_ptr().cast(),
                    SysMemPitch: pitch,
                    SysMemSlicePitch: 0,
                });
                (*w, *h, fmt, *crop)
            }
        };
        let desc = D3D11_TEXTURE2D_DESC {
            Width: w,
            Height: h,
            MipLevels: 1,
            ArraySize: 1,
            Format: fmt,
            SampleDesc: DXGI_SAMPLE_DESC {
                Count: 1,
                Quality: 0,
            },
            BindFlags: D3D11_BIND_SHADER_RESOURCE.0 as u32
                | if movie.is_some() && fmt != DXGI_FORMAT_NV12 {
                    D3D11_BIND_RENDER_TARGET.0 as u32
                } else {
                    0
                },
            ..Default::default()
        };
        unsafe {
            let mut surface = None;
            device.CreateTexture2D(
                &desc,
                init.as_ref().map(std::ptr::from_ref),
                Some(&mut surface),
            )?;
            let surface = surface.unwrap();
            let mut view = None;
            let mut uv = None;
            if fmt == DXGI_FORMAT_NV12 {
                for (format, slot) in [
                    (DXGI_FORMAT_R8_UNORM, &mut view),
                    (DXGI_FORMAT_R8G8_UNORM, &mut uv),
                ] {
                    let info = D3D11_SHADER_RESOURCE_VIEW_DESC {
                        Format: format,
                        ViewDimension: D3D_SRV_DIMENSION_TEXTURE2D,
                        Anonymous: D3D11_SHADER_RESOURCE_VIEW_DESC_0 {
                            Texture2D: D3D11_TEX2D_SRV {
                                MostDetailedMip: 0,
                                MipLevels: 1,
                            },
                        },
                    };
                    device.CreateShaderResourceView(&surface, Some(&info), Some(slot))?;
                }
            } else {
                device.CreateShaderResourceView(&surface, None, Some(&mut view))?;
            }
            Ok(Self {
                uv,
                surface,
                view: view.unwrap(),
                crop,
                frames: match asset {
                    Asset::Pixels { frames, .. } => frames,
                    _ => vec![],
                },
                aspect: w as f32 / h as f32,
                ready: movie.is_none(),
                movie,
            })
        }
    }
}
thread_local! {
    static SPARE: std::cell::RefCell<Option<(Instant,ID3D11Device)>>=const{std::cell::RefCell::new(None)};
}
pub fn trim_device(force: bool) {
    SPARE.with_borrow_mut(|slot| {
        if force
            || slot
                .as_ref()
                .is_some_and(|(t, _)| t.elapsed().as_secs() >= 2)
        {
            *slot = None;
        }
    });
}
impl Drop for Renderer {
    fn drop(&mut self) {
        self.textures.clear();
        self.audio.clear();
        unsafe {
            self.ctx.ClearState();
            self.ctx.Flush();
            SPARE.with_borrow_mut(|slot| *slot = Some((Instant::now(), self.device.clone())));
        }
    }
}
pub struct Renderer {
    device: ID3D11Device,
    ctx: ID3D11DeviceContext,
    swap: Option<IDXGISwapChain>,
    target: ID3D11Texture2D,
    stage: Option<ID3D11Texture2D>,
    normal: ID3D11BlendState,
    additive: ID3D11BlendState,
    constants: ID3D11Buffer,
    textures: Vec<Option<Texture>>,
    audio: HashMap<usize, Movie>,
    masks: HashMap<(PathBuf, String), Texture>,
    views: Vec<[Option<ID3D11ShaderResourceView>; 16]>,
    cursor: [f32; 2],
    interactive: bool,
    pub scene: Scene,
    pub focus: Option<(usize, Instant)>,
    pub w: u32,
    pub h: u32,
    pub converted: bool,
    pub movie_frames: u64,
    base: ID3D11PixelShader,
    shaders: std::collections::HashMap<String, ID3D11PixelShader>,
    rtv: ID3D11RenderTargetView,
    stamp: u64,
    dirty: bool,
    animated: bool,
    load: Instant,
}
impl Renderer {
    pub fn new(hwnd: Option<HWND>, w: u32, h: u32, scene: &Scene) -> Result<Self> {
        Self::new_at(hwnd, w, h, scene, 0.)
    }
    pub fn new_at(hwnd: Option<HWND>, w: u32, h: u32, scene: &Scene, start: f32) -> Result<Self> {
        unsafe {
            let mut device = None;
            let mut ctx = None;
            let mut swap = None;
            let samples = DXGI_SAMPLE_DESC {
                Count: 1,
                Quality: 0,
            };
            let format = DXGI_FORMAT_B8G8R8A8_UNORM;
            let desc = DXGI_SWAP_CHAIN_DESC {
                BufferDesc: DXGI_MODE_DESC {
                    Width: w,
                    Height: h,
                    Format: format,
                    ..Default::default()
                },
                SampleDesc: samples,
                BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
                BufferCount: 2,
                OutputWindow: hwnd.unwrap_or_default(),
                Windowed: true.into(),
                SwapEffect: DXGI_SWAP_EFFECT_DISCARD,
                ..Default::default()
            };
            let flags = D3D11_CREATE_DEVICE_BGRA_SUPPORT | D3D11_CREATE_DEVICE_VIDEO_SUPPORT;
            let levels = [D3D_FEATURE_LEVEL_11_0];
            trim_device(false);
            if let Some((_, dev)) = SPARE.take()
                && dev.GetDeviceRemovedReason().is_ok()
            {
                if hwnd.is_some() {
                    let dxgi: IDXGIDevice = dev.cast()?;
                    let factory: IDXGIFactory = dxgi.GetAdapter()?.GetParent()?;
                    factory.CreateSwapChain(&dev, &desc, &mut swap).ok()?;
                }
                ctx = Some(dev.GetImmediateContext()?);
                device = Some(dev);
            } else if hwnd.is_some() {
                D3D11CreateDeviceAndSwapChain(
                    None,
                    D3D_DRIVER_TYPE_HARDWARE,
                    HMODULE::default(),
                    flags,
                    Some(&levels),
                    D3D11_SDK_VERSION,
                    Some(&desc),
                    Some(&mut swap),
                    Some(&mut device),
                    None,
                    Some(&mut ctx),
                )?;
            } else {
                D3D11CreateDevice(
                    None,
                    D3D_DRIVER_TYPE_HARDWARE,
                    HMODULE::default(),
                    flags,
                    Some(&levels),
                    D3D11_SDK_VERSION,
                    Some(&mut device),
                    None,
                    Some(&mut ctx),
                )?;
            }
            let dev = device.unwrap();
            let ctx = ctx.unwrap();
            let multi: ID3D11Multithread = ctx.cast()?;
            let _ = multi.SetMultithreadProtected(true);
            let target: ID3D11Texture2D = if let Some(chain) = &swap {
                chain.GetBuffer(0)?
            } else {
                let mut tex = None;
                let td = D3D11_TEXTURE2D_DESC {
                    Width: w,
                    Height: h,
                    Format: format,
                    ArraySize: 1,
                    MipLevels: 1,
                    SampleDesc: samples,
                    BindFlags: D3D11_BIND_RENDER_TARGET.0 as _,
                    ..Default::default()
                };
                dev.CreateTexture2D(&td, None, Some(&mut tex))?;
                tex.unwrap()
            };
            let mut rtv = None;
            dev.CreateRenderTargetView(&target, None, Some(&mut rtv))?;
            ctx.OMSetRenderTargets(Some(&[rtv.clone()]), None);
            ctx.RSSetViewports(Some(&[D3D11_VIEWPORT {
                Width: w as f32,
                Height: h as f32,
                MaxDepth: 1.,
                ..Default::default()
            }]));
            let mut vs = None;
            let mut ps = None;
            dev.CreateVertexShader(
                include_bytes!(concat!(env!("OUT_DIR"), "/vertex")),
                None,
                Some(&mut vs),
            )?;
            dev.CreatePixelShader(
                include_bytes!(concat!(env!("OUT_DIR"), "/pixel")),
                None,
                Some(&mut ps),
            )?;
            ctx.VSSetShader(vs.as_ref(), None);
            ctx.PSSetShader(ps.as_ref(), None);
            ctx.IASetPrimitiveTopology(D3D11_PRIMITIVE_TOPOLOGY_TRIANGLESTRIP);
            let sampler = D3D11_SAMPLER_DESC {
                Filter: D3D11_FILTER_MIN_MAG_MIP_LINEAR,
                AddressU: D3D11_TEXTURE_ADDRESS_CLAMP,
                AddressV: D3D11_TEXTURE_ADDRESS_CLAMP,
                AddressW: D3D11_TEXTURE_ADDRESS_CLAMP,
                MaxLOD: f32::MAX,
                ComparisonFunc: D3D11_COMPARISON_NEVER,
                MaxAnisotropy: 1,
                ..Default::default()
            };
            let mut state = None;
            dev.CreateSamplerState(&sampler, Some(&mut state))?;
            ctx.PSSetSamplers(0, Some(&[state]));
            let mut blend = D3D11_BLEND_DESC::default();
            blend.RenderTarget[0] = D3D11_RENDER_TARGET_BLEND_DESC {
                BlendEnable: true.into(),
                SrcBlend: D3D11_BLEND_SRC_ALPHA,
                DestBlend: D3D11_BLEND_INV_SRC_ALPHA,
                BlendOp: D3D11_BLEND_OP_ADD,
                SrcBlendAlpha: D3D11_BLEND_ONE,
                DestBlendAlpha: D3D11_BLEND_INV_SRC_ALPHA,
                BlendOpAlpha: D3D11_BLEND_OP_ADD,
                RenderTargetWriteMask: 15,
            };
            let mut bs = None;
            dev.CreateBlendState(&blend, Some(&mut bs))?;
            let mut add = None;
            blend.RenderTarget[0].DestBlend = D3D11_BLEND_ONE;
            dev.CreateBlendState(&blend, Some(&mut add))?;
            let mut constants = None;
            dev.CreateBuffer(
                &D3D11_BUFFER_DESC {
                    ByteWidth: (UNIFORMS * 4) as u32,
                    BindFlags: D3D11_BIND_CONSTANT_BUFFER.0 as _,
                    ..Default::default()
                },
                None,
                Some(&mut constants),
            )?;
            ctx.VSSetConstantBuffers(0, Some(&[constants.clone()]));
            ctx.PSSetConstantBuffers(0, Some(&[constants.clone()]));
            let mut r = Self {
                device: dev,
                ctx,
                swap,
                target,
                stage: None,
                normal: bs.unwrap(),
                additive: add.unwrap(),
                constants: constants.unwrap(),
                textures: vec![],
                audio: HashMap::new(),
                masks: HashMap::new(),
                views: vec![],
                cursor: [0.; 2],
                interactive: false,
                scene: scene.clone(),
                focus: None,
                w,
                h,
                converted: false,
                base: ps.unwrap(),
                shaders: Default::default(),
                rtv: rtv.unwrap(),
                movie_frames: 0,
                stamp: minute(),
                dirty: true,
                animated: true,
                load: Instant::now(),
            };
            r.load_at(scene, start)?;
            Ok(r)
        }
    }
    pub fn update(&mut self, scene: &Scene) -> Result<()> {
        self.load_at(scene, 0.)
    }
    pub fn load_at(&mut self, scene: &Scene, start: f32) -> Result<()> {
        scene.validate()?;
        if self.textures.len() == scene.layers.len()
            && self.scene.layers.iter().zip(&scene.layers).all(|(a, b)| {
                a.source == b.source
                    && a.visible == b.visible
                    && a.glsl == b.glsl
                    && a.glsl_enabled == b.glsl_enabled
                    && a.style == b.style
                    && a.speed == b.speed
                    && a.motion == b.motion
                    && a.effect == b.effect
                    && a.keys.is_empty() == b.keys.is_empty()
            })
        {
            self.scene.clone_from(scene);
            self.dirty = true;
            return Ok(());
        }
        self.shaders.retain(|f, _| {
            scene
                .layers
                .iter()
                .any(|l| l.glsl.as_ref().filter(|_| l.glsl_enabled) == Some(f))
        });
        for f in scene
            .layers
            .iter()
            .filter_map(|l| l.glsl.as_ref().filter(|_| l.glsl_enabled))
        {
            if !self.shaders.contains_key(f) {
                let code = crate::webgl::compile(f)?;
                let mut shader = None;
                unsafe {
                    self.device
                        .CreatePixelShader(&code, None, Some(&mut shader))?;
                }
                self.shaders.insert(f.clone(), shader.unwrap());
            }
        }
        let mut videos = 0;
        self.converted = false;
        self.animated = false;
        let mut next = vec![];
        let mut memory = 0u64;
        let mut masks = HashMap::new();
        let mut views = Vec::with_capacity(scene.layers.len());
        self.interactive = false;
        for l in &scene.layers {
            let mut tex = None;
            let mut slots = Default::default();
            let slots_ref: &mut [Option<ID3D11ShaderResourceView>; 16] = &mut slots;
            if l.visible {
                self.interactive |= (matches!(l.source, Source::Shader)
                    && matches!(l.style, 0 | 2))
                    || (l.glsl_enabled
                        && l.glsl
                            .as_ref()
                            .is_some_and(|s| s.contains("Mouse") || s.contains("mouse")))
                    || l.motion.parallax != [0.; 2]
                    || l.motion.passes.iter().any(|e| e.kind == 6)
                    || l.motion.emitter.as_ref().is_some_and(|e| e.follow);
                if let Source::Tex(path, _) = &l.source {
                    for (pass, slot) in l.motion.passes.iter().zip(slots_ref) {
                        let Some(name) = &pass.mask else { continue };
                        let key = (path.clone(), name.clone());
                        if !masks.contains_key(&key) {
                            let texture = if let Some(t) = self.masks.remove(&key) {
                                t
                            } else {
                                let asset =
                                    package::asset(&Source::Tex(path.clone(), name.clone()))?;
                                ensure!(
                                    matches!(asset, Asset::Pixels { .. }),
                                    "Нет пикселей маски"
                                );
                                Texture::new(&self.device, asset, [self.w, self.h], 0.)?
                            };
                            let mut desc = D3D11_TEXTURE2D_DESC::default();
                            unsafe {
                                texture.surface.GetDesc(&mut desc);
                            }
                            let bpp = match desc.Format {
                                DXGI_FORMAT_R8_UNORM => 1,
                                DXGI_FORMAT_R8G8_UNORM => 2,
                                _ => 4,
                            };
                            memory += desc.Width as u64 * desc.Height as u64 * bpp;
                            ensure!(memory <= 1024 * 1024 * 1024, "Слишком много масок");
                            masks.insert(key.clone(), texture);
                        }
                        *slot = Some(masks[&key].view.clone());
                    }
                }
            }
            views.push(slots);
            if l.visible
                && let Some((path, key)) = l
                    .motion
                    .emitter
                    .as_ref()
                    .and_then(|e| e.material.texture.as_ref())
            {
                let sprite = Source::Tex(path.clone(), key.clone());
                tex = package::asset(&sprite)
                    .ok()
                    .filter(|a| !matches!(a, Asset::Movie(..)))
                    .and_then(|a| Texture::new(&self.device, a, [self.w, self.h], 0.).ok());
                if let Some(t) = &tex {
                    let mut desc = D3D11_TEXTURE2D_DESC::default();
                    unsafe {
                        t.surface.GetDesc(&mut desc);
                    }
                    memory += desc.Width as u64 * desc.Height as u64 * 4;
                    ensure!(memory <= 1024 * 1024 * 1024, "Слишком много текстур частиц");
                }
            }
            if l.visible
                && !matches!(
                    l.source,
                    Source::Particles | Source::Shader | Source::Sound(..)
                )
            {
                if let Some(i) = self
                    .scene
                    .layers
                    .iter()
                    .enumerate()
                    .position(|(idx, prev)| {
                        prev.source == l.source
                            && self.textures.get(idx).is_some_and(Option::is_some)
                    })
                {
                    tex = self.textures[i].take();
                } else {
                    let data = match &l.source {
                        Source::Clock(style) => crate::text::clock(*style),
                        s => package::asset(s).with_context(|| l.name.clone())?,
                    };
                    tex = Some(
                        Texture::new(
                            &self.device,
                            data,
                            [self.w, self.h],
                            start * l.speed.clamp(0.25, 4.),
                        )
                        .with_context(|| l.name.clone())?,
                    );
                }
                if let Some(t) = &mut tex {
                    let mut desc = D3D11_TEXTURE2D_DESC::default();
                    unsafe {
                        t.surface.GetDesc(&mut desc);
                    }
                    memory += desc.Width as u64 * desc.Height as u64 * 4;
                    ensure!(memory <= 1024 * 1024 * 1024, "Слишком много текстур");
                    if let Some(m) = &mut t.movie {
                        videos += 1;
                        ensure!(videos <= 4, "Лимит в четыре видеослоя");
                        self.converted |= matches!(m,Decoder::Standard(m) if m.converted);
                        m.speed(l.speed);
                    }
                }
            }
            if l.visible
                && (tex.as_ref().is_some_and(|t| t.frames.len() > 1)
                    || l.effect != 0
                    || l.glsl_enabled
                    || !l.keys.is_empty()
                    || l.motion.animated()
                    || matches!(l.source, Source::Particles | Source::Shader))
            {
                self.animated = true;
            }
            next.push(tex);
        }
        self.audio.retain(|i, _| {
            scene.layers.get(*i).is_some_and(|l| {
                l.visible
                    && self
                        .scene
                        .layers
                        .get(*i)
                        .is_some_and(|old| old.source == l.source)
            })
        });
        self.scene = scene.clone();
        self.textures = next;
        self.views = views;
        self.masks = masks;
        self.dirty = true;
        self.load = Instant::now();
        Ok(())
    }
    pub fn freeze(&mut self) {
        self.textures.clear();
        self.views.clear();
        self.masks.clear();
        self.shaders.clear();
        self.audio.clear();
        unsafe {
            self.ctx.PSSetShader(&self.base, None);
            self.ctx.Flush();
            if let Ok(device) = self.device.cast::<IDXGIDevice3>() {
                device.Trim();
            }
        }
    }
    pub fn audio_playing(&self) -> bool {
        self.audio.values().any(Movie::audio_playing)
            || self
                .textures
                .iter()
                .flatten()
                .filter_map(|t| t.movie.as_ref())
                .any(Decoder::audio_playing)
    }
    pub fn audio_available(&self) -> Option<bool> {
        let mut found = false;
        for (tex, layer) in self.textures.iter().zip(&self.scene.layers) {
            if matches!(layer.source, Source::Sound(..))
                || tex
                    .as_ref()
                    .and_then(|t| t.movie.as_ref())
                    .is_some_and(Decoder::has_audio)
            {
                if layer.visible && layer.volume > 0 {
                    return Some(true);
                }
                found = true;
            }
        }
        found.then_some(false)
    }
    pub fn hover(&mut self, pos: [f32; 2]) {
        if self.interactive && self.swap.is_none() {
            for (v, t) in self.cursor.iter_mut().zip(pos) {
                *v += (t - *v) * 0.25;
            }
        }
    }
    pub fn volume(&mut self, level: f32) -> Result<()> {
        for (i, (t, l)) in self.textures.iter_mut().zip(&self.scene.layers).enumerate() {
            let gain = if l.visible {
                level * l.volume.min(100) as f32 / 100.
            } else {
                0.
            };
            if l.visible && matches!(l.source, Source::Sound(..)) {
                if gain > 0.
                    && let std::collections::hash_map::Entry::Vacant(slot) = self.audio.entry(i)
                {
                    let sound = Movie::soundtrack(&package::sound_file(&l.source)?)?;
                    sound.speed(l.speed);
                    slot.insert(sound);
                }
                if let Some(m) = self.audio.get_mut(&i) {
                    m.volume(gain)?;
                }
            }
            if let Some(movie) = t.as_mut().and_then(|tex| tex.movie.as_mut()) {
                movie.volume(gain)?;
            }
        }
        Ok(())
    }
    pub fn pause(&mut self, p: bool) {
        for t in self.textures.iter_mut().flatten() {
            if let Some(m) = &mut t.movie {
                m.pause(p);
            }
        }
    }
    pub fn seek(&mut self, t: f32) {
        self.dirty = true;
        for tex in self.textures.iter_mut().flatten() {
            if let Some(m) = &mut tex.movie {
                m.seek(t);
            }
        }
    }
    pub fn idle(&self) -> bool {
        !self.animated && self.textures.iter().flatten().all(|t| t.movie.is_none())
    }
    pub fn draw(&mut self, seconds: f32, fit: usize) -> Result<bool> {
        let now = minute();
        let mut changed = self.dirty || self.focus.is_some();
        let mut pulse = None;
        if let Some((index, start)) = self.focus {
            let t = start.elapsed().as_secs_f32();
            if t >= 1. {
                self.focus = None;
            } else {
                pulse = Some((index, (1. - t).powi(2)));
            }
        }
        let mut any_waiting = false;
        for (i, t) in self.textures.iter_mut().enumerate() {
            if let Some(tex) = t {
                if let Some(movie) = &mut tex.movie {
                    if movie.update(&tex.surface)? {
                        changed = true;
                        tex.ready = true;
                        self.movie_frames += 1;
                    }
                    if !tex.ready {
                        any_waiting = true;
                    }
                } else if now != self.stamp
                    && let Source::Clock(s) = self.scene.layers[i].source
                {
                    *tex = Texture::new(&self.device, crate::text::clock(s), [self.w, self.h], 0.)?;
                    changed = true;
                }
            }
        }
        self.stamp = now;
        if any_waiting {
            ensure!(
                self.load.elapsed().as_secs() < 10,
                "Нет кадров от видеодекодера"
            );
            return Ok(false);
        }
        if !self.animated && !changed {
            return Ok(false);
        }
        self.dirty = false;
        let aspect = self.w as f32 / self.h as f32;
        let native = (self
            .scene
            .layers
            .first()
            .is_some_and(|l| matches!(l.source, Source::File(..) | Source::Tex(..)))
            && !self.scene.imported)
            .then(|| self.textures.first()?.as_ref().map(|t| t.aspect))
            .flatten()
            .unwrap_or(self.scene.aspect);
        if self.swap.is_some() && self.interactive {
            let pos = pointer();
            for (v, t) in self.cursor.iter_mut().zip(pos) {
                *v += (t - *v) * 0.28
            }
        }
        let ratio = native / aspect;
        let (w, h) = match fit {
            0 => (ratio.max(1.), (1. / ratio).max(1.)),
            1 => (ratio.min(1.), (1. / ratio).min(1.)),
            _ => (1., 1.),
        };
        unsafe {
            self.ctx
                .ClearRenderTargetView(&self.rtv, &[0.006, 0.006, 0.008, 1.]);
            for (i, l) in self.scene.layers.iter().enumerate() {
                if !l.visible || matches!(l.source, Source::Sound(..)) {
                    continue;
                }
                let tex = &self.textures[i];
                let shader = l
                    .glsl
                    .as_ref()
                    .filter(|_| l.glsl_enabled)
                    .and_then(|f| self.shaders.get(f))
                    .unwrap_or(&self.base);
                self.ctx.PSSetShader(shader, None);
                let add = l
                    .motion
                    .emitter
                    .as_ref()
                    .is_some_and(|e| e.material.additive)
                    || matches!(l.source, Source::Shader) && l.style == 5;
                self.ctx.OMSetBlendState(
                    if add { &self.additive } else { &self.normal },
                    None,
                    u32::MAX,
                );
                let kind = match l.source {
                    Source::Shader => 0.,
                    Source::Particles => 2.,
                    _ => 1.,
                };
                let mut pose = l.pose(seconds % self.scene.duration, self.scene.duration);
                let [sx, sy] = l.motion.apply(seconds, &mut pose);
                let [px, py] = self.cursor;
                let [mut x, mut y] = [
                    pose.x * 0.01 * w + px * l.motion.parallax[0],
                    pose.y * 0.01 * h + py * l.motion.parallax[1],
                ];
                let mut params = [0f32; UNIFORMS];
                params[24] = l.motion.passes.len() as f32;
                if let Some(Decoder::Direct(s)) = tex.as_ref().and_then(|t| t.movie.as_ref()) {
                    params[27] = s.matrix;
                }
                params[25] = px;
                params[26] = py;
                for (p, chunk) in l
                    .motion
                    .passes
                    .iter()
                    .zip(params[28..156].as_chunks_mut::<8>().0)
                {
                    chunk[0] = p.kind as f32;
                    chunk[1] = if p.mask.is_some() { 1. } else { 0. };
                    chunk[2..].copy_from_slice(&p.args);
                    let param = if p.kind == 4 { 2 } else { 4 };
                    chunk[param] *= p.gain;
                }
                for (p, slot) in l
                    .motion
                    .passes
                    .iter()
                    .zip(params[200..520].as_chunks_mut::<20>().0)
                {
                    slot.copy_from_slice(&p.extra);
                }
                if !l.motion.passes.is_empty() {
                    self.ctx.PSSetShaderResources(3, Some(&self.views[i]));
                }
                if let Some(e) = &l.motion.emitter {
                    if e.follow {
                        x = px;
                        y = py;
                    }
                    params[27] = if e.sphere { 2. } else { 1. };
                    params[156..158].copy_from_slice(&e.lifetime);
                    params[158] = e.size_ratio;
                    params[159] = e.drag;
                    params[160..162].copy_from_slice(&e.origin);
                    params[162..164].copy_from_slice(&e.gravity);
                    params[164..168].copy_from_slice(&e.velocity);
                    params[168..170].copy_from_slice(&e.fade);
                    params[170..172].copy_from_slice(&e.material.pulse_depth);
                    params[172..175].copy_from_slice(&e.color_min);
                    params[175] = e.pulse[0];
                    params[176..179].copy_from_slice(&e.color_max);
                    params[179] = e.pulse[1];
                    let m = &e.material;
                    params[180..200].copy_from_slice(&[
                        m.rotation[0],
                        m.rotation[1],
                        m.spin[0],
                        m.spin[1],
                        m.amplitude[0],
                        m.amplitude[1],
                        m.frequency[0],
                        m.frequency[1],
                        m.phase[0],
                        m.phase[1],
                        m.axis[0] * w,
                        m.axis[1] * h,
                        m.inner,
                        m.start,
                        m.aspect,
                        if tex.is_some() { 4. } else { m.shape as f32 },
                        m.brightness,
                        m.alpha[0],
                        m.alpha[1],
                        l.amount,
                    ]);
                    for j in [160, 162, 164, 166] {
                        params[j] *= w * pose.zoom * 0.01;
                        params[j + 1] *= h * pose.zoom * 0.01;
                    }
                }
                if let Some(t) = tex
                    && let Some(last) = t.frames.last()
                {
                    let time = (seconds * l.speed).rem_euclid(last[0]);
                    let frame = &t.frames[t
                        .frames
                        .partition_point(|f| f[0] <= time)
                        .min(t.frames.len() - 1)];
                    params[520..526].copy_from_slice(&frame[1..]);
                    params[526] = 1.;
                }
                let zoom = pose.zoom * 0.01;
                let crop = tex.as_ref().map_or([1.; 2], |t| t.crop);
                let layer_h = if i > 0
                    && !self.scene.imported
                    && matches!(
                        l.source,
                        Source::File(_) | Source::Tex(..) | Source::Clock(_)
                    ) {
                    l.width * native / tex.as_ref().unwrap().aspect
                } else {
                    l.height
                };
                params[..24].copy_from_slice(&[
                    x,
                    y,
                    l.width * zoom * w * sx,
                    layer_h * zoom * h * sy,
                    pose.angle.to_radians(),
                    pose.alpha * 0.01,
                    kind,
                    l.style as f32,
                    seconds,
                    native,
                    l.speed,
                    i as f32,
                    l.color[0],
                    l.color[1],
                    l.color[2],
                    l.intensity * 0.01,
                    crop[0],
                    crop[1],
                    l.effect as f32,
                    aspect,
                    if l.motion.emitter.is_some() {
                        l.size * h * zoom
                    } else {
                        l.size
                    },
                    l.direction.to_radians(),
                    l.spread,
                    self.h as f32,
                ]);
                if let Some((selected, level)) = pulse {
                    if selected == i {
                        params[12] += level * 0.35;
                        params[13] += level * 0.65;
                        params[14] += level;
                        params[5] = (params[5] + 0.45 * level).min(1.);
                    } else {
                        params[5] *= 1. - 0.65 * level;
                    }
                }
                self.ctx
                    .UpdateSubresource(&self.constants, 0, None, params.as_ptr().cast(), 0, 0);
                if let Some(t) = tex {
                    self.ctx.PSSetShaderResources(
                        0,
                        Some(&[Some(t.view.clone()), Some(t.view.clone()), t.uv.clone()]),
                    );
                } else if l.glsl_enabled {
                    self.ctx.PSSetShaderResources(0, Some(&[None, None, None]));
                }
                if kind == 2. {
                    self.ctx.DrawInstanced(4, l.amount as u32, 0, 0);
                } else {
                    self.ctx.Draw(4, 0);
                }
            }
            self.ctx.PSSetShaderResources(0, Some(&[None, None, None]));
            if !self.masks.is_empty() {
                self.ctx
                    .PSSetShaderResources(3, Some(&[const { None }; 16]));
            }
            if let Some(s) = &self.swap {
                s.Present(0, DXGI_PRESENT(0)).ok()?;
            }
        }
        Ok(true)
    }
    pub fn flush(&self) {
        unsafe {
            self.ctx.Flush();
        }
    }
    pub fn pixels(&mut self) -> Result<Vec<u8>> {
        if self.stage.is_none() {
            unsafe {
                let mut td = D3D11_TEXTURE2D_DESC::default();
                self.target.GetDesc(&mut td);
                td.BindFlags = 0;
                td.Usage = D3D11_USAGE_STAGING;
                td.CPUAccessFlags = D3D11_CPU_ACCESS_READ.0 as _;
                self.device
                    .CreateTexture2D(&td, None, Some(&mut self.stage))?;
            }
        }
        let stage = self.stage.as_ref().context("Нет буфера кадра")?;
        unsafe {
            self.ctx.CopyResource(stage, &self.target);
            let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
            self.ctx
                .Map(stage, 0, D3D11_MAP_READ, 0, Some(&mut mapped))?;
            let mut buf = vec![0; self.w as usize * self.h as usize * 4];
            for (i, row) in buf.chunks_exact_mut(self.w as usize * 4).enumerate() {
                let p = mapped.pData.cast::<u8>().add(i * mapped.RowPitch as usize);
                std::ptr::copy_nonoverlapping(p, row.as_mut_ptr(), row.len());
            }
            self.ctx.Unmap(stage, 0);
            for p in buf.as_chunks_mut::<4>().0 {
                p.swap(0, 2);
            }
            Ok(buf)
        }
    }
}
