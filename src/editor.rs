use crate::{Engine, Param, Row, model::*};
use anyhow::{Result, ensure};
use slint::{Model, ModelRc, VecModel};
use std::rc::Rc;

pub struct Editor {
    pub scene: Scene,
    pub current: usize,
    pub tab: i32,
    undo: Vec<Scene>,
    redo: Vec<Scene>,
    origin: [f32; 2],
    params: Rc<VecModel<Param>>,
}
fn param(id: &str, title: &str, val: f32, low: f32, high: f32, step: f32, suffix: &str) -> Param {
    Param {
        id: id.into(),
        label: title.into(),
        val,
        low,
        high,
        step,
        suffix: suffix.into(),
    }
}
fn next(i: usize, delta: i32, len: usize) -> usize {
    (i as i32 + delta).rem_euclid(len as i32) as usize
}
impl Editor {
    pub fn new(scene: Scene) -> Self {
        Self {
            current: scene.layers.len() - 1,
            scene,
            tab: 0,
            undo: vec![],
            redo: vec![],
            origin: [0., 0.],
            params: Default::default(),
        }
    }
    pub fn bind(&self, ui: &Engine) {
        ui.set_input(self.scene.name.as_str().into());
        ui.set_params(self.params.clone().into());
        self.refresh(ui);
    }
    pub fn refresh(&self, ui: &Engine) {
        ui.set_current(self.current as _);
        ui.set_inspector(self.tab);
        ui.set_can_redo(!self.redo.is_empty());
        ui.set_can_undo(!self.undo.is_empty());
        ui.set_layers(ModelRc::new(VecModel::from(
            self.scene
                .layers
                .iter()
                .enumerate()
                .rev()
                .map(|(i, l)| Row {
                    title: l.name.as_str().into(),
                    index: i as i32,
                    visible: l.visible,
                    icon: match l.source {
                        Source::Shader => 0,
                        Source::Particles => 1,
                        Source::Clock(_) => 3,
                        Source::Sound(..) => 4,
                        _ => 2,
                    },
                })
                .collect::<Vec<_>>(),
        )));
        let l = &self.scene.layers[self.current];
        ui.set_glsl_active(l.glsl.is_some());
        ui.set_audio_layer(matches!(l.source, Source::Sound(..)));
        ui.set_layer_name(l.name.as_str().into());
        ui.set_style_title(
            match self.tab {
                1 => "Переход между кадрами",
                2 => "Эффект",
                _ => match l.source {
                    Source::Shader => "Тип шейдера",
                    Source::Particles => "Тип частиц",
                    Source::Clock(_) => "Формат часов",
                    _ => "Эффект",
                },
            }
            .into(),
        );
        ui.set_keys(ModelRc::new(VecModel::from(
            l.keys.iter().map(|p| p.time).collect::<Vec<_>>(),
        )));
        ui.set_style(
            if l.glsl_enabled && self.tab == 0 {
                "WebGL"
            } else {
                match self.tab {
                    1 => {
                        if l.smooth {
                            "Плавно"
                        } else {
                            "Линейно"
                        }
                    }
                    2 => EFFECTS[l.effect],
                    _ => match l.source {
                        Source::Shader if l.style == 5 => "Световые лучи",
                        Source::Shader => SHADERS[l.style.min(4)],
                        Source::Particles => PARTICLES[l.style],
                        Source::Clock(idx) => ["Время", "Дата", "День недели"][idx.min(2)],
                        _ => EFFECTS[l.effect],
                    },
                }
            }
            .into(),
        );
        self.sliders(ui);
    }
    fn sliders(&self, ui: &Engine) {
        let l = &self.scene.layers[self.current];
        ui.set_span(self.scene.duration);
        let mut p = vec![];
        match self.tab {
            _ if matches!(l.source, Source::Sound(..)) => {
                p.push(param(
                    "layer-volume",
                    "Звук слоя",
                    l.volume as f32,
                    0.,
                    100.,
                    1.,
                    "%",
                ));
                p.push(param("speed", "Скорость", l.speed, 0.25, 4., 0.05, "×"));
            }
            0 => {
                if matches!(l.source, Source::Particles) {
                    p.extend([
                        param("amount", "Количество", l.amount, 0., 10000., 1., ""),
                        param(
                            "size",
                            "Размер",
                            l.size,
                            0.,
                            if l.motion.emitter.is_some() {
                                if l.motion
                                    .emitter
                                    .as_ref()
                                    .is_some_and(|e| e.material.shape == 1)
                                {
                                    4096.
                                } else {
                                    128.
                                }
                            } else {
                                60.
                            },
                            0.5,
                            "",
                        ),
                        param("direction", "Направление", l.direction, 0., 360., 1., "°"),
                        param("spread", "Разброс", l.spread, 0., 100., 1., "%"),
                    ]);
                    if let Some(e) = &l.motion.emitter {
                        p.push(param(
                            "brightness",
                            "Яркость частиц",
                            e.material.brightness,
                            0.,
                            10.,
                            0.05,
                            "×",
                        ));
                        p.push(param(
                            "sway",
                            "Покачивание",
                            e.material.amplitude[1],
                            0.,
                            150.,
                            1.,
                            "",
                        ));
                    }
                } else if l.effect != 0 || matches!(l.source, Source::Shader) {
                    p.push(param(
                        "intensity",
                        "Сила эффекта",
                        l.intensity,
                        0.,
                        100.,
                        1.,
                        "%",
                    ))
                }
                if l.has_video
                    || matches!(&l.source,Source::File(path) if !crate::package::is_still(path))
                {
                    p.push(param(
                        "layer-volume",
                        "Звук слоя",
                        l.volume as f32,
                        0.,
                        100.,
                        1.,
                        "%",
                    ));
                }
                for (i, e) in l.motion.passes.iter().enumerate() {
                    p.push(param(
                        &format!("pkg-{i}"),
                        &format!("{}  ·  {}", e.label(), i + 1),
                        e.gain * 100.,
                        0.,
                        200.,
                        1.,
                        "%",
                    ));
                }
                p.extend([
                    param("speed", "Скорость", l.speed, 0., 4., 0.05, "×"),
                    param("alpha", "Непрозрачность", l.alpha, 0., 100., 1., "%"),
                    param("zoom", "Масштаб", l.zoom, 1., 300., 1., "%"),
                ]);
            }
            1 => p.extend([
                param("x", "По горизонтали", l.x, -100., 100., 0.5, "%"),
                param("y", "По вертикали", l.y, -100., 100., 0.5, "%"),
                param("zoom", "Масштаб", l.zoom, 1., 300., 1., "%"),
                param("angle", "Поворот", l.angle, -180., 180., 1., "°"),
                param("alpha", "Непрозрачность", l.alpha, 0., 100., 1., "%"),
                param(
                    "duration",
                    "Длина цикла",
                    self.scene.duration,
                    1.,
                    120.,
                    1.,
                    " с",
                ),
            ]),
            _ => p.extend([
                param("intensity", "Сила эффекта", l.intensity, 0., 100., 1., "%"),
                param("red", "Красный", l.color[0] * 100., 0., 160., 1., "%"),
                param("green", "Зелёный", l.color[1] * 100., 0., 160., 1., "%"),
                param("blue", "Синий", l.color[2] * 100., 0., 160., 1., "%"),
                param("alpha", "Непрозрачность", l.alpha, 0., 100., 1., "%"),
            ]),
        }
        if self.params.row_count() == p.len() {
            for (i, v) in p.into_iter().enumerate() {
                self.params.set_row_data(i, v);
            }
        } else {
            self.params.set_vec(p);
        }
    }
    pub fn start(&mut self, ui: &Engine) {
        if self.undo.last() != Some(&self.scene) {
            self.undo.push(self.scene.clone());
            if self.undo.len() > 60 {
                self.undo.remove(0);
            }
        }
        self.redo.clear();
        let l = &self.scene.layers[self.current];
        self.origin = [l.x, l.y];
        ui.set_can_redo(false);
        ui.set_can_undo(true);
    }
    pub fn drag(&mut self, ui: &Engine, x: f32, y: f32) {
        let l = &mut self.scene.layers[self.current];
        l.x = (self.origin[0] + x).clamp(-100., 100.);
        l.y = (self.origin[1] + y).clamp(-100., 100.);
        self.record(ui);
        if self.tab == 1 {
            self.sliders(ui);
        }
    }
    fn record(&mut self, ui: &Engine) {
        let l = &mut self.scene.layers[self.current];
        if !matches!(l.source, Source::Sound(..)) && !l.keys.is_empty() {
            ui.set_playing(false);
            l.add_key(ui.get_seconds().min(self.scene.duration));
            ui.set_keys(ModelRc::new(VecModel::from(
                l.keys.iter().map(|k| k.time).collect::<Vec<_>>(),
            )));
        }
    }
    pub fn change(&mut self, ui: &Engine, key: &str, v: f32) {
        let l = &mut self.scene.layers[self.current];
        match key {
            _ if key.starts_with("pkg-") => {
                if let Ok(i) = key[4..].parse::<usize>()
                    && let Some(p) = l.motion.passes.get_mut(i)
                {
                    p.gain = (v * 0.01).clamp(0., 2.);
                }
            }
            "brightness" => {
                if let Some(e) = &mut l.motion.emitter {
                    e.material.brightness = v;
                }
            }
            "sway" => {
                if let Some(e) = &mut l.motion.emitter {
                    let a = &mut e.material.amplitude;
                    *a = [v * a[0] / a[1].max(0.001), v];
                }
            }
            "amount" => l.amount = v,
            "size" => l.size = v,
            "layer-volume" => l.volume = v.round().clamp(0., 100.) as u8,
            "speed" => l.speed = v,
            "direction" => l.direction = v,
            "spread" => l.spread = v,
            "alpha" => l.alpha = v,
            "zoom" => l.zoom = v,
            "x" => l.x = v,
            "y" => l.y = v,
            "angle" => l.angle = v,
            "intensity" => l.intensity = v,
            "red" => l.color[0] = v / 100.,
            "green" => l.color[1] = v / 100.,
            "blue" => l.color[2] = v / 100.,
            "duration" => {
                let ratio = v / self.scene.duration;
                for layer in &mut self.scene.layers {
                    for k in &mut layer.keys {
                        k.time = (k.time * ratio).min(v);
                    }
                }
                self.scene.duration = v;
                ui.set_seconds((ui.get_seconds() * ratio).min(v));
                self.refresh(ui);
            }
            _ => return,
        }
        if matches!(key, "alpha" | "zoom" | "x" | "y" | "angle") {
            self.record(ui);
        }
        self.sliders(ui);
    }
    pub fn seek(&mut self, ui: &Engine, t: f32) {
        ui.set_seconds(t);
        ui.set_playing(false);
        for l in &mut self.scene.layers {
            if !l.keys.is_empty() {
                l.set_pose(l.pose(t, self.scene.duration));
            }
        }
        self.sliders(ui);
    }
    pub fn add(&mut self, ui: &Engine, l: Layer) -> Result<()> {
        ensure!(self.scene.layers.len() < 64, "До 64 слоёв в сцене");
        self.start(ui);
        self.current = self.scene.layers.len();
        self.scene.layers.push(l);
        self.tab = 0;
        self.refresh(ui);
        Ok(())
    }
    pub fn cmd(&mut self, ui: &Engine, key: &str, i: i32) -> Result<bool> {
        let idx = (i.max(0) as usize).min(self.scene.layers.len() - 1);
        let time = ui.get_seconds().min(self.scene.duration);
        match key {
            "begin" | "begin-drag" => {
                self.start(ui);
                return Ok(false);
            }
            "shader" | "code" => {
                let l = &self.scene.layers[self.current];
                ui.set_new_shader(key == "shader");
                ui.set_shader_error("".into());
                ui.set_shader_code(if key == "shader" {
                    "".into()
                } else {
                    l.glsl.as_deref().unwrap_or("").into()
                });
                ui.set_shader_open(true);
                return Ok(false);
            }
            "example" => {
                ui.set_shader_code(crate::webgl::EXAMPLE.into());
                return Ok(false);
            }
            "compile" => {
                let code = ui.get_shader_code().to_string();
                if let Err(e) = crate::webgl::compile(&code) {
                    ui.set_shader_error(
                        format!("{e:#}")
                            .lines()
                            .take(4)
                            .collect::<Vec<_>>()
                            .join(" ")
                            .into(),
                    );
                    return Ok(false);
                }
                if ui.get_new_shader() {
                    self.add(
                        ui,
                        Layer {
                            name: "WebGL".into(),
                            glsl: Some(code),
                            glsl_enabled: true,
                            ..Layer::default()
                        },
                    )?;
                } else {
                    self.start(ui);
                    let l = &mut self.scene.layers[self.current];
                    l.glsl = Some(code);
                    l.glsl_enabled = true;
                }
                ui.set_shader_open(false);
            }
            "disable" => {
                self.start(ui);
                self.scene.layers[self.current].glsl_enabled = false;
                ui.set_shader_open(false);
            }
            "layer" => {
                self.current = idx;
                if matches!(self.scene.layers[idx].source, Source::Sound(..)) {
                    self.tab = 0;
                }
            }
            "tab" => self.tab = i,
            "undo" => {
                if let Some(s) = self.undo.pop() {
                    self.redo.push(std::mem::replace(&mut self.scene, s));
                }
            }
            "redo" => {
                if let Some(s) = self.redo.pop() {
                    self.undo.push(std::mem::replace(&mut self.scene, s));
                }
            }
            "builtin" => self.add(ui, Layer::shader(0))?,
            "particles" => self.add(ui, Layer::particles(1))?,
            "clock" => self.add(
                ui,
                Layer {
                    source: Source::Clock(0),
                    name: "Часы".into(),
                    width: 0.31,
                    height: 0.14,
                    ..Layer::default()
                },
            )?,
            "next-key" => {
                let k = &self.scene.layers[self.current].keys;
                if let Some(p) = k
                    .iter()
                    .find(|p| p.time > time + 0.01)
                    .or_else(|| k.first())
                {
                    self.seek(ui, p.time);
                }
            }
            _ => {
                self.start(ui);
                let l = &mut self.scene.layers[self.current];
                match key {
                    "style" => match self.tab {
                        1 => l.smooth = !l.smooth,
                        2 => l.effect = next(l.effect, i, EFFECTS.len()),
                        _ => match &mut l.source {
                            Source::Shader => {
                                l.glsl_enabled = false;
                                l.style = next(l.style, i, SHADERS.len());
                                l.name = SHADERS[l.style].into();
                            }
                            Source::Particles => {
                                l.style = next(l.style, i, PARTICLES.len());
                                l.name = PARTICLES[l.style].into();
                                l.direction = if matches!(l.style, 2 | 4) { 180. } else { 0. };
                                if l.style == 3 && l.size < 6. {
                                    l.size = 12.;
                                }
                            }
                            Source::Clock(style) => *style = next(*style, i, 3),
                            _ => l.effect = next(l.effect, i, EFFECTS.len()),
                        },
                    },
                    "key" => {
                        ui.set_playing(false);
                        l.add_key(time);
                        self.tab = 1;
                    }
                    "drop-key" => {
                        if let Some((j, _)) = l.keys.iter().enumerate().min_by(|(_, a), (_, b)| {
                            (time - a.time).abs().total_cmp(&(time - b.time).abs())
                        }) {
                            l.keys.remove(j);
                        }
                    }
                    "eye" => self.scene.layers[idx].visible = !self.scene.layers[idx].visible,
                    "delete" if self.scene.layers.len() > 1 => {
                        self.scene.layers.remove(idx);
                        self.current = idx;
                    }
                    "up" | "down" => {
                        let dst = if key == "up" {
                            (idx + 1).min(self.scene.layers.len() - 1)
                        } else {
                            idx.saturating_sub(1)
                        };
                        self.scene.layers.swap(idx, dst);
                        self.current = dst;
                    }
                    _ => return Ok(false),
                }
            }
        }
        self.current = self.current.min(self.scene.layers.len() - 1);
        self.refresh(ui);
        if matches!(key, "undo" | "redo") {
            ui.set_input(self.scene.name.as_str().into());
        }
        Ok(!matches!(key, "layer" | "tab"))
    }
}
