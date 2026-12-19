use crate::model::{Key, Layer};
use serde::{Deserialize, Serialize};
use serde_json::Value;

pub fn value(v: &Value) -> &Value {
    v.get("value").unwrap_or(v)
}
pub fn number(v: &Value, d: f32) -> f32 {
    value(v)
        .as_f64()
        .map(|n| n as f32)
        .filter(|n| n.is_finite())
        .unwrap_or(d)
}
pub fn vector<const N: usize>(v: &Value, mut d: [f32; N]) -> [f32; N] {
    match value(v) {
        Value::String(s) => {
            for (a, b) in d.iter_mut().zip(s.split_whitespace()) {
                if let Ok(n) = b.parse::<f32>()
                    && n.is_finite()
                {
                    *a = n
                }
            }
        }
        Value::Array(v) => {
            for (a, b) in d.iter_mut().zip(v) {
                *a = number(b, *a)
            }
        }
        _ => {}
    }
    d
}
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Motion {
    pub passes: Vec<Pass>,
    pub tracks: Vec<Track>,
    pub parallax: [f32; 2],
    pub emitter: Option<Box<Emitter>>,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Pass {
    pub kind: u8,
    pub mask: Option<String>,
    pub args: [f32; 6],
    #[serde(default)]
    pub extra: [f32; 20],
    #[serde(default = "unity")]
    pub gain: f32,
}
fn unity() -> f32 {
    1.
}
impl Pass {
    pub fn label(&self) -> &'static str {
        match self.kind {
            1 => "Волны",
            2 => "Смещение",
            3 => "Колыхание",
            4 => "Маска",
            5 => "Радужка",
            6 => "Параллакс",
            7 => "Облака",
            8 => "Блики воды",
            9 => "Линза",
            10 => "Хроматика",
            11 => "VHS",
            12 => "Лучи",
            13 => "Тонирование",
            14 => "Локальный контраст",
            15 => "Свечение",
            16 => "Символы ASCII",
            _ => "Эффект",
        }
    }
}
impl Motion {
    pub fn effects(&mut self, o: &Value, exists: impl Fn(&str) -> bool) {
        let Some(fx) = o["effects"].as_array() else {
            return;
        };
        for e in fx {
            if self.passes.len() >= 16 || value(&e["visible"]).as_bool() == Some(false) {
                continue;
            }
            let Some(name) = e["file"].as_str().and_then(|n| n.rsplit('/').nth(1)) else {
                continue;
            };
            let list = e["passes"]
                .as_array()
                .map(Vec::as_slice)
                .unwrap_or_default();
            let p = list
                .iter()
                .find(|p| value(&p["textures"][1]).is_string())
                .unwrap_or(&e["passes"][0]);
            let mask = value(&p["textures"][1])
                .as_str()
                .filter(|s| !s.is_empty())
                .map(|n| format!("materials/{n}.tex"));
            if mask.as_ref().is_some_and(|s| !exists(s)) {
                continue;
            }
            let prop = |k: &str| {
                let key = format!("ui_editor_properties_{k}");
                list.iter()
                    .rev()
                    .find_map(|p| {
                        let c = &p["constantshadervalues"];
                        c.get(k).or_else(|| c.get(&key))
                    })
                    .unwrap_or(&Value::Null)
            };
            let f = |k: &str, d: f32| number(prop(k), d);
            let xy = |k: &str, d: [f32; 2]| vector(prop(k), d);
            let strength = f("strength", 0.05);
            let speed = f("speed", 1.);
            let scale = f("scale", 20.);
            let dir = f("direction", 0.);
            let (kind, args) = match name {
                "waterwaves" => (1, [dir, speed, strength, scale, f("exponent", 1.), 0.]),
                "shake" if mask.is_some() => {
                    let [x, y] = xy("friction", [1.; 2]);
                    let [a, b] = xy("bounds", [0., 1.]);
                    (2, [x, speed, strength, y, a, b])
                }
                "foliagesway" => (
                    3,
                    [
                        f("phase", 0.),
                        f("speeduv", 1.),
                        strength,
                        scale,
                        f("ratio", 1.),
                        f("power", 1.),
                    ],
                ),
                "opacity" => (4, [f("alpha", 1.), 0., 0., 0., 0., 0.]),
                "iris" => {
                    let [x, y] = xy("scale", [1.; 2]);
                    (
                        5,
                        [
                            f("phase", 0.),
                            speed,
                            f("noiseamount", 1.),
                            x,
                            y,
                            f("rough", 1.),
                        ],
                    )
                }
                "depthparallax" if mask.is_some() => {
                    let [x, y] = xy("scale", [1.; 2]);
                    (6, [f("center", 0.5), 0., f("sens", 1.), x, y, 0.])
                }
                "cloudmotion" => (
                    7,
                    [
                        dir,
                        speed,
                        f("amount", 0.05),
                        f("granularity", 4.),
                        f("granularity_horizontal", 1.),
                        0.,
                    ],
                ),
                "watercaustics" => (
                    8,
                    [
                        f("time_offset", 0.),
                        speed,
                        f("brightness", 1.),
                        f("granularity", 0.1),
                        f("distortion", 1.),
                        f("glow", 1.),
                    ],
                ),
                "fisheye" => {
                    let [x, y] = xy("center", [0.5; 2]);
                    (9, [x, y, f("distortion", 1.), f("size", 1.), 0., 0.])
                }
                "chromaticaberration" => {
                    let [x, y] = xy("center", [0.5; 2]);
                    (10, [x, y, strength, f("center_falloff", 1.), 0., 0.])
                }
                "vhs" => (
                    11,
                    [
                        f("tracking", 0.5),
                        f("distortionspeed", 1.),
                        strength,
                        f("distortionstrength", 1.),
                        f("chromatic", 0.5),
                        f("artifacts", 1.),
                    ],
                ),
                "ascii_art_converter" if mask.is_some() => {
                    let [x, y] = xy("Font Atlas Grid Dimensions", [15., 2.]);
                    (
                        16,
                        [
                            x.clamp(1., 128.),
                            y.clamp(1., 128.),
                            1.,
                            f("resolution_scale", 0.2).clamp(0.01, 2.),
                            f(
                                "Invert Atlas Order (Flip if you want dark text on bright background)",
                                0.,
                            ),
                            number(&p["combos"]["COLORHANDLING"], 0.),
                        ],
                    )
                }
                "tint" => {
                    let [r, g, b] = vector(prop("color"), [1.; 3]);
                    (
                        13,
                        [
                            r,
                            g,
                            f("alpha", 1.),
                            b,
                            number(&p["combos"]["BLENDMODE"], 0.),
                            0.,
                        ],
                    )
                }
                "localcontrast" => {
                    let [x, y] = xy("scale", [1.; 2]);
                    (14, [x, y, strength, 0., 0., 0.])
                }
                "shine" => {
                    let [r, g, b] = vector(prop("color"), [1.; 3]);
                    (
                        15,
                        [
                            dir,
                            f("raylength", 0.),
                            f("rayintensity", 1.),
                            f("raythreshold", 0.5),
                            r,
                            g.max(b),
                        ],
                    )
                }
                "lightshafts" => (
                    12,
                    [
                        f("rayradius", 0.2),
                        f("rayspeed", 1.),
                        f("colorwintensity", 1.),
                        f("noisescale", 1.),
                        f("noiseamount", 0.4),
                        f("phase", 0.),
                    ],
                ),
                _ => continue,
            };
            let mut extra = [0.; 20];
            if kind == 16 {
                extra[..3].copy_from_slice(&vector(prop("Background Color"), [0.; 3]));
                extra[4..7].copy_from_slice(&vector(prop("Foregound Color"), [1.; 3]));
            }
            if kind == 12 || kind == 15 {
                for (j, d) in [[0., 0.], [1., 0.], [1., 1.], [0., 1.]]
                    .into_iter()
                    .enumerate()
                {
                    extra[j * 2..j * 2 + 2].copy_from_slice(&xy(&format!("point{j}"), d));
                }
                extra[8..11].copy_from_slice(&vector(
                    prop(if kind == 12 { "colorastart" } else { "color" }),
                    [1.; 3],
                ));
                extra[11] = f("colorwexponent", 1.);
                extra[12..15].copy_from_slice(&vector(prop("colorend"), [1.; 3]));
                extra[15] = f("raysmoothness", 0.5);
                extra[16..18].copy_from_slice(&xy("rayfeather", [0.1; 2]));
                extra[18..20].copy_from_slice(&xy("rayscale", [1.; 2]));
            }
            self.passes.push(Pass {
                extra,
                kind,
                mask,
                args,
                gain: 1.,
            });
        }
    }
    pub fn animated(&self) -> bool {
        self.parallax != [0.; 2]
            || self
                .passes
                .iter()
                .any(|e| !matches!(e.kind, 4 | 9 | 10 | 13 | 14 | 15 | 16))
            || self.tracks.iter().any(|t| !t.paused)
    }
    pub fn tracks(&mut self, o: &Value, w: f32, h: f32) {
        for (i, (field, ch, factor)) in [
            ("origin", "c0", 100. / w),
            ("origin", "c1", -100. / h),
            ("scale", "c0", 1.),
            ("scale", "c1", 1.),
            ("angles", "c2", -180. / std::f32::consts::PI),
            ("alpha", "c0", 100.),
        ]
        .into_iter()
        .enumerate()
        {
            let anim = &o[field]["animation"];
            let opt = &anim["options"];
            let Some(arr) = anim[ch].as_array() else {
                continue;
            };
            if arr.is_empty() || arr.len() > 4096 {
                continue;
            }
            let handle = |v: &Value| {
                if v["enabled"] == true {
                    Some([number(&v["x"], 0.), number(&v["y"], 0.)])
                } else {
                    None
                }
            };
            let mut keys: Vec<_> = arr
                .iter()
                .map(|k| Knot {
                    frame: number(&k["frame"], 0.),
                    value: number(&k["value"], 0.),
                    left: handle(&k["back"]),
                    right: handle(&k["front"]),
                })
                .collect();
            keys.sort_by(|a, b| a.frame.total_cmp(&b.frame));
            let end = keys.last().unwrap().frame;
            self.tracks.push(Track {
                index: i,
                factor,
                keys,
                fps: number(&opt["fps"], 30.).clamp(0.01, 1000.),
                length: number(&opt["length"], end).max(1.),
                paused: opt["startpaused"] == true,
                once: opt["mode"] == "single",
                pingpong: opt["mode"] == "pingpong",
                relative: opt["relative"].as_bool().unwrap_or(i != 5),
            });
        }
    }
    pub fn apply(&self, seconds: f32, pose: &mut Key) -> [f32; 2] {
        let mut scales = [1.; 2];
        for track in &self.tracks {
            let v = track.sample(seconds) * track.factor;
            match (track.index, track.relative) {
                (0, true) => pose.x += v,
                (0, false) => pose.x = v - 50.,
                (1, true) => pose.y += v,
                (1, false) => pose.y = v + 50.,
                (i @ 2..=3, rel) => scales[i - 2] = v + if rel { 1. } else { 0. },
                (4, true) => pose.angle += v,
                (4, false) => pose.angle = v,
                (5, true) => pose.alpha += v,
                (5, false) => pose.alpha = v,
                _ => {}
            }
        }
        scales
    }
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Track {
    index: usize,
    factor: f32,
    keys: Vec<Knot>,
    fps: f32,
    length: f32,
    paused: bool,
    once: bool,
    pingpong: bool,
    relative: bool,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Knot {
    frame: f32,
    value: f32,
    left: Option<[f32; 2]>,
    right: Option<[f32; 2]>,
}
impl Track {
    fn sample(&self, time: f32) -> f32 {
        if self.keys.is_empty() {
            return 0.;
        }
        let frame = if self.paused { 0. } else { time * self.fps };
        let len = self.length.max(0.01);
        let x = if self.once {
            frame.min(len)
        } else if self.pingpong {
            len - (frame % (len * 2.) - len).abs()
        } else {
            frame % len
        };
        let i = self.keys.partition_point(|k| k.frame <= x);
        if i == 0 {
            return self.keys[0].value;
        }
        let a = &self.keys[i - 1];
        let Some(b) = self.keys.get(i) else {
            return a.value;
        };
        let span = (b.frame - a.frame).max(0.0001);
        let t = (x - a.frame) / span;
        if a.right.is_none() && b.left.is_none() {
            return a.value + t * (b.value - a.value);
        }
        let [dx, dy] = a.right.unwrap_or([0.; 2]);
        let [ex, ey] = b.left.unwrap_or([0.; 2]);
        let bezier = |v: f32, p: f32, q: f32, r: f32, s: f32| {
            let u = 1. - v;
            p * u * u * u + 3. * u * v * (u * q + v * r) + s * v * v * v
        };
        let (mut lo, mut hi) = (0., 1.);
        for _ in 0..15 {
            let m = (lo + hi) * 0.5;
            if bezier(
                m,
                0.,
                (dx / span).clamp(0., 1.),
                (1. + ex / span).clamp(0., 1.),
                1.,
            ) < t
            {
                lo = m
            } else {
                hi = m
            }
        }
        bezier(
            (hi + lo) * 0.5,
            a.value,
            a.value + dy,
            b.value + ey,
            b.value,
        )
    }
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Emitter {
    #[serde(default)]
    pub material: Material,
    pub lifetime: [f32; 2],
    pub size_ratio: f32,
    pub follow: bool,
    pub sphere: bool,
    pub origin: [f32; 2],
    pub velocity: [f32; 4],
    pub gravity: [f32; 2],
    pub drag: f32,
    pub fade: [f32; 2],
    pub oscillate: [f32; 2],
    pub pulse: [f32; 2],
    pub color_min: [f32; 3],
    pub color_max: [f32; 3],
}
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Material {
    pub texture: Option<(std::path::PathBuf, String)>,
    pub additive: bool,
    pub shape: u8,
    pub rotation: [f32; 2],
    pub spin: [f32; 2],
    pub amplitude: [f32; 2],
    pub frequency: [f32; 2],
    pub phase: [f32; 2],
    pub axis: [f32; 2],
    pub inner: f32,
    pub start: f32,
    pub aspect: f32,
    pub brightness: f32,
    pub pulse_depth: [f32; 2],
    pub alpha: [f32; 2],
}
pub fn emitter(l: &mut Layer, o: &Value, def: &Value, canvas: [f32; 2], scale: [f32; 2]) {
    let [w, h] = canvas;
    let [sx, sy] = scale;
    let opts = &o["instanceoverride"];
    let opt = |k: &str| number(&opts[k], 1.);
    let find = |group: &str, name: &str| {
        def[group]
            .as_array()
            .and_then(|a| a.iter().find(|it| it["name"] == name))
            .unwrap_or(&Value::Null)
    };
    let init = |name: &str| find("initializer", name);
    let op = |name: &str| find("operator", name);
    let spawn = &def["emitter"][0];
    let life = init("lifetimerandom");
    let lifetime = [
        number(&life["min"], 2.) * opt("lifetime"),
        number(&life["max"], 4.) * opt("lifetime"),
    ];
    let rate = number(&spawn["rate"], 30.) * opt("rate");
    let count = number(&def["maxcount"], 128.) * opt("count");
    l.amount = (rate * 0.5 * (lifetime[0] + lifetime[1]))
        .min(count)
        .round()
        .clamp(0., 10000.);
    let size = init("sizerandom");
    let max = number(&size["max"], 12.).max(0.01);
    l.size = (max * opt("size") * sy.abs() * 540. / h).clamp(0., 4096.);
    l.alpha *= opt("alpha");
    l.speed = opt("speed");
    l.direction = 0.;
    l.spread = 30.;
    l.color = vector(&opts["colorn"], l.color);
    let dist = &spawn["distancemax"];
    let [dx, dy] = vector(dist, [number(dist, w * 0.5), number(dist, h * 0.5)]);
    let [mx, my] = vector(&spawn["directions"], [1.; 2]);
    l.width = 2. * sx * dx * mx / w;
    l.height = 2. * sy * dy * my / h;
    let [u, v] = vector(&spawn["origin"], [0.; 2]);
    let vel = init("velocityrandom");
    let remap = op("remapvalue");
    let default = if l.style == 1 { [95., 205.] } else { [0.; 2] };
    let [ax, ay] = vector(
        &vel["min"],
        vector(&remap["outputrangemin"], default.map(|n| n * 0.25)),
    );
    let [bx, by] = vector(&vel["max"], vector(&remap["outputrangemax"], default));
    let movement = op("movement");
    let [gx, gy] = vector(&movement["gravity"], [0.; 2]);
    let fade = op("alphafade");
    let flicker = op("oscillatealpha");
    let osc = op("oscillateposition");
    let colors = init("colorrandom");
    let rgb = |k: &str| vector(&colors[k], [255.; 3]).map(|n| n / 255.);
    let cp = spawn["controlpoint"].as_u64().unwrap_or(0) as usize;
    let range = |v: &Value, key: &str, d: f32| {
        let lo = number(&v[format!("{key}min")], d);
        [lo, number(&v[format!("{key}max")], lo)]
    };
    let [mx, my] = vector(&osc["mask"], [1.; 2]);
    let material = Material {
        rotation: range(init("rotationrandom"), "", 0.),
        spin: range(init("angularvelocityrandom"), "", 0.),
        amplitude: range(osc, "scale", 0.),
        frequency: range(osc, "frequency", 1.),
        phase: range(osc, "phase", 0.),
        axis: [mx * sx / w, -my * sy / h],
        inner: (number(&spawn["distancemin"], 0.) / dx.max(0.001)).clamp(0., 1.),
        start: number(&def["starttime"], 0.).max(0.),
        aspect: (sx / sy.max(0.001)).abs().min(20.),
        brightness: 1.,
        pulse_depth: range(flicker, "scale", 0.5),
        alpha: range(init("alpharandom"), "", 1.),
        ..Default::default()
    };
    l.motion.emitter = Some(Box::new(Emitter {
        material,
        lifetime,
        size_ratio: number(&size["min"], max * 0.5) / max,
        follow: def["controlpoint"][cp]["flags"] == 1,
        sphere: spawn["name"] == "sphererandom",
        origin: [u * sx / w, -v * sy / h],
        velocity: [ax * sx / w, -ay * sy / h, bx * sx / w, -by * sy / h],
        gravity: [gx * sx / w, -gy * sy / h],
        drag: number(&movement["drag"], 0.),
        fade: [
            number(&fade["fadeintime"], 0.1),
            number(&fade["fadeouttime"], 0.1),
        ],
        oscillate: [
            number(&osc["scalemax"], 0.) * sy / h,
            number(&osc["frequencymax"], 1.),
        ],
        pulse: [
            number(&flicker["frequencymin"], 0.),
            number(&flicker["frequencymax"], 0.),
        ],
        color_min: rgb("min"),
        color_max: rgb("max"),
    }));
}
