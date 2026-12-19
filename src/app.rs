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

pub(crate) fn image(bytes: &[u8], w: u32, h: u32) -> Image {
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
fn settings(p: &Prefs, tab: i32) -> ModelRc<Choice> {
    let choice = |key: &str, title: &str, desc: &str, selected: i32, options: &[&str]| Choice {
        key: key.into(),
        title: title.into(),
        desc: desc.into(),
        selected,
        options: ModelRc::new(VecModel::from(
            options.iter().map(|s| (*s).into()).collect::<Vec<_>>(),
        )),
    };
    if tab == 1 {
        let s = &p.sound;
        let modes = &["Без звука", "25 %", "100 %"];
        return ModelRc::new(VecModel::from(vec![
            choice(
                "sound",
                "Воспроизведение",
                "Для установленных обоев",
                i32::from(s.enabled),
                &["Выключен", "Включён"],
            ),
            choice(
                "volume",
                "Громкость",
                "Громкость до применения правил",
                0,
                &[],
            ),
            choice(
                "sound-window",
                "Открыто окно",
                "При фокусе на столе звук возвращается",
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
    let all = [
        choice(
            "startup",
            "Запуск с Windows",
            "В трее, без открытия окна",
            i32::from(p.startup),
            &["Выключен", "Включён"],
        ),
        choice(
            "fps",
            "Частота кадров, FPS",
            "Плавность движения обоев",
            p.fps as _,
            &["15", "24", "30", "45", "60", "90", "120", "144"],
        ),
        choice(
            "quality",
            "Разрешение",
            "100 % сохраняет качество",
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
            "Например, браузер на весь экран",
            p.maximized.index(),
            modes,
        ),
        choice(
            "pressure",
            "Нагрузка на GPU",
            "Авто освобождает память при перегрузке",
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
    ];
    let rows = if tab == 0 { &all[..4] } else { &all[4..] };
    ModelRc::new(VecModel::from(rows.to_vec()))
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
    let mut lib: Library = serde_json::from_slice(&fs::read(path)?)?;
    ensure!(
        lib.scenes.len() >= SHADERS.len() && lib.selected < lib.scenes.len(),
        "Некорректная библиотека"
    );
    if lib.edition == 0 {
        for i in 0..SHADERS.len() {
            if lib.scenes[i].name == ["Северное сияние", "Затмение", "Шёлк", "Дюны", "Туман"][i]
            {
                if lib.active.as_ref() == Some(&lib.scenes[i]) {
                    lib.active = Some(Scene::preset(i));
                }
                lib.scenes[i] = Scene::preset(i);
            }
        }
        lib.edition = 1;
    }
    if lib.edition < 2 {
        for i in 0..2 {
            let mut old = Scene::preset(i);
            let l = &mut old.layers[1];
            l.visible = true;
            l.alpha = 76.;
            l.amount = if i == 0 { 350. } else { 800. };
            if lib.scenes[i] == old {
                lib.scenes[i] = Scene::preset(i);
            }
            if lib.active.as_ref() == Some(&old) {
                lib.active = Some(Scene::preset(i));
            }
            if lib.originals.get(&i) == Some(&old) {
                lib.originals.insert(i, Scene::preset(i));
            }
        }
        lib.edition = 2;
    }
    if lib.edition < 3 {
        crate::package::upgrade_effects(&mut lib);
        lib.edition = 3;
    }
    for s in lib
        .scenes
        .iter()
        .chain(lib.active.iter())
        .chain(lib.originals.values())
    {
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
    retired: Vec<(Instant, Scene, Option<Scene>)>,
    pub lib: Library,
    shop: crate::shop::Shop,
    pending_install: Option<u64>,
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
    save_scene: Option<Instant>,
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
        let mut editor = Editor::new(lib.scenes[lib.selected].clone());
        if let Some(i) = lib.selected_layer {
            editor.current = i.min(editor.scene.layers.len() - 1);
        }
        let thumbs = vec![Image::default(); lib.scenes.len()];
        let (sender, jobs) = mpsc::channel();
        let now = Instant::now();
        ui.set_haze(haze(0.));
        ui.set_playing(true);
        let a = Self {
            retired: Vec::new(),
            covered: false,
            shop: Default::default(),
            pending_install: None,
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
            save_scene: None,
        };
        a.editor.bind(ui);
        a.refresh(ui);
        if let Err(e) = crate::startup::sync(a.lib.prefs.startup) {
            ui.set_message(e.to_string().into());
        }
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
        let prefs = self.lib.prefs.clone();
        self.desktop.push(Request {
            scene: self.lib.active.clone(),
            prefs,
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
                modified: self.lib.originals.contains_key(&i),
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
        ui.set_subtitle(s.kind().into());
        ui.set_edited(
            self.lib.originals.contains_key(&self.lib.selected) || self.save_scene.is_some(),
        );
        if self.lib.active.is_none() {
            ui.set_audio_status("Сначала установите обои из библиотеки".into());
        }
        let sound = &self.lib.prefs.sound;
        ui.set_audio_preset(match (sound.window, sound.maximized, sound.fullscreen) {
            (0, 0, 0) => 0,
            (2, 2, 0) => 1,
            (2, 2, 2) => 2,
            _ => -1,
        });
        ui.set_volume(self.lib.prefs.sound.volume.min(100) as i32);
        ui.set_sound_on(self.lib.prefs.sound.enabled);
        ui.set_settings(settings(&self.lib.prefs, ui.get_settings_tab()));
        self.tiles(ui);
    }
    pub fn notice(&mut self, ui: &Engine, msg: &str) {
        ui.set_message(msg.into());
        self.deadline = Instant::now() + Duration::from_secs(6);
    }
    fn pick(&mut self, ui: &Engine, i: usize) -> Result<()> {
        self.autosave(ui)?;
        ensure!(i < self.lib.scenes.len(), "Сцена недоступна");
        if i != self.lib.selected {
            self.lib.selected = i;
            self.lib.selected_layer = None;
            self.editor = Editor::new(self.lib.scenes[i].clone());
            self.editor.bind(ui);
        }
        if ui.get_page() == 4 {
            self.shop.clear(ui);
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
            for (scene, img) in self
                .lib
                .scenes
                .iter()
                .zip(&self.thumbs)
                .enumerate()
                .filter(|(i, _)| *i >= SHADERS.len() || self.lib.originals.contains_key(i))
                .map(|(_, v)| v)
            {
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
            if let Err(e) = self.flush_all(ui) {
                self.notice(ui, &e.to_string());
            }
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
        ui.set_message("".into());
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
            self.schedule_scene(ui);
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
    fn schedule_scene(&mut self, ui: &Engine) {
        self.save_scene = Some(Instant::now() + Duration::from_millis(450));
        ui.set_saving(true);
        ui.set_edited(true);
    }
    fn autosave(&mut self, ui: &Engine) -> Result<()> {
        if self.save_scene.is_none() {
            return Ok(());
        }
        self.editor.scene.validate()?;
        let i = self.lib.selected;
        if self.editor.scene.name.trim().is_empty() {
            self.editor.scene.name = self.lib.scenes[i].name.clone();
            ui.set_input(self.editor.scene.name.as_str().into());
        }
        let s = &self.editor.scene;
        if s != &self.lib.scenes[i] {
            self.lib
                .originals
                .entry(i)
                .or_insert_with(|| self.lib.scenes[i].clone());
            if self.lib.originals.get(&i) == Some(s) {
                self.lib.originals.remove(&i);
            }
            self.lib.scenes[i] = s.clone();
            if let Some(b) = &self.last {
                if let Some(img) = image::RgbaImage::from_raw(PREVIEW_W, PREVIEW_H, b.clone()) {
                    let small = image::imageops::thumbnail(&img, 288, 162);
                    self.thumbs[i] = image(&small, 288, 162);
                }
                thumbnail(s, b);
            }
        }
        self.lib.selected_layer = Some(self.editor.current);
        self.persist()?;
        self.save_scene = None;
        ui.set_saving(false);
        self.refresh(ui);
        Ok(())
    }
    pub fn flush_all(&mut self, ui: &Engine) -> Result<()> {
        self.flush_drag(ui);
        self.autosave(ui)?;
        self.flush_volume()
    }
    fn restore(&mut self, ui: &Engine, i: usize) -> Result<()> {
        self.autosave(ui)?;
        let Some(original) = self.lib.originals.remove(&i) else {
            return Ok(());
        };
        let active = self.lib.active.as_ref() == Some(&self.lib.scenes[i]);
        self.lib.scenes[i] = original.clone();
        if active {
            self.lib.active = Some(original.clone());
            self.play(ui);
        }
        self.thumbs[i] = Image::default();
        self.posters.request(&original);
        if i == self.lib.selected {
            self.editor = Editor::new(original);
            self.lib.selected_layer = None;
            self.editor.bind(ui);
            ui.set_seconds(0.);
            self.preview(ui, Some(0.), true);
        }
        self.refresh(ui);
        self.persist()?;
        self.notice(ui, "Восстановлены исходные обои");
        Ok(())
    }
    pub fn cmd(&mut self, ui: &Engine, k: &str, i: i32) -> Result<()> {
        self.flush_drag(ui);
        if matches!(
            k,
            "pick" | "page" | "apply" | "remove" | "restore" | "export" | "copy"
        ) {
            self.autosave(ui)?;
        }
        if k == "layer" {
            self.flash = Some(Instant::now());
            ui.set_flash(1.);
        } else if !matches!(k, "begin" | "begin-drag") {
            self.flash = None;
            ui.set_flash(0.);
        }
        let idx = i.max(0) as usize;
        match k {
            "startup" => {
                let old = self.lib.prefs.startup;
                crate::startup::sync(i == 1)?;
                self.lib.prefs.startup = i == 1;
                if let Err(e) = self.persist() {
                    self.lib.prefs.startup = old;
                    let _ = crate::startup::sync(old);
                    return Err(e);
                }
                self.refresh(ui);
            }
            "show" => self.show(ui)?,
            "dismiss" => ui.set_message("".into()),
            "page" => {
                if ui.get_page() == i {
                    return Ok(());
                }
                if ui.get_page() == 4 {
                    self.shop.clear(ui);
                }
                ui.set_page(i);
                if i == 4 {
                    self.shop.command(ui, "shop-refresh", 0)?;
                }
                ui.set_message("".into());
                ui.set_playing(true);
                ui.set_seconds(0.);
                self.refresh(ui);
                self.preview(ui, Some(0.), true);
            }
            "pick" => self.pick(ui, idx)?,
            "workshop" | "shop-open" | "shop-source" | "shop-category" | "shop-search"
            | "shop-prev" | "shop-next" | "shop-refresh" | "shop-install" => {
                self.shop.command(ui, k, idx)?
            }

            "remove" if idx >= SHADERS.len() && idx < self.lib.scenes.len() => {
                let current = self.lib.selected;
                let removed = self.lib.scenes.remove(idx);
                let original = self.lib.originals.remove(&idx);
                if self
                    .lib
                    .active
                    .as_ref()
                    .is_some_and(|s| s == &removed || Some(s) == original.as_ref())
                {
                    self.lib.active = None;
                    ui.set_paused(false);
                    self.play(ui);
                }
                self.thumbs.remove(idx);
                self.lib.originals = std::mem::take(&mut self.lib.originals)
                    .into_iter()
                    .filter(|(i, _)| *i != idx)
                    .map(|(i, s)| (if i > idx { i - 1 } else { i }, s))
                    .collect();
                if current == idx {
                    self.lib.selected = usize::MAX;
                    self.pick(ui, idx.min(self.lib.scenes.len() - 1))?;
                } else {
                    if current > idx {
                        self.lib.selected -= 1;
                    }
                    self.refresh(ui);
                    self.persist()?;
                }
                self.retired.push((Instant::now(), removed, original));
                self.notice(ui, "Обои удалены из библиотеки");
            }
            "restore" => self.restore(ui, idx)?,
            "copy" => {
                let mut copy = self.editor.scene.clone();
                copy.name.push_str(" · Копия");
                self.lib.scenes.push(copy.clone());
                self.thumbs.push(self.thumbs[self.lib.selected].clone());
                self.lib.selected = self.thumbs.len() - 1;
                self.lib.selected_layer = None;
                self.editor = Editor::new(copy);
                self.editor.bind(ui);
                self.refresh(ui);
                self.persist()?;
                self.notice(ui, "Копия добавлена в библиотеку");
            }
            "folder" | "import" | "media" | "music" => {
                let dialog = rfd::FileDialog::new().set_title("Добавить в EverEngine");
                let paths = if k == "folder" {
                    dialog.pick_folder().into_iter().collect()
                } else {
                    let dialog = if k == "media" {
                        dialog.add_filter("Медиа", &[package::FORMATS, package::AUDIO].concat())
                    } else {
                        dialog
                    };
                    let dialog = if k == "music" {
                        dialog.add_filter("Музыка", package::AUDIO)
                    } else {
                        dialog.add_filter("Обои", package::FORMATS)
                    };
                    dialog.pick_files().unwrap_or_default()
                };
                self.import(ui, paths, matches!(k, "media" | "music"));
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
                ui.set_audio_status("".into());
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
                ui.set_settings_tab(i);
                ui.set_advanced_sound(false);
                self.refresh(ui);
            }
            "sound-preset" | "sound" | "mute" | "sound-window" | "sound-max" | "sound-full"
            | "sound-battery" => {
                let sound = &mut self.lib.prefs.sound;
                let v = i.clamp(0, 2) as u8;
                match k {
                    "sound-preset" => {
                        sound.enabled = true;
                        sound.window = if v == 0 { 0 } else { 2 };
                        sound.maximized = sound.window;
                        sound.fullscreen = if v == 2 { 2 } else { 0 };
                    }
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
                    _ if ui.get_settings_tab() == 1 => p.sound = Sound::default(),
                    _ if ui.get_settings_tab() == 0 => {
                        let d = Prefs::default();
                        (p.fps, p.quality, p.fit) = (d.fps, d.quality, d.fit);
                    }
                    _ => {
                        let d = Prefs::default();
                        (p.fullscreen, p.maximized, p.pressure, p.battery) =
                            (d.fullscreen, d.maximized, d.pressure, d.battery);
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
                    if !matches!(k, "layer" | "next-key") {
                        self.schedule_scene(ui);
                    }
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
            self.schedule_scene(ui);
        }
        self.preview(ui, (k == "seek").then_some(v), false);
    }
    pub fn drag(&mut self, _ui: &Engine, x: f32, y: f32) {
        self.drag_pending = Some((x, y));
    }
    fn flush_drag(&mut self, ui: &Engine) {
        if let Some((x, y)) = self.drag_pending.take() {
            self.editor.drag(ui, x, y);
            self.schedule_scene(ui);
            self.preview(ui, None, false);
        }
    }
    pub fn rename(&mut self, ui: &Engine, s: &str) {
        self.schedule_scene(ui);
        self.editor.scene.name = s.chars().take(100).collect();
    }
    pub fn flush_volume(&mut self) -> Result<()> {
        if self.save_volume.take().is_some() {
            self.persist()?
        }
        Ok(())
    }
    pub fn tick(&mut self, ui: &Engine) {
        self.retired.retain(|(when, removed, original)| {
            if when.elapsed() < Duration::from_millis(650) {
                return true;
            }
            crate::cleanup::release(&self.lib, removed, original.as_ref());
            false
        });
        if self.visible && ui.get_page() < 2 {
            *self.preview.pointer.lock().unwrap() = [ui.get_mouse_x(), ui.get_mouse_y()];
        }
        if self.save_scene.is_some_and(|t| Instant::now() >= t)
            && let Err(e) = self.autosave(ui)
        {
            self.save_scene = Some(Instant::now() + Duration::from_secs(5));
            self.notice(ui, &e.to_string());
        }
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
        if let Some(result) = self.shop.tick(ui) {
            let result = result.and_then(|scene| {
                if ui.get_page() == 4 && self.visible {
                    self.add(ui, vec![scene], 0, false)?;
                    self.pending_install = Some(self.revision);
                } else if !self.lib.scenes.contains(&scene) {
                    self.posters.request(&scene);
                    self.lib.scenes.push(scene);
                    self.thumbs.push(Image::default());
                    self.tiles(ui);
                    self.persist()?;
                    self.notice(ui, "Скачанные обои добавлены в библиотеку");
                }
                Ok(())
            });
            if let Err(e) = result {
                self.notice(ui, &e.to_string());
            }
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
                Report::Thumb(i, p) if !self.lib.originals.contains_key(&i) => {
                    self.thumbs[i] = image(&p, 288, 162);
                    self.tiles(ui);
                }
                _ => {}
            }
        }
        while let Ok(report) = self.desktop.events.try_recv() {
            match report {
                Report::Audio(s) if self.lib.active.is_some() => ui.set_audio_status(s.into()),
                Report::Error(e) => {
                    ui.set_audio_status("Не удалось воспроизвести обои".into());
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
            if self.pending_install.take() == Some(f.revision)
                && ui.get_page() == 0
                && let Err(e) = self.cmd(ui, "apply", 0)
            {
                self.notice(ui, &e.to_string());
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
