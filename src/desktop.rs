use crate::model::{Behavior, Prefs};
use anyhow::{Context, Result, ensure};
use windows::{
    Win32::{
        Foundation::*,
        Graphics::{
            Dwm::{DWMWA_CLOAKED, DWMWA_EXTENDED_FRAME_BOUNDS, DwmGetWindowAttribute},
            Gdi::*,
        },
        System::{LibraryLoader::GetModuleHandleW, Power::*},
        UI::WindowsAndMessaging::*,
    },
    core::{BOOL, w},
};

unsafe extern "system" fn find_host(hwnd: HWND, param: LPARAM) -> BOOL {
    unsafe {
        if FindWindowExW(Some(hwnd), None, w!("SHELLDLL_DefView"), None).is_ok()
            && let Ok(next) = FindWindowExW(None, Some(hwnd), w!("WorkerW"), None)
        {
            *(param.0 as *mut HWND) = next;
            return false.into();
        }
        true.into()
    }
}
unsafe extern "system" fn proc_canvas(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    unsafe { DefWindowProcW(hwnd, msg, wp, lp) }
}
pub struct Desktop {
    pub window: HWND,
    host: HWND,
    icons: Option<HWND>,
    pub width: u32,
    pub height: u32,
}
impl Desktop {
    pub fn create() -> Result<Self> {
        unsafe {
            let prog = FindWindowW(w!("Progman"), None).context("Нет рабочего стола Explorer")?;
            let raised =
                GetWindowLongW(prog, GWL_EXSTYLE) as u32 & WS_EX_NOREDIRECTIONBITMAP.0 != 0;
            let _ = SendMessageTimeoutW(
                prog,
                0x052c,
                WPARAM(0xD),
                LPARAM(0),
                SMTO_ABORTIFHUNG,
                500,
                None,
            );
            let _ = SendMessageTimeoutW(
                prog,
                0x052c,
                WPARAM(0xD),
                LPARAM(1),
                SMTO_ABORTIFHUNG,
                500,
                None,
            );
            let icons = FindWindowExW(Some(prog), None, w!("SHELLDLL_DefView"), None)
                .ok()
                .filter(|_| raised);
            let mut host = HWND::default();
            if icons.is_some() {
                host = prog;
            } else {
                let _ = EnumWindows(
                    Some(find_host),
                    LPARAM(std::ptr::addr_of_mut!(host) as isize),
                );
            }
            ensure!(!host.is_invalid(), "Нет слоя под значками рабочего стола");
            let mut rect = RECT::default();
            GetClientRect(host, &mut rect)?;
            ensure!(
                rect.right > 0 && rect.bottom > 0,
                "Неверный размер рабочего стола"
            );
            let class = w!("EverEngineCanvas");
            let instance = HINSTANCE(GetModuleHandleW(None)?.0);
            let wc = WNDCLASSW {
                lpfnWndProc: Some(proc_canvas),
                hInstance: instance,
                lpszClassName: class,
                ..Default::default()
            };
            RegisterClassW(&wc);
            let mut ex = WS_EX_NOACTIVATE | WS_EX_TRANSPARENT | WS_EX_TOOLWINDOW;
            if raised {
                ex |= WS_EX_LAYERED;
            }
            let window = CreateWindowExW(
                ex,
                class,
                w!("EverEngine Wallpaper"),
                WS_CHILD | WS_CLIPSIBLINGS,
                0,
                0,
                rect.right,
                rect.bottom,
                Some(host),
                None,
                Some(instance),
                None,
            )
            .context("CreateWindowEx")?;
            let desk = Self {
                window,
                host,
                icons,
                width: rect.right as u32,
                height: rect.bottom as u32,
            };
            if raised {
                SetLayeredWindowAttributes(window, COLORREF(0), 255, LWA_ALPHA)
                    .context("SetLayeredWindowAttributes")?;
            }
            Ok(desk)
        }
    }
    pub fn reveal(&self) -> Result<()> {
        unsafe {
            SetWindowPos(
                self.window,
                self.icons.or(Some(HWND_BOTTOM)),
                0,
                0,
                self.width as _,
                self.height as _,
                SWP_NOACTIVATE | SWP_SHOWWINDOW,
            )?;
        }
        Ok(())
    }
    pub fn valid(&self) -> bool {
        unsafe {
            let mut rect = RECT::default();
            let alive = IsWindow(Some(self.window)).as_bool()
                && GetParent(self.window).ok() == Some(self.host)
                && GetClientRect(self.host, &mut rect).is_ok()
                && rect.right == self.width as i32
                && rect.bottom == self.height as i32;
            if alive && let Some(view) = self.icons {
                if !IsWindow(Some(view)).as_bool() {
                    return false;
                }
                if GetWindow(self.window, GW_HWNDPREV).ok() != Some(view) {
                    let _ = self.reveal();
                }
            }
            alive
        }
    }
}
impl Drop for Desktop {
    fn drop(&mut self) {
        unsafe {
            let _ = DestroyWindow(self.window);
        }
    }
}
pub fn pump() {
    unsafe {
        let mut msg = MSG::default();
        while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
}
unsafe extern "system" fn visible_app(hwnd: HWND, param: LPARAM) -> BOOL {
    unsafe {
        if !IsWindowVisible(hwnd).as_bool() || IsIconic(hwnd).as_bool() {
            return true.into();
        }
        let mut pid = 0;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        if pid == std::process::id() {
            return true.into();
        }
        let ex = GetWindowLongW(hwnd, GWL_EXSTYLE) as u32;
        if ex & (WS_EX_TOOLWINDOW.0 | WS_EX_NOACTIVATE.0) != 0 && ex & WS_EX_APPWINDOW.0 == 0 {
            return true.into();
        }
        if GetWindow(hwnd, GW_OWNER).is_ok() && ex & WS_EX_APPWINDOW.0 == 0 {
            return true.into();
        }
        let mut class = [0u16; 80];
        let n = GetClassNameW(hwnd, &mut class);
        if matches!(
            String::from_utf16_lossy(&class[..n as usize]).as_str(),
            "Progman"
                | "WorkerW"
                | "Shell_TrayWnd"
                | "Shell_SecondaryTrayWnd"
                | "MultitaskingViewFrame"
                | "Windows.UI.Core.CoreWindow"
                | "#32768"
                | "EverEngineCanvas"
        ) {
            return true.into();
        }
        let mut rect = RECT::default();
        if GetWindowRect(hwnd, &mut rect).is_err()
            || rect.right <= rect.left
            || rect.bottom <= rect.top
            || MonitorFromWindow(hwnd, MONITOR_DEFAULTTONULL).is_invalid()
        {
            return true.into();
        }
        let mut cloaked = 0u32;
        let _ = DwmGetWindowAttribute(
            hwnd,
            DWMWA_CLOAKED,
            std::ptr::addr_of_mut!(cloaked).cast(),
            4,
        );
        if cloaked != 0 {
            return true.into();
        }
        *(param.0 as *mut bool) = true;
        false.into()
    }
}
pub fn behavior(prefs: &Prefs, manual: bool) -> (Behavior, f32) {
    unsafe {
        let mut power = SYSTEM_POWER_STATUS::default();
        let battery = GetSystemPowerStatus(&mut power).is_ok() && power.ACLineStatus == 0;
        let mut full = false;
        let mut maximized = false;
        let hwnd = GetForegroundWindow();
        let mut id = 0;
        GetWindowThreadProcessId(hwnd, Some(&mut id));
        let mut name = [0u16; 80];
        let count = GetClassNameW(hwnd, &mut name);
        let class = String::from_utf16_lossy(&name[..count as usize]);
        if id != 0
            && id != std::process::id()
            && IsWindowVisible(hwnd).as_bool()
            && !IsIconic(hwnd).as_bool()
            && !matches!(
                class.as_str(),
                "Progman"
                    | "WorkerW"
                    | "Shell_TrayWnd"
                    | "Shell_SecondaryTrayWnd"
                    | "Windows.UI.Core.CoreWindow"
                    | "MultitaskingViewFrame"
            )
        {
            let mut rect = RECT::default();
            let mut mon = MONITORINFO {
                cbSize: std::mem::size_of::<MONITORINFO>() as _,
                ..Default::default()
            };
            let ok = DwmGetWindowAttribute(
                hwnd,
                DWMWA_EXTENDED_FRAME_BOUNDS,
                std::ptr::addr_of_mut!(rect).cast(),
                std::mem::size_of::<RECT>() as _,
            )
            .is_ok()
                || GetWindowRect(hwnd, &mut rect).is_ok();
            if ok
                && GetMonitorInfoW(MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST), &mut mon)
                    .as_bool()
            {
                let covers = |r: RECT| {
                    rect.left <= r.left + 1
                        && rect.top <= r.top + 1
                        && rect.right >= r.right - 1
                        && rect.bottom >= r.bottom - 1
                };
                full = covers(mon.rcMonitor);
                maximized = IsZoomed(hwnd).as_bool() || covers(mon.rcWork);
            }
        }
        let mode = prefs.behavior(full, maximized, battery, manual);
        if mode != Behavior::Continue || !prefs.sound.enabled || prefs.sound.volume == 0 {
            return (mode, 0.);
        }
        let mut window = false;
        let desktop_focused = matches!(class.as_str(), "WorkerW" | "Progman" | "EverEngineCanvas");
        if !desktop_focused && !full && !maximized && prefs.sound.window != 2 {
            let _ = EnumWindows(
                Some(visible_app),
                LPARAM(std::ptr::addr_of_mut!(window) as isize),
            );
        }
        (mode, prefs.sound.level(window, maximized, full, battery))
    }
}
