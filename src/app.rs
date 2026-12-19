use crate::{Choice, Engine, Tile, editor::Editor, model::*, package, runtime::*};
use anyhow::{Result, ensure};
use slint::{ComponentHandle, Image, ModelRc, Rgba8Pixel, SharedPixelBuffer, VecModel};
use std::{
    fs,
    path::PathBuf,
    sync::mpsc::{self, Receiver, Sender},
    thread,
    time::{Duration, Instant},
};
use windows::{
    Win32::UI::{Shell::ShellExecuteW, WindowsAndMessaging::SW_SHOW},
    core::w,
};

fn image(bytes: &[u8], w: u32, h: u32) -> Image {
    Image::from_rgba8(SharedPixelBuffer::<Rgba8Pixel>::clone_from_slice(
        bytes, w, h,
    ))
}
fn haze(t: f32) -> Image {
    let mut buffer = SharedPixelBuffer::<slint::Rgb8Pixel>::new(216, 136);
    for (i, p) in buffer.make_mut_slice().iter_mut().enumerate() {
        let x = (i % 216) as f32 / 216.;
        let y = (i / 216) as f32 / 136.;
        let u = y - 0.64
            + 0.27 * (x * 4.2 + t * 0.15).sin()
            + 0.048 * (x * 14. + y * 4. - t * 0.09).cos();
        let k = 1. / (1. + 27. * u * u);
        let v = 11. + x * 9. + (10. + 27. * x) * (k + 0.36 / (1. + 80. * (u + 0.1).powi(2)));
        *p = slint::Rgb8Pixel::new(v as u8, v as u8, (v * 1.07) as u8 + 1);
    }
    Image::from_rgb8(buffer)
}
fn settings(p: &Prefs, audio: bool) -> ModelRc<Choice> {
    let choice = |key: &str, title: &str, desc: &str, selected: i32, options: &[&str]| Choice {
        key: key.into(),
        title: title.into(),
        desc: desc.into(),
        selected,
        options: ModelRc::new(VecModel::from(
            options.iter().map(|s| (*s).into()).collect::<Vec<_>>(),
        )),
    };
    if audio {
        let s = &p.sound;
        let modes = &["Без звука", "25 %", "100 %"];
        return ModelRc::new(VecModel::from(vec![
            choice(
                "sound",
                "Звук обоев",
                "Воспроизведение на рабочем столе",
                i32::from(s.enabled),
                &["Выключен", "Включён"],
            ),
            choice(
                "volume",
                "Громкость",
                "Когда все окна закрыты или свёрнуты",
                0,
                &[],
            ),
            choice(
                "sound-window",
                "Открыто окно",
                "Есть видимое окно, включая EverEngine",
                s.window as _,
                modes,
            ),
            choice(
                "sound-max",
                "Окно развёрнуто",
                "Приложение занимает рабочую область",
                s.maximized as _,
                modes,
            ),
            choice(
                "sound-full",
                "Полный экран",
                "Игра, фильм или презентация",
                s.fullscreen as _,
                modes,
            ),
            choice(
                "sound-battery",
                "От батареи",
                "Ограничение громкости без питания",
                s.battery as _,
                modes,
            ),
        ]));
    }
    let modes = &["Продолжать", "Пауза", "Выгружать"];
    ModelRc::new(VecModel::from(vec![
        choice(
            "fps",
            "Частота кадров",
            "Максимум FPS на рабочем столе",
            p.fps as _,
            &["15", "24", "30", "45", "60", "90", "120", "144"],
        ),
        choice(
            "quality",
            "Разрешение",
            "Меньше пикселей — ниже нагрузка на GPU",
            p.quality as _,
            &["100 %", "75 %", "50 %"],
        ),
        choice(
            "fit",
            "Масштабирование",
            "Как разместить сцену на экране",
            p.fit as _,
            &["Заполнить", "Вписать", "Растянуть"],
        ),
        choice(
            "full",
            "Полный экран",
            "Игра, фильм или презентация",
            p.fullscreen.index(),
            modes,
        ),
        choice(
            "max",
            "Окно развёрнуто",
            "Окно занимает рабочую область",
            p.maximized.index(),
            modes,
        ),
        choice(
            "pressure",
            "Нагрузка на GPU",
            "Авто — пауза, при нехватке VRAM — выгрузка",
            p.pressure as _,
            &["Выкл.", "Пауза", "Авто", "Выгружать"],
        ),
        choice(
            "battery",
            "От батареи",
            "При отключении питания",
            p.battery.index(),
            modes,
        ),
    ]))
}
fn load() -> Result<Library> {
    let path = data().join("library.json");
    if !path.is_file() {
        return Ok(Library::default());
    }
    ensure!(
        fs::metadata(&path)?.len() <= 64 << 20,
        "Библиотека слишком большая"
    );
    let lib: Library = serde_json::from_slice(&fs::read(path)?)?;
    ensure!(
        lib.scenes.len() >= SHADERS.len() && lib.selected < lib.scenes.len(),
        "Некорректная библиотека"
    );
    for s in lib.scenes.iter().chain(lib.active.iter()) {
        s.validate()?;
    }
    Ok(lib)
}
enum Job {
    Add(Vec<Scene>, usize, bool),
    Error(String),
    Done,
}
pub struct App {
    pub lib: Library,
    editor: Editor,
    covered: bool,
    flash: Option<Instant>,
    drag_pending: Option<(f32, f32)>,
    thumbs: Vec<Image>,
    posters: crate::posters::Queue,
    revision: u64,
    pub preview: Worker,
    pub desktop: Worker,
    pub visible: bool,
    drops: Vec<PathBuf>,
    last_drop: Instant,
    last: Option<Vec<u8>>,
    deadline: Instant,
    start: Instant,
    last_haze: Instant,
    jobs: Receiver<Job>,
    sender: Sender<Job>,
    error: bool,
    save_volume: Option<Instant>,
}
impl App {
    pub fn new(ui: &Engine, stats: bool) -> Result<Self> {
        fs::create_dir_all(data())?;
        let lib = match load() {
            Ok(l) => l,
            Err(e) => {
                fs::copy(
                    data().join("library.json"),
                    data().join(format!("library.{}.bak", chrono::Local::now().timestamp())),
                )?;
                ui.set_message(format!("Создана резервная копия библиотеки. {e}").into());
                Library::default()
            }
        };
        let editor = Editor::new(lib.scenes[lib.selected].clone());
        let thumbs = vec![Image::default(); lib.scenes.len()];
        let (sender, jobs) = mpsc::channel();
        let now = Instant::now();
        ui.set_haze(haze(0.));
        ui.set_playing(true);
        let a = Self {
            covered: false,
            flash: None,
            drag_pending: None,
            lib,
            editor,
            thumbs,
            posters: crate::posters::Queue::new(),
            revision: 0,
            preview: Worker::spawn(true, false),
            desktop: Worker::spawn(false, stats),
            visible: false,
            drops: vec![],
            last_drop: now,
            last: None,
            deadline: now + Duration::from_secs(8),
            start: now,
            last_haze: now,
            jobs,
            sender,
            error: false,
            save_volume: None,
        };
        a.editor.bind(ui);
        a.refresh(ui);
        a.play(ui);
        Ok(a)
    }
    fn persist(&self) -> Result<()> {
        package::atomic_write(
            &data().join("library.json"),
            &serde_json::to_vec_pretty(&self.lib)?,
        )
    }
    fn scene(&self, ui: &Engine) -> &Scene {
        if ui.get_page() == 1 {
            &self.editor.scene
        } else {
            &self.lib.scenes[self.lib.selected]
        }
    }
    fn play(&self, ui: &Engine) {
        self.desktop.push(Request {
            scene: self.lib.active.clone(),
            prefs: self.lib.prefs.clone(),
            paused: ui.get_paused(),
            ..Default::default()
        });
    }
    fn preview(&mut self, ui: &Engine, seek: Option<f32>, reload: bool) {
        self.revision += 1;
        if !self.visible || ui.get_page() > 1 || ui.get_covered() {
            self.preview.push(Request::default());
            ui.set_busy(false);
            return;
        }
        if reload {
            ui.set_busy(true);
            self.error = false;
            self.last = None;
        }
        let s = self.scene(ui).clone();
        ui.set_span(s.duration);
        self.preview.push(Request {
            scene: Some(s),
            prefs: self.lib.prefs.clone(),
            paused: !ui.get_playing(),
            revision: self.revision,
            focus: self
                .flash
                .filter(|_| ui.get_page() == 1)
                .map(|t| (self.editor.current, t)),
            seek,
        });
    }
    fn tiles(&self, ui: &Engine) {
        let cards = self
            .lib
            .scenes
            .iter()
            .enumerate()
            .map(|(i, s)| Tile {
                title: s.name.as_str().into(),
                index: i as i32,
                image: self.thumbs[i].clone(),
                active: self.lib.active.as_ref() == Some(s),
            })
            .collect::<Vec<_>>();
        ui.set_tiles(ModelRc::new(VecModel::from(cards)));
        ui.set_index(self.lib.selected as _);

        ui.set_total(self.lib.scenes.len() as _);
    }
    fn refresh(&self, ui: &Engine) {
        let s = &self.lib.scenes[self.lib.selected];
        ui.set_scene_name(s.name.as_str().into());
        ui.set_applied(self.lib.active.as_ref() == Some(s));
        ui.set_running(self.lib.active.is_some());
        ui.set_running_name(
            self.lib
                .active
                .as_ref()
                .map_or("", |s| s.name.as_str())
                .into(),
        );
        ui.set_subtitle(
            format!(
                "{}   ·   до {} FPS{}",
                s.kind(),
                self.lib.prefs.hz(),
                if s.layers.iter().any(|l| l.glsl.is_some() && !l.glsl_enabled) {
                    "   ·   GLSL отключён"
                } else if s.imported {
                    "   ·   частичная совместимость"
                } else {
                    ""
                }
            )
            .into(),
        );
        ui.set_volume(self.lib.prefs.sound.volume.min(100) as i32);
        ui.set_sound_on(self.lib.prefs.sound.enabled);
        ui.set_settings(settings(&self.lib.prefs, ui.get_sound_tab()));
        self.tiles(ui);
    }
    pub fn notice(&mut self, ui: &Engine, msg: &str) {
        ui.set_message(msg.into());
        self.deadline = Instant::now() + Duration::from_secs(6);
    }
    fn pick(&mut self, ui: &Engine, i: usize) -> Result<()> {
        ensure!(i < self.lib.scenes.len(), "Сцена недоступна");
        if i != self.lib.selected {
            self.lib.selected = i;
            self.editor = Editor::new(self.lib.scenes[i].clone());
            self.editor.bind(ui);
        }
        ui.set_scroll_goal(0.);
        ui.set_page(0);
        ui.set_seconds(0.);
        ui.set_playing(true);
        ui.set_message("".into());
        self.refresh(ui);
        self.preview(ui, Some(0.), true);
        self.persist()
    }
    pub fn show(&mut self, ui: &Engine) -> Result<()> {
        ui.show()?;
        ui.window().set_minimized(false);
        self.visibility(ui, true);
        Ok(())
    }
    pub fn visibility(&mut self, ui: &Engine, visible: bool) {
        if visible == self.visible {
            return;
        }
        self.visible = visible;
        if visible {
            for (scene, img) in self.lib.scenes.iter().zip(&self.thumbs).skip(SHADERS.len()) {
                if img.size().width == 0 {
                    self.posters.request(scene);
                }
            }
        }
        self.preview(
            ui,
            if visible {
                Some(ui.get_seconds())
            } else {
                None
            },
            true,
        );
        if !visible {
            ui.set_frame(Image::default());
            self.last = None;
        }
    }
    pub fn files(&mut self, ui: &Engine, event: &slint::winit_030::winit::event::WindowEvent) {
        use slint::winit_030::winit::event::WindowEvent::*;
        match event {
            HoveredFile(_) => ui.set_dragging(true),
            HoveredFileCancelled => ui.set_dragging(false),
            DroppedFile(path) => {
                ui.set_dragging(false);
                if self.drops.len() < 256 {
                    self.drops.push(path.clone());
                }
                self.last_drop = Instant::now();
            }
            _ => {}
        }
    }
    pub fn import(&mut self, ui: &Engine, paths: Vec<PathBuf>, layer: bool) {
        if paths.is_empty() {
            return;
        }
        self.notice(ui, "Открываю файлы…");
        let sender = self.sender.clone();
        thread::spawn(move || {
            let mut list = vec![];
            for path in paths {
                if layer && package::is_sound(&path) && path.is_file() {
                    list.push(path);
                } else {
                    package::gather(&path, &mut list, 0);
                }
            }
            let mut scenes = vec![];
            let mut fail = 0;
            let mut error = "Выберите видео, картинку, проект или пакет .pkg".into();
            for p in list {
                if layer && package::is_sound(&p) {
                    let name = p
                        .file_stem()
                        .unwrap_or_default()
                        .to_string_lossy()
                        .to_string();
                    scenes.push(Scene::new(
                        name.clone(),
                        Layer {
                            name,
                            source: Source::Sound(p, None),
                            ..Layer::default()
                        },
                    ));
                    continue;
                }
                match package::import(&p).and_then(|s| {
                    s.validate()?;
                    Ok(s)
                }) {
                    Ok(s) => {
                        if !layer
                            && !matches!(s.layers.first().map(|l| &l.source), Some(Source::File(_)))
                            && let Ok(Some(img)) = package::preview(&p)
                        {
                            let _ = crate::posters::cache(&s, &img);
                        }
                        scenes.push(s)
                    }
                    Err(e) => {
                        fail += 1;
                        error = format!(
                            "{} · {e:#}",
                            p.file_name().unwrap_or_default().to_string_lossy()
                        );
                    }
                }
            }
            let _ = sender.send(if scenes.is_empty() {
                Job::Error(error)
            } else {
                Job::Add(scenes, fail, layer)
            });
        });
    }
    fn add(&mut self, ui: &Engine, scenes: Vec<Scene>, fail: usize, layer: bool) -> Result<()> {
        let n = scenes.len();
        if layer {
            for s in scenes {
                for mut l in s.layers {
                    if matches!(l.source, Source::File(_)) {
                        l.zoom = 60.;
                    }
                    self.editor.add(ui, l)?;
                }
            }
            ui.set_page(1);
            self.preview(ui, None, true);
        } else {
            let mut first = None;
            for scene in scenes {
                let i = self
                    .lib
                    .scenes
                    .iter()
                    .position(|v| v == &scene)
                    .unwrap_or_else(|| {
                        self.lib.scenes.push(scene);
                        self.thumbs.push(Image::default());
                        self.thumbs.len() - 1
                    });
                if self.thumbs[i].size().width == 0 {
                    self.posters.request(&self.lib.scenes[i]);
                }
                first.get_or_insert(i);
            }
            if let Some(i) = first {
                self.pick(ui, i)?;
            }
        }
        if fail != 0 {
            self.notice(ui, &format!("Открыто проектов — {n}. Пропущено — {fail}."));
        } else {
            ui.set_message("".into());
        }
        Ok(())
    }
    fn save(&mut self, ui: &Engine) -> Result<()> {
        self.editor.scene.validate()?;
        ensure!(
            !self.editor.scene.name.trim().is_empty(),
            "Дайте сцене название"
        );
        let i = self.lib.selected;
        let s = self.editor.scene.clone();
        if i < SHADERS.len()
            || self.lib.scenes[i].imported
            || self.lib.scenes[i]
                .layers
                .iter()
                .any(|l| matches!(l.source, Source::File(_) | Source::Tex(..)))
                && self.lib.scenes[i].layers.len() == 1
        {
            self.lib.scenes.push(s.clone());
            self.thumbs.push(ui.get_frame());
            self.lib.selected = self.thumbs.len() - 1;
        } else {
            self.lib.scenes[i] = s.clone();
            self.thumbs[i] = ui.get_frame();
        }
        ui.set_scroll_goal(0.);
        if let Some(b) = &self.last {
            thumbnail(&s, b);
        }
        self.refresh(ui);
        self.persist()?;
        self.notice(ui, "Сцена сохранена в библиотеке");
        Ok(())
    }
    pub fn cmd(&mut self, ui: &Engine, k: &str, i: i32) -> Result<()> {
        self.flush_drag(ui);
        if k == "layer" {
            self.flash = Some(Instant::now());
            ui.set_flash(1.);
        } else if !matches!(k, "begin" | "begin-drag") {
            self.flash = None;
            ui.set_flash(0.);
        }
        let idx = i.max(0) as usize;
        match k {
            "show" => self.show(ui)?,
            "dismiss" => ui.set_message("".into()),
            "page" => {
                if ui.get_page() == i {
                    return Ok(());
                }
                ui.set_page(i);
                ui.set_message("".into());
                ui.set_playing(true);
                ui.set_seconds(0.);
                self.refresh(ui);
                self.preview(ui, Some(0.), true);
            }
            "pick" => self.pick(ui, idx)?,

            "remove" if self.lib.selected >= 5 => {
                let j = self.lib.selected;
                self.lib.scenes.remove(j);
                self.thumbs.remove(j);
                self.lib.selected = usize::MAX;
                self.pick(ui, j - 1)?;
                self.notice(ui, "Убрано из библиотеки. Исходные файлы сохранены.");
            }
            "folder" | "import" | "media" => {
                let dialog = rfd::FileDialog::new().set_title("Добавить в EverEngine");
                let paths = if k == "folder" {
                    dialog.pick_folder().into_iter().collect()
                } else {
                    let dialog = if k == "media" {
                        dialog.add_filter("Медиа", &[package::FORMATS, package::AUDIO].concat())
                    } else {
                        dialog
                    };
                    dialog
                        .add_filter("Обои", package::FORMATS)
                        .pick_files()
                        .unwrap_or_default()
                };
                self.import(ui, paths, k == "media");
            }
            "preview" => {
                ui.set_playing(!ui.get_playing());
                self.preview(ui, None, false);
            }
            "apply" => {
                ensure!(
                    !self.error && !ui.get_busy(),
                    "Дождитесь успешной загрузки сцены"
                );
                self.lib.active = Some(self.scene(ui).clone());
                ui.set_paused(false);
                ui.set_state("Загрузка".into());
                self.play(ui);
                self.refresh(ui);
                self.persist()?;
                if ui.get_page() == 1 {
                    self.notice(ui, "Обои установлены");
                }
            }
            "stop" => {
                self.lib.active = None;
                ui.set_paused(false);
                self.play(ui);
                self.refresh(ui);
                self.persist()?;
            }
            "pause" => {
                if self.lib.active.is_some() {
                    ui.set_paused(!ui.get_paused());
                    self.play(ui);
                }
            }
            "save" => self.save(ui)?,
            "export" => {
                ensure!(
                    !self.error && !ui.get_busy(),
                    "Дождитесь загрузки предпросмотра"
                );
                if let Some(p) = rfd::FileDialog::new()
                    .set_title("Экспорт сцены")
                    .set_file_name("scene.pkg")
                    .add_filter("EverEngine PKG", &["pkg"])
                    .save_file()
                {
                    let scene = self.editor.scene.clone();
                    let cover = self.last.clone();
                    let tx = self.sender.clone();
                    self.notice(ui, "Сохраняю пакет…");
                    thread::spawn(move || {
                        let job = match package::export(&scene, &p, cover.as_deref()) {
                            Ok(_) => Job::Done,
                            Err(e) => Job::Error(format!("{e:#}")),
                        };
                        let _ = tx.send(job);
                    });
                }
            }
            "settings-tab" => {
                ui.set_sound_tab(i == 1);
                self.refresh(ui);
            }
            "sound" | "mute" | "sound-window" | "sound-max" | "sound-full" | "sound-battery" => {
                let sound = &mut self.lib.prefs.sound;
                let v = i.clamp(0, 2) as u8;
                match k {
                    "mute" => sound.enabled = !sound.enabled,
                    "sound" => sound.enabled = v == 1,
                    "sound-window" => sound.window = v,
                    "sound-max" => sound.maximized = v,
                    "sound-full" => sound.fullscreen = v,
                    _ => sound.battery = v,
                }
                self.refresh(ui);
                self.play(ui);
                self.persist()?;
            }
            "pressure" | "fps" | "quality" | "fit" | "full" | "max" | "battery" | "reset" => {
                let p = &mut self.lib.prefs;
                match k {
                    "pressure" => p.pressure = idx.min(3),
                    "fps" => p.fps = idx,
                    "quality" => p.quality = idx,
                    "fit" => p.fit = idx,
                    "full" => p.fullscreen = Behavior::at(i),
                    "max" => p.maximized = Behavior::at(i),
                    "battery" => p.battery = Behavior::at(i),
                    _ if ui.get_sound_tab() => p.sound = Sound::default(),
                    _ => {
                        *p = Prefs {
                            sound: p.sound.clone(),
                            ..Prefs::default()
                        }
                    }
                }
                self.refresh(ui);
                self.play(ui);
                self.persist()?;
            }
            "github" => unsafe {
                let _ = ShellExecuteW(
                    None,
                    w!("open"),
                    w!("https://github.com/e3vver/EverEngine"),
                    None,
                    None,
                    SW_SHOW,
                );
            },
            _ => {
                if self.editor.cmd(ui, k, i)? || k == "layer" {
                    self.preview(
                        ui,
                        if matches!(k, "next-key" | "undo" | "redo") {
                            Some(ui.get_seconds())
                        } else {
                            None
                        },
                        false,
                    );
                }
            }
        }
        Ok(())
    }
    pub fn change(&mut self, ui: &Engine, k: &str, v: f32) {
        if k == "volume" {
            let v = v.round().clamp(0., 100.) as u8;
            if self.lib.prefs.sound.volume != v {
                self.lib.prefs.sound.volume = v;
                ui.set_volume(v as _);
                self.play(ui);
                self.save_volume = Some(Instant::now() + Duration::from_millis(250));
            }
            return;
        }
        if k == "seek" {
            self.editor.seek(ui, v);
        } else {
            self.editor.change(ui, k, v);
        }
        self.preview(ui, (k == "seek").then_some(v), false);
    }
    pub fn drag(&mut self, _ui: &Engine, x: f32, y: f32) {
        self.drag_pending = Some((x, y));
    }
    fn flush_drag(&mut self, ui: &Engine) {
        if let Some((x, y)) = self.drag_pending.take() {
            self.editor.drag(ui, x, y);
            self.preview(ui, None, false);
        }
    }
    pub fn rename(&mut self, s: &str) {
        self.editor.scene.name = s.chars().take(100).collect();
    }
    pub fn flush_volume(&mut self) -> Result<()> {
        if self.save_volume.take().is_some() {
            self.persist()?
        }
        Ok(())
    }
    pub fn tick(&mut self, ui: &Engine) {
        if let Some(start) = self.flash {
            let t = start.elapsed().as_secs_f32();
            ui.set_flash((1. - t).max(0.).powi(2));
            if t >= 1. {
                self.flash = None;
            }
        }
        if self.covered != ui.get_covered() {
            self.covered = ui.get_covered();
            self.preview(ui, Some(ui.get_seconds()), false);
        }
        if self.save_volume.is_some_and(|t| Instant::now() >= t)
            && let Err(e) = self.flush_volume()
        {
            self.notice(ui, &e.to_string())
        }
        if !self.drops.is_empty() && self.last_drop.elapsed() > Duration::from_millis(80) {
            let batch = std::mem::take(&mut self.drops);
            self.import(ui, batch, ui.get_page() == 1);
        }
        if self.visible
            && self.last_haze.elapsed() > Duration::from_millis(145)
            && ui.get_page() < 2
        {
            ui.set_haze(haze(self.start.elapsed().as_secs_f32()));
            self.last_haze = Instant::now();
        }
        if !ui.get_message().is_empty() && Instant::now() > self.deadline {
            ui.set_message("".into());
        }
        while let Ok(job) = self.jobs.try_recv() {
            match job {
                Job::Done => self.notice(ui, "Пакет сохранён"),
                Job::Error(e) => self.notice(ui, &e),
                Job::Add(list, n, layer) => {
                    if let Err(e) = self.add(ui, list, n, layer) {
                        self.notice(ui, &e.to_string());
                    }
                }
            }
        }
        let mut changed = false;
        while let Ok((scene, pixels)) = self.posters.ready.try_recv() {
            let photo = image(&pixels, pixels.width(), pixels.height());
            for (s, thumb) in self.lib.scenes.iter().zip(&mut self.thumbs) {
                if s == &scene {
                    *thumb = photo.clone();
                    changed = true;
                }
            }
        }
        if changed {
            self.tiles(ui);
        }
        while let Ok(report) = self.preview.events.try_recv() {
            match report {
                Report::Error(e) => {
                    ui.set_busy(false);
                    self.error = true;
                    ui.set_frame(Image::default());
                    self.notice(ui, &e);
                }
                Report::State(s) if s == "Выгружено · GPU" => {
                    if ui.get_busy() {
                        ui.set_busy(false);
                        ui.set_frame(Image::default());
                        self.notice(ui, "Предпросмотр остановлен из-за нагрузки на GPU");
                    }
                }
                Report::Thumb(i, p) => {
                    self.thumbs[i] = image(&p, 288, 162);
                    self.tiles(ui);
                }
                _ => {}
            }
        }
        while let Ok(report) = self.desktop.events.try_recv() {
            match report {
                Report::State(s) => ui.set_state(s.into()),
                Report::Error(e) => {
                    ui.set_state("Ошибка".into());
                    self.notice(ui, &e);
                }
                _ => {}
            }
        }
        let frame = self.preview.frame.lock().unwrap().take();
        if let Some(f) = frame
            && f.revision == self.revision
            && self.visible
        {
            ui.set_busy(false);
            self.error = false;
            ui.set_frame(image(&f.rgba, PREVIEW_W, PREVIEW_H));
            if ui.get_playing() {
                ui.set_seconds(f.seconds % ui.get_span().max(1.));
            }
            if !f.focused {
                self.last = Some(f.rgba);
            }
        }
        self.flush_drag(ui);
    }
}
fn thumbnail(scene: &Scene, rgba: &[u8]) {
    let scene = scene.clone();
    let bytes = rgba.to_vec();
    thread::spawn(move || {
        if let Some(img) = image::RgbaImage::from_raw(PREVIEW_W, PREVIEW_H, bytes) {
            let thumb = image::imageops::thumbnail(&img, 288, 162);
            let _ = crate::posters::cache(&scene, &thumb);
        }
    });
}
