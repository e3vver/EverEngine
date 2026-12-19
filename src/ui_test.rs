use crate::{Engine, app::App};
use slint::{
    ComponentHandle, Model, PhysicalSize,
    platform::{
        self, WindowAdapter,
        software_renderer::{MinimalSoftwareWindow, RepaintBufferType},
    },
};
use std::{
    rc::Rc,
    thread,
    time::{Duration, Instant},
};

struct Offscreen(Rc<MinimalSoftwareWindow>);
impl platform::Platform for Offscreen {
    fn create_window_adapter(&self) -> Result<Rc<dyn WindowAdapter>, slint::PlatformError> {
        Ok(self.0.clone())
    }
}

#[test]
#[ignore = "offscreen Slint and D3D11 test"]
fn ui_snapshots() -> anyhow::Result<()> {
    let win = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
    platform::set_platform(Box::new(Offscreen(win.clone()))).unwrap();
    let ui = Engine::new()?;
    win.set_size(PhysicalSize::new(1050, 680));
    ui.show()?;
    let mut app = App::new(&ui, false)?;
    app.visibility(&ui, true);
    let snap = |name: &str, a: &mut App| -> anyhow::Result<()> {
        let now = Instant::now();
        loop {
            platform::update_timers_and_animations();
            a.tick(&ui);
            if now.elapsed().as_millis() > 350 && !ui.get_busy() {
                break;
            }
            anyhow::ensure!(now.elapsed().as_secs() < 8, "{}", ui.get_message());
            thread::sleep(Duration::from_millis(12));
        }
        let size = win.size();
        let mut px = vec![slint::Rgb8Pixel::default(); (size.width * size.height) as usize];
        ui.window().request_redraw();
        assert!(win.draw_if_needed(|r| {
            r.render(&mut px, size.width as usize);
        }));
        let buf: Vec<_> = px.iter().flat_map(|p| [p.r, p.g, p.b]).collect();
        image::save_buffer(
            format!("target/{name}.png"),
            &buf,
            size.width,
            size.height,
            image::ColorType::Rgb8,
        )?;
        Ok(())
    };
    snap("library", &mut app)?;
    ui.set_page(4);
    ui.set_shop_info("MotionBGs  ·  Видео MP4".into());

    ui.set_shop_more(true);
    ui.set_goods(slint::ModelRc::new(slint::VecModel::from(
        (0..5)
            .map(|i| ui.get_tiles().row_data(i).unwrap())
            .collect::<Vec<_>>(),
    )));
    snap("store-layout", &mut app)?;
    ui.set_shop_source(3);
    ui.set_shop_query("Космос".into());
    ui.set_shop_info("VSTHEMES  ·  Оригинал  ·  ZIP распакуется автоматически".into());
    snap("store-search", &mut app)?;
    ui.set_shop_query("".into());
    ui.set_page(0);
    assert_eq!(ui.get_frame().size().width, crate::runtime::PREVIEW_W);
    let wheel = |dx, dy| {
        ui.window()
            .dispatch_event(platform::WindowEvent::PointerScrolled {
                position: slint::LogicalPosition::new(340., 320.),
                delta_x: dx,
                delta_y: dy,
            })
    };
    wheel(100., 0.);
    assert_eq!(ui.get_scroll_goal(), 0.);
    wheel(0., -140.);
    snap("scroll-mid", &mut app)?;
    assert!(ui.get_scroll_pos() > 100. && !ui.get_covered());
    wheel(0., -350.);
    snap("grid", &mut app)?;
    assert!(ui.get_covered());
    wheel(0., 550.);
    snap("scroll-restored", &mut app)?;
    assert_eq!(ui.get_scroll_pos(), 0.);
    app.visibility(&ui, false);
    assert_eq!(ui.get_frame().size().width, 0);
    app.visibility(&ui, true);
    snap("restored", &mut app)?;
    assert_eq!(ui.get_frame().size().width, crate::runtime::PREVIEW_W);
    app.cmd(&ui, "pick", 1)?;
    app.cmd(&ui, "page", 1)?;
    app.cmd(&ui, "particles", 0)?;
    app.change(&ui, "size", 6.);
    app.change(&ui, "amount", 325.);
    app.change(&ui, "speed", 0.55);
    snap("editor", &mut app)?;
    snap("autosaved", &mut app)?;
    let saved: crate::model::Library =
        serde_json::from_slice(&std::fs::read(crate::model::data().join("library.json"))?)?;
    assert_eq!(saved.scenes[1].layers.len(), 3);
    assert_eq!(saved.scenes[1].layers[2].amount, 325.);
    assert_eq!(saved.originals[&1], crate::model::Scene::preset(1));
    ui.set_menu_kind(-2);
    ui.set_popup(-2);
    ui.set_pop_x(440.);
    ui.set_pop_y(350.);
    snap("add-layer", &mut app)?;
    ui.set_popup(-1);
    app.cmd(&ui, "layer", 2)?;
    snap("highlight", &mut app)?;
    assert!(ui.get_flash() > 0.);
    app.cmd(&ui, "begin-drag", 0)?;
    for i in 0..500 {
        app.drag(&ui, i as f32 / 50., 4.);
    }
    app.tick(&ui);
    app.cmd(&ui, "undo", 0)?;
    app.cmd(&ui, "shader", 0)?;
    app.cmd(&ui, "example", 0)?;
    snap("webgl", &mut app)?;
    app.cmd(&ui, "compile", 0)?;
    assert!(!ui.get_shader_open(), "{}", ui.get_shader_error());
    snap("compiled", &mut app)?;
    app.cmd(&ui, "undo", 0)?;
    app.cmd(&ui, "page", 2)?;
    snap("settings", &mut app)?;
    app.cmd(&ui, "fps", 6)?;
    app.cmd(&ui, "settings-tab", 2)?;
    app.cmd(&ui, "reset", 0)?;
    assert_eq!(app.lib.prefs.fps, 6);
    snap("power", &mut app)?;
    app.cmd(&ui, "settings-tab", 1)?;
    assert!(!ui.get_sound_on());
    app.cmd(&ui, "sound", 1)?;
    app.change(&ui, "volume", 42.);
    app.cmd(&ui, "sound-window", 1)?;
    assert_eq!(app.lib.prefs.sound.level(true, false, false, false), 0.105);
    ui.set_advanced_sound(true);
    snap("sound-rules", &mut app)?;
    ui.set_advanced_sound(false);
    app.cmd(&ui, "sound-preset", 1)?;
    snap("sound", &mut app)?;
    assert_eq!(app.lib.prefs.sound.level(true, true, false, false), 0.42);
    assert_eq!(app.lib.prefs.sound.level(true, true, true, false), 0.);
    let saved: crate::model::Library =
        serde_json::from_slice(&std::fs::read(crate::model::data().join("library.json"))?)?;
    assert_eq!(saved.prefs.sound, app.lib.prefs.sound);
    app.cmd(&ui, "mute", 0)?;
    assert!(!ui.get_sound_on());
    app.cmd(&ui, "settings-tab", 0)?;
    win.set_size(PhysicalSize::new(910, 618));
    app.cmd(&ui, "page", 1)?;
    snap("small", &mut app)?;
    app.cmd(&ui, "tab", 1)?;
    snap("animate", &mut app)?;
    ui.set_wide(true);
    snap("expanded", &mut app)?;
    ui.set_wide(false);
    app.cmd(&ui, "restore", 1)?;
    assert_eq!(app.lib.scenes[1], crate::model::Scene::preset(1));
    assert!(!app.lib.originals.contains_key(&1));
    app.cmd(&ui, "dismiss", 0)?;
    use slint::winit_030::winit::event::WindowEvent::*;
    app.cmd(&ui, "page", 0)?;
    let dir = tempfile::tempdir()?;
    for name in ["a.png", "b.png"] {
        let p = dir.path().join(name);
        image::save_buffer(&p, &[24, 54, 93, 255], 1, 1, image::ColorType::Rgba8)?;
        app.files(&ui, &HoveredFile(p.clone()));
        assert!(ui.get_dragging());
        app.files(&ui, &DroppedFile(p));
        assert!(!ui.get_dragging());
    }
    snap("batch", &mut app)?;
    assert_eq!(app.lib.scenes.len(), 7);
    app.cmd(&ui, "page", 1)?;
    app.files(&ui, &DroppedFile(dir.path().join("b.png")));
    snap("overlay", &mut app)?;
    assert_eq!(ui.get_layers().row_count(), 2);
    if let Some(root) = std::env::var_os("EVERENGINE_TEST_MEDIA") {
        let mut files = Vec::new();
        crate::package::gather(&std::path::PathBuf::from(root), &mut files, 0);
        let mp4 = files
            .iter()
            .filter_map(|path| crate::package::import(path).ok())
            .find_map(|s| match &s.layers.first()?.source {
                crate::model::Source::File(path) if crate::package::ext(path) == "mp4" => {
                    Some(path.clone())
                }
                _ => None,
            });
        if let Some(path) = mp4 {
            app.cmd(&ui, "page", 0)?;
            app.files(&ui, &DroppedFile(path));
            let started = Instant::now();
            loop {
                platform::update_timers_and_animations();
                app.tick(&ui);
                if ui.get_index() == 7 {
                    app.cmd(&ui, "pick", 6)?;
                }
                if ui
                    .get_tiles()
                    .iter()
                    .any(|t| t.index == 7 && t.image.size().width == 288)
                {
                    println!(
                        "MP4 thumbnail visible after switching selection ({:?})",
                        started.elapsed()
                    );
                    break;
                }
                anyhow::ensure!(started.elapsed().as_secs() < 16, "No MP4 tile");
                thread::sleep(Duration::from_millis(12));
            }
        }
    }
    app.cmd(&ui, "pick", 6)?;
    app.cmd(&ui, "page", 1)?;
    app.change(&ui, "zoom", 125.);
    app.rename(&ui, "Автосохранение");
    app.cmd(&ui, "page", 0)?;
    wheel(0., -525.);
    snap("menu-base", &mut app)?;
    let point = slint::LogicalPosition::new(380., 315.);
    let button = slint::platform::PointerEventButton::Right;
    ui.window()
        .dispatch_event(platform::WindowEvent::PointerPressed {
            position: point,
            button,
        });
    ui.window()
        .dispatch_event(platform::WindowEvent::PointerReleased {
            position: point,
            button,
        });
    snap("menu", &mut app)?;
    assert_eq!(ui.get_popup(), 5);
    ui.set_popup(-1);
    app.cmd(&ui, "remove", 5)?;
    assert_eq!(app.lib.selected, 5);
    assert!(dir.path().join("a.png").exists());
    app.cmd(&ui, "dismiss", 0)?;
    snap("after-menu", &mut app)?;
    let tiles = ui.get_tiles();
    let many: Vec<_> = (0..101)
        .map(|i| {
            let mut t = tiles.row_data(i % 5).unwrap();
            t.index = i as i32;
            t.title = format!("Обои {}", i + 1).into();
            t
        })
        .collect();
    ui.set_tiles(slint::ModelRc::new(slint::VecModel::from(many)));
    ui.set_total(101);
    wheel(0., -10000.);
    snap("grid-end", &mut app)?;
    assert!(ui.get_covered() && ui.get_scroll_pos() > 2500.);
    wheel(0., 10000.);
    snap("grid-start", &mut app)?;
    assert_eq!(ui.get_scroll_pos(), 0.);
    app.visibility(&ui, false);
    ui.hide()?;
    let other = Engine::new()?;
    let mut again = App::new(&other, false)?;
    assert_eq!(again.lib.scenes[5].name, "Автосохранение");
    assert_eq!(again.lib.scenes[5].layers[0].zoom, 125.);
    again.cmd(&other, "restore", 5)?;
    assert_eq!(again.lib.scenes[5].layers[0].zoom, 100.);
    assert_eq!(again.lib.scenes[5].name, "b");
    again.visibility(&other, true);
    if let Some(path) = std::env::var_os("EVERENGINE_TEST_AAC") {
        again.cmd(&other, "page", 0)?;
        again.files(&other, &DroppedFile(path.into()));
        let start = Instant::now();
        while !other.get_can_listen() || other.get_busy() {
            platform::update_timers_and_animations();
            again.tick(&other);
            anyhow::ensure!(start.elapsed().as_secs() < 10, "MP4 not ready");
            thread::sleep(Duration::from_millis(15));
        }
        again.change(&other, "volume", 30.);
        again.cmd(&other, "listen", 0)?;
        while other.get_preview_audio() != "Аудиодорожка воспроизводится"
            || start.elapsed().as_secs_f32() < 2.5
        {
            platform::update_timers_and_animations();
            again.tick(&other);
            anyhow::ensure!(
                start.elapsed().as_secs() < 10,
                "{}",
                other.get_preview_audio()
            );
            thread::sleep(Duration::from_millis(15));
        }
        println!("Preview AAC: {}", other.get_preview_audio());
        again.cmd(&other, "page", 2)?;
        assert!(!other.get_listen());
    }
    if std::env::var_os("EVERENGINE_STORE_TEST").is_some() {
        other.set_page(4);
        let live = std::env::var_os("EVERENGINE_VS_TEST").is_some();
        if live {
            other.show()?;
            win.set_size(PhysicalSize::new(1050, 680));
            again.cmd(&other, "shop-source", 3)?;
        } else {
            again.cmd(&other, "shop-source", 2)?;
        }
        let start = Instant::now();
        loop {
            platform::update_timers_and_animations();
            again.tick(&other);
            if other
                .get_goods()
                .iter()
                .filter(|t| t.image.size().width > 0)
                .count()
                >= 6
            {
                break;
            }
            anyhow::ensure!(start.elapsed().as_secs() < 55, "{}", other.get_shop_info());
            thread::sleep(Duration::from_millis(32));
        }
        println!("Live catalog: {} cards", other.get_goods().row_count());
        if live {
            assert!(other.get_shop_more());
            assert_eq!(other.get_shop_source(), 3);
            let first = other.get_goods().row_data(0).unwrap().title;
            println!("First six covers {:?}", start.elapsed());
            other
                .window()
                .dispatch_event(platform::WindowEvent::PointerScrolled {
                    position: slint::LogicalPosition::new(345., 302.),
                    delta_x: 0.,
                    delta_y: -690.,
                });
            assert!(other.get_shop_goal() > 0.);
            while other.get_goods().row_count() <= 24 {
                platform::update_timers_and_animations();
                again.tick(&other);
                anyhow::ensure!(start.elapsed().as_secs() < 65, "{}", other.get_shop_info());
                thread::sleep(Duration::from_millis(32));
            }
            assert_eq!(other.get_goods().row_data(0).unwrap().title, first);
            assert!(other.get_shop_goal() > 0.);
            println!(
                "Continuous feed {} cards {:?}",
                other.get_goods().row_count(),
                start.elapsed()
            );
        }
        again.cmd(&other, "page", 0)?;
    }

    Ok(())
}
