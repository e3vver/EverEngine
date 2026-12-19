use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

pub const SHADERS: [&str; 5] = [
    "Спектр",
    "Гравитация",
    "Ртуть",
    "Летний вечер",
    "Нефритовый туман",
];
pub const PARTICLES: [&str; 6] = ["Звёзды", "Искры", "Дождь", "Сердца", "Снег", "Светлячки"];
pub const EFFECTS: [&str; 8] = [
    "Без эффекта",
    "Волны",
    "Пульс",
    "Хроматика",
    "Ветер",
    "Виньетка",
    "Зерно",
    "Лучи",
];
pub const FPS: [u32; 8] = [15, 24, 30, 45, 60, 90, 120, 144];

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Default)]
pub enum Source {
    #[default]
    Shader,
    Particles,
    File(PathBuf),
    Tex(PathBuf, String),
    Clock(usize),
    Sound(PathBuf, Option<String>),
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Key {
    pub time: f32,
    pub x: f32,
    pub y: f32,
    pub zoom: f32,
    pub angle: f32,
    pub alpha: f32,
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Layer {
    pub name: String,
    pub source: Source,
    pub style: usize,
    pub visible: bool,
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
    pub zoom: f32,
    pub angle: f32,
    pub alpha: f32,
    pub speed: f32,
    pub volume: u8,
    pub has_video: bool,
    pub amount: f32,
    pub size: f32,
    pub direction: f32,
    pub spread: f32,
    pub color: [f32; 3],
    pub effect: usize,
    pub intensity: f32,
    pub keys: Vec<Key>,
    pub motion: crate::motion::Motion,
    pub smooth: bool,
    pub glsl: Option<String>,
    pub glsl_enabled: bool,
}
impl Default for Layer {
    fn default() -> Self {
        Self {
            name: String::new(),
            source: Source::Shader,
            style: 0,
            visible: true,
            x: 0.,
            y: 0.,
            width: 1.,
            height: 1.,
            zoom: 100.,
            angle: 0.,
            alpha: 100.,
            speed: 1.,
            volume: 100,
            has_video: false,
            amount: 160.,
            size: 3.,
            direction: 0.,
            spread: 30.,
            color: [1.; 3],
            effect: 0,
            intensity: 40.,
            keys: vec![],
            motion: Default::default(),
            smooth: true,
            glsl: None,
            glsl_enabled: false,
        }
    }
}
impl Layer {
    pub fn shader(i: usize) -> Self {
        Self {
            name: SHADERS[i].into(),
            style: i,
            ..Self::default()
        }
    }
    pub fn particles(i: usize) -> Self {
        Self {
            name: PARTICLES[i].into(),
            source: Source::Particles,
            style: i,
            direction: if i == 2 || i == 4 { 180. } else { 0. },
            size: if i == 3 { 12. } else { 3. },
            ..Self::default()
        }
    }
    pub fn key(&self, time: f32) -> Key {
        Key {
            time,
            x: self.x,
            y: self.y,
            zoom: self.zoom,
            angle: self.angle,
            alpha: self.alpha,
        }
    }
    pub fn add_key(&mut self, time: f32) {
        self.keys.retain(|p| (p.time - time).abs() > 0.004);
        if self.keys.len() < 256 {
            self.keys.push(self.key(time));
        }
        self.keys.sort_by(|a, b| a.time.total_cmp(&b.time));
    }
    pub fn pose(&self, t: f32, duration: f32) -> Key {
        if self.keys.is_empty() {
            return self.key(t);
        }
        let i = self.keys.partition_point(|p| p.time <= t);
        let a = &self.keys[if i == 0 { self.keys.len() - 1 } else { i - 1 }];
        let b = &self.keys[i % self.keys.len()];
        let l = a.time - if i == 0 { duration } else { 0. };
        let r = b.time + if i == self.keys.len() { duration } else { 0. };
        let f = ((t - l) / (r - l).max(0.0001)).clamp(0., 1.);
        let f = if self.smooth {
            f * f * (3. - 2. * f)
        } else {
            f
        };
        let mix = |x: f32, y: f32| x + f * (y - x);
        Key {
            time: t,
            x: mix(a.x, b.x),
            y: mix(a.y, b.y),
            zoom: mix(a.zoom, b.zoom),
            angle: mix(a.angle, b.angle),
            alpha: mix(a.alpha, b.alpha),
        }
    }
    pub fn set_pose(&mut self, p: Key) {
        self.x = p.x;
        self.y = p.y;
        self.zoom = p.zoom;
        self.angle = p.angle;
        self.alpha = p.alpha;
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Scene {
    pub name: String,
    pub duration: f32,
    pub aspect: f32,
    pub layers: Vec<Layer>,
    #[serde(default)]
    pub imported: bool,
}
impl Scene {
    pub fn new(name: String, layer: Layer) -> Self {
        Self {
            name,
            duration: 12.,
            aspect: 16. / 9.,
            layers: vec![layer],
            imported: false,
        }
    }
    pub fn preset(i: usize) -> Self {
        let mut scene = Self::new(SHADERS[i].into(), Layer::shader(i));
        if i < 2 {
            scene.layers.push(Layer {
                visible: i == 0,
                amount: if i == 0 { 140. } else { 800. },
                speed: 0.11,
                size: 2.,
                alpha: 25.,
                ..Layer::particles(0)
            });
        }
        scene
    }
    pub fn kind(&self) -> &'static str {
        if self.imported {
            return "Сцена PKG";
        }
        if let Some(l) = self.layers.first() {
            match &l.source {
                Source::Shader if self.layers.len() <= 2 => "Шейдер",
                Source::File(p) if self.layers.len() == 1 => {
                    if crate::package::is_still(p) {
                        "Изображение"
                    } else {
                        "Видео"
                    }
                }
                _ => "Композиция",
            }
        } else {
            "Сцена"
        }
    }
    pub fn validate(&self) -> Result<()> {
        ensure!(
            (1..=64).contains(&self.layers.len()) && self.name.len() <= 1024,
            "Нужно от 1 до 64 слоёв"
        );
        ensure!(
            (0.05..=20.).contains(&self.aspect) && (1.0..=600.).contains(&self.duration),
            "Неверные параметры сцены"
        );
        ensure!(
            self.layers.iter().filter(|l| l.glsl.is_some()).count() <= 8,
            "До восьми шейдеров в сцене"
        );
        ensure!(
            self.layers
                .iter()
                .filter(|l| matches!(l.source, Source::Sound(..)))
                .count()
                <= 8,
            "До восьми звуковых дорожек"
        );
        for l in &self.layers {
            ensure!(
                l.glsl.as_ref().is_none_or(|s| s.len() <= 32768),
                "Максимум 32 КиБ кода на слой"
            );
            ensure!(
                l.style < 6
                    && l.volume <= 100
                    && l.effect < EFFECTS.len()
                    && l.keys.len() <= 256
                    && l.motion.passes.len() <= 16
                    && l.motion.tracks.len() <= 6
                    && l.motion.passes.iter().all(|p| p
                        .mask
                        .as_ref()
                        .is_none_or(|m| m.len() <= 1024
                            && m.ends_with(".tex")
                            && matches!(l.source, Source::Tex(..))))
                    && l.name.len() <= 1024,
                "Неизвестный тип слоя"
            );
            ensure!(
                (0.0..=10000.).contains(&l.amount)
                    && (0.0..=4096.).contains(&l.size)
                    && l.width.abs() < 100.
                    && l.height.abs() < 100.,
                "Выход за лимиты рендера"
            );
            ensure!(
                l.keys.windows(2).all(|p| p[0].time <= p[1].time)
                    && l.keys
                        .iter()
                        .all(|p| (0.0..=self.duration).contains(&p.time)),
                "Неверное время ключа"
            );
        }
        Ok(())
    }
}
#[derive(Clone, Debug, Serialize, Deserialize, Default, PartialEq, Eq)]
pub enum Behavior {
    Continue,
    #[default]
    Pause,
    Unload,
}
impl Behavior {
    pub fn index(&self) -> i32 {
        match self {
            Self::Continue => 0,
            Self::Pause => 1,
            Self::Unload => 2,
        }
    }
    pub fn at(i: i32) -> Self {
        match i {
            0 => Self::Continue,
            1 => Self::Pause,
            _ => Self::Unload,
        }
    }
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Sound {
    pub enabled: bool,
    pub volume: u8,
    pub window: u8,
    pub maximized: u8,
    pub fullscreen: u8,
    pub battery: u8,
}
impl Default for Sound {
    fn default() -> Self {
        Self {
            enabled: false,
            volume: 35,
            window: 2,
            maximized: 0,
            fullscreen: 0,
            battery: 2,
        }
    }
}
impl Sound {
    pub fn level(&self, window: bool, maximized: bool, fullscreen: bool, battery: bool) -> f32 {
        if !self.enabled {
            return 0.;
        }
        let mut mode = if fullscreen {
            self.fullscreen
        } else if maximized {
            self.maximized
        } else if window {
            self.window
        } else {
            2
        };
        if battery {
            mode = mode.min(self.battery)
        }
        let scale = match mode {
            2 => 1.,
            1 => 0.25,
            _ => 0.,
        };
        scale * self.volume.min(100) as f32 / 100.
    }
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Prefs {
    pub startup: bool,
    pub fps: usize,
    pub fullscreen: Behavior,
    pub maximized: Behavior,
    pub battery: Behavior,
    pub fit: usize,
    pub quality: usize,
    pub pressure: usize,
    pub sound: Sound,
}
impl Default for Prefs {
    fn default() -> Self {
        Self {
            startup: true,
            fps: 2,
            fullscreen: Behavior::Pause,
            maximized: Behavior::Continue,
            battery: Behavior::Pause,
            fit: 0,
            quality: 0,
            pressure: 2,
            sound: Sound::default(),
        }
    }
}
impl Prefs {
    pub fn hz(&self) -> u32 {
        FPS.get(self.fps).copied().unwrap_or(30)
    }
    pub fn behavior(&self, full: bool, max: bool, batt: bool, paused: bool) -> Behavior {
        let mut result = if paused { 1 } else { 0 };
        if full {
            result = result.max(self.fullscreen.index())
        } else if max {
            result = result.max(self.maximized.index())
        }
        if batt {
            result = result.max(self.battery.index())
        }
        Behavior::at(result)
    }
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Library {
    pub scenes: Vec<Scene>,
    pub selected: usize,
    pub active: Option<Scene>,
    pub prefs: Prefs,
    pub originals: std::collections::BTreeMap<usize, Scene>,
    pub selected_layer: Option<usize>,
    pub edition: u8,
}
impl Default for Library {
    fn default() -> Self {
        Self {
            scenes: (0..5).map(Scene::preset).collect(),
            selected: 0,
            active: None,
            prefs: Prefs::default(),
            originals: Default::default(),
            selected_layer: None,
            edition: 3,
        }
    }
}
pub fn data() -> PathBuf {
    if cfg!(test) {
        return std::env::temp_dir().join(format!("EverEngine-tests-{}", std::process::id()));
    }
    PathBuf::from(
        std::env::var_os("LOCALAPPDATA").unwrap_or_else(|| std::env::temp_dir().into_os_string()),
    )
    .join("EverEngine")
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn loop_keys() {
        let mut l = Layer::default();
        l.add_key(2.);
        l.x = 8.;
        l.add_key(6.);
        assert_eq!(l.pose(4., 8.).x, 4.);
        assert_eq!(l.pose(0., 8.).x, 4.);
        l.x = 10.;
        l.add_key(6.);
        assert_eq!(l.keys.len(), 2);
        assert_eq!(l.pose(6., 8.).x, 10.);
    }
    #[test]
    fn audio_rules() {
        let mut p: Prefs = serde_json::from_str("{}").unwrap();
        assert_eq!(p.sound.level(false, false, false, false), 0.);
        p.sound.enabled = true;
        p.sound.volume = 80;
        assert_eq!(p.sound.level(false, false, false, false), 0.8);
        assert_eq!(p.sound.level(true, false, false, false), 0.8);
        p.sound.window = 0;
        assert_eq!(p.sound.level(true, false, false, false), 0.);
        p.sound.window = 2;
        p.sound.battery = 1;
        assert_eq!(p.sound.level(true, false, false, true), 0.2);
        assert_eq!(p.sound.level(true, true, false, false), 0.);
        p.sound.maximized = 1;
        assert_eq!(p.sound.level(true, true, false, false), 0.2);
        assert_eq!(p.sound.level(true, true, true, false), 0.);
        p.sound.fullscreen = 2;
        assert_eq!(p.sound.level(true, true, true, false), 0.8);
        assert_eq!(
            p,
            serde_json::from_slice(&serde_json::to_vec(&p).unwrap()).unwrap()
        );
    }
    #[test]
    fn priorities() {
        let p = Prefs {
            fullscreen: Behavior::Unload,
            ..Default::default()
        };
        assert_eq!(p.behavior(true, true, true, true), Behavior::Unload);
        assert_eq!(p.behavior(false, true, false, false), Behavior::Continue);
        assert_eq!(p.behavior(false, false, false, true), Behavior::Pause);
        assert_eq!(p.behavior(false, false, true, false), Behavior::Pause);
    }
}
