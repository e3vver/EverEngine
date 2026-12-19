#![windows_subsystem = "windows"]
mod app;
mod cleanup;
mod desktop;
mod editor;
mod model;
mod motion;
mod package;
mod posters;
mod pressure;
mod render;
mod runtime;
mod shop;
mod startup;
mod store;
mod stream;
#[cfg(test)]
mod tests;
mod text;
mod versus;
mod video;
use slint::{
    ComponentHandle,
    winit_030::{EventResult, WinitWindowAccessor},
};
use std::{cell::RefCell, path::PathBuf, rc::Rc, sync::atomic::Ordering, time::Duration};
use tray_icon::{
    TrayIconBuilder, TrayIconEvent,
    menu::{CheckMenuItem, Menu, MenuEvent, MenuItem},
};
use windows::{
    Win32::{Foundation::*, System::Threading::*},
    core::w,
};

slint::slint! {#[edition = "1.19"] export {Engine,Tile,Row,Param,Choice} from "src/ui.slint";}

fn run() -> Result<(), Box<dyn std::error::Error>> {
    let signal = unsafe {
        let signal = CreateEventW(None, false, false, w!("Local\\EverEngine.Main.1"))?;
        if GetLastError() == ERROR_ALREADY_EXISTS {
            if !std::env::args_os().any(|a| a == "--tray") {
                SetEvent(signal)?;
            }
            CloseHandle(signal)?;
            return Ok(());
        }
        signal
    };
    let ui = Engine::new()?;
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    let state = Rc::new(RefCell::new(app::App::new(
        &ui,
        args.iter().any(|a| a == "--stats"),
    )?));
    let s = state.clone();
    let weak = ui.as_weak();
    ui.on_cmd(move |key, i| {
        if let Some(u) = weak.upgrade()
            && let Ok(mut a) = s.try_borrow_mut()
            && let Err(e) = a.cmd(&u, &key, i)
        {
            a.notice(&u, &format!("{e:#}"));
        }
    });
    let s = state.clone();
    let weak = ui.as_weak();
    ui.on_change(move |key, v| {
        if let Some(u) = weak.upgrade() {
            s.borrow_mut().change(&u, &key, v);
        }
    });
    let s = state.clone();
    let weak = ui.as_weak();
    ui.on_drag(move |x, y| {
        if let Some(u) = weak.upgrade() {
            s.borrow_mut().drag(&u, x, y);
        }
    });
    let s = state.clone();
    let weak = ui.as_weak();
    ui.on_rename(move |v| {
        if let Some(u) = weak.upgrade() {
            s.borrow_mut().rename(&u, &v)
        }
    });
    let weak = ui.as_weak();
    let s = state.clone();
    ui.window().on_close_requested(move || {
        if let Some(u) = weak.upgrade()
            && let Ok(mut a) = s.try_borrow_mut()
        {
            a.visibility(&u, false);
        }
        slint::CloseRequestResponse::HideWindow
    });
    let s = state.clone();
    let weak = ui.as_weak();
    ui.window().on_winit_window_event(move |_, event| {
        if let Some(u) = weak.upgrade()
            && let Ok(mut a) = s.try_borrow_mut()
        {
            a.files(&u, event);
        }
        EventResult::Propagate
    });
    let menu = Menu::new();
    let open = MenuItem::new("Открыть EverEngine", true, None);
    let pause = MenuItem::new("Пауза / Продолжить", true, None);
    let sound = CheckMenuItem::new("Звук обоев", true, ui.get_sound_on(), None);
    let sound_id = sound.id().clone();
    let stop = MenuItem::new("Снять обои", true, None);
    let quit = MenuItem::new("Выход", true, None);
    menu.append_items(&[&open, &pause, &sound, &stop, &quit])?;
    let bytes = image::load_from_memory(include_bytes!(concat!(env!("OUT_DIR"), "/tray.png")))?
        .into_rgba8();
    let _tray = TrayIconBuilder::new()
        .with_tooltip("EverEngine")
        .with_menu(Box::new(menu))
        .with_menu_on_left_click(false)
        .with_icon(tray_icon::Icon::from_rgba(bytes.into_raw(), 32, 32)?)
        .build()?;
    let weak = ui.as_weak();
    let (pause, stop, quit) = (pause.id().clone(), stop.id().clone(), quit.id().clone());
    MenuEvent::set_event_handler(Some(move |e: MenuEvent| {
        let cmd = if e.id == quit {
            "quit"
        } else if e.id == pause {
            "pause"
        } else if e.id == sound_id {
            "mute"
        } else if e.id == stop {
            "stop"
        } else {
            "show"
        };
        let _ = weak.upgrade_in_event_loop(move |u| {
            if cmd == "quit" {
                let _ = slint::quit_event_loop();
            } else {
                u.invoke_cmd(cmd.into(), 0);
            }
        });
    }));
    let weak = ui.as_weak();
    TrayIconEvent::set_event_handler(Some(move |e| {
        if matches!(
            e,
            TrayIconEvent::Click {
                button: tray_icon::MouseButton::Left,
                button_state: tray_icon::MouseButtonState::Up,
                ..
            }
        ) {
            let _ = weak.upgrade_in_event_loop(|u| u.invoke_cmd("show".into(), 0));
        }
    }));
    if !args.iter().any(|a| a == "--tray") {
        state.borrow_mut().show(&ui)?;
    }
    let paths = args
        .iter()
        .map(PathBuf::from)
        .filter(|p| p.exists())
        .filter_map(|p| std::path::absolute(p).ok())
        .collect::<Vec<_>>();
    state.borrow_mut().import(&ui, paths, false);
    let timer = Rc::new(slint::Timer::default());
    let t = Rc::downgrade(&timer);
    let weak = ui.as_weak();
    let s = state.clone();
    timer.start(
        slint::TimerMode::Repeated,
        Duration::from_millis(16),
        move || {
            if let Some(u) = weak.upgrade()
                && let Ok(mut a) = s.try_borrow_mut()
            {
                if unsafe { WaitForSingleObject(signal, 0) } == WAIT_OBJECT_0 {
                    let _ = a.show(&u);
                }
                let visible = u.window().is_visible()
                    && u.window()
                        .with_winit_window(|w| !w.is_minimized().unwrap_or(false))
                        .unwrap_or(false);
                a.visibility(&u, visible);
                a.tick(&u);
                if sound.is_checked() != u.get_sound_on() {
                    sound.set_checked(u.get_sound_on());
                }
                let delay = Duration::from_millis(if !a.visible {
                    400
                } else if u.get_page() == 4 {
                    40
                } else if u.get_page() >= 2 {
                    150
                } else {
                    16
                });
                if let Some(t) = t.upgrade()
                    && t.interval() != delay
                {
                    t.set_interval(delay);
                }
            }
        },
    );
    slint::run_event_loop_until_quit()?;
    timer.stop();
    let _ = state.borrow_mut().flush_all(&ui);
    video::QUIT.store(true, Ordering::Relaxed);
    state.borrow_mut().desktop.stop();
    state.borrow_mut().preview.stop();
    unsafe {
        CloseHandle(signal)?;
    }
    Ok(())
}
fn main() {
    if std::env::args_os()
        .nth(1)
        .is_some_and(|s| s == "--benchmark")
    {
        if let Err(e) = runtime::benchmark() {
            eprintln!("{e:#}");
            std::process::exit(1);
        }
        return;
    }
    if let Err(e) = run() {
        rfd::MessageDialog::new()
            .set_title("EverEngine")
            .set_description(e.to_string())
            .show();
    }
}
#[cfg(test)]
mod ui_test;
mod webgl;
