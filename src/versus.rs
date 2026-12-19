use anyhow::{Context, Result, bail, ensure};
use std::{
    path::Path,
    sync::mpsc::{Receiver, channel},
    thread,
    time::{Duration, Instant},
};
use url::Url;
use webview2_com::{Microsoft::Web::WebView2::Win32::*, *};
use windows::{
    Win32::{Foundation::*, System::Com::*, UI::WindowsAndMessaging::*},
    core::{HSTRING, Interface, PCWSTR, PWSTR, w},
};

fn pump() {
    unsafe {
        let mut msg = MSG::default();
        while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
    thread::sleep(Duration::from_millis(12));
}
fn wait<T>(rx: Receiver<T>, seconds: u64) -> Result<T> {
    let deadline = Instant::now() + Duration::from_secs(seconds);
    while Instant::now() < deadline {
        if let Ok(value) = rx.try_recv() {
            return Ok(value);
        }
        pump();
    }
    bail!("VSTHEMES не ответил вовремя")
}
struct Host(HWND, Option<ICoreWebView2Controller>);
impl Drop for Host {
    fn drop(&mut self) {
        unsafe {
            if let Some(c) = self.1.take() {
                let _ = c.Close();
            }
            let _ = DestroyWindow(self.0);
        }
    }
}
struct Com;
impl Drop for Com {
    fn drop(&mut self) {
        unsafe {
            CoUninitialize();
        }
    }
}
fn eval(web: &ICoreWebView2, js: &str) -> Result<String> {
    let (tx, rx) = channel();
    unsafe {
        web.ExecuteScript(
            &HSTRING::from(js),
            &ExecuteScriptCompletedHandler::create(Box::new(move |result, value| {
                let _ = tx.send(result.map(|_| value));
                Ok(())
            })),
        )?;
    }
    Ok(wait(rx, 8)??)
}
fn site(raw: &str) -> bool {
    Url::parse(raw).is_ok_and(|u| {
        u.scheme() == "https"
            && u.port().is_none()
            && u.username().is_empty()
            && u.password().is_none()
            && u.host_str().is_some_and(|s| {
                s == "vsthemes.s3.regru.cloud"
                    || s == "vsthemes.storage.clo.ru"
                    || s == "vsthemes.org"
                    || s.ends_with(".vsthemes.org")
            })
    })
}
pub fn visit(url: &Url, file: Option<&Path>) -> Result<String> {
    ensure!(site(url.as_str()), "Адрес вне VSTHEMES");
    unsafe {
        CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()?;
        let _com = Com;
        let hwnd = CreateWindowExW(
            WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
            w!("STATIC"),
            w!(""),
            WS_POPUP,
            0,
            0,
            1280,
            900,
            None,
            None,
            None,
            None,
        )?;
        let mut host = Host(hwnd, None);
        let (tx, rx) = channel();
        let profile = crate::model::data().join("Store").join("WebView");
        std::fs::create_dir_all(&profile)?;
        CreateCoreWebView2EnvironmentWithOptions(
            PCWSTR::null(),
            &HSTRING::from(profile.as_os_str()),
            None,
            &CreateCoreWebView2EnvironmentCompletedHandler::create(Box::new(
                move |result, value| {
                    let _ = tx.send(result.map(|_| value));
                    Ok(())
                },
            )),
        )?;
        let env = wait(rx, 12)??.context("Установите Microsoft Edge WebView2 Runtime")?;
        let (tx, rx) = channel();
        env.CreateCoreWebView2Controller(
            hwnd,
            &CreateCoreWebView2ControllerCompletedHandler::create(Box::new(
                move |result, value| {
                    let _ = tx.send(result.map(|_| value));
                    Ok(())
                },
            )),
        )?;
        let controller = wait(rx, 12)??.context("WebView2 не запустился")?;
        host.1 = Some(controller.clone());
        controller.SetBounds(RECT {
            left: 0,
            top: 0,
            right: 1280,
            bottom: 900,
        })?;
        controller.SetIsVisible(true)?;
        let web = controller.CoreWebView2()?;
        web.cast::<ICoreWebView2_8>()?.SetIsMuted(true)?;
        web.Settings()?.SetAreDefaultScriptDialogsEnabled(false)?;
        let mut token = 0;
        let (popup, windows) = channel();
        web.add_NewWindowRequested(
            &NewWindowRequestedEventHandler::create(Box::new(move |_, args| {
                if let Some(a) = args {
                    a.SetHandled(true)?;
                    let mut raw = PWSTR::null();
                    a.Uri(&mut raw)?;
                    let uri = take_pwstr(raw);
                    if site(&uri) {
                        let _ = popup.send(uri);
                    }
                }
                Ok(())
            })),
            &mut token,
        )?;
        web.add_PermissionRequested(
            &PermissionRequestedEventHandler::create(Box::new(|_, args| {
                if let Some(a) = args {
                    a.SetState(COREWEBVIEW2_PERMISSION_STATE_DENY)?
                }
                Ok(())
            })),
            &mut token,
        )?;
        web.add_NavigationStarting(
            &NavigationStartingEventHandler::create(Box::new(|_, args| {
                if let Some(a) = args {
                    let mut raw = PWSTR::null();
                    a.Uri(&mut raw)?;
                    if !site(&take_pwstr(raw)) {
                        a.SetCancel(true)?;
                    }
                }
                Ok(())
            })),
            &mut token,
        )?;
        let (tx, rx) = channel();
        if file.is_none() {
            let dom = tx.clone();
            web.cast::<ICoreWebView2_2>()?.add_DOMContentLoaded(
                &DOMContentLoadedEventHandler::create(Box::new(move |_, _| {
                    let _ = dom.send(true);
                    Ok(())
                })),
                &mut token,
            )?;
        }
        web.add_NavigationCompleted(
            &NavigationCompletedEventHandler::create(Box::new(move |_, args| {
                if let Some(a) = args {
                    let mut ok = windows::core::BOOL::default();
                    a.IsSuccess(&mut ok)?;
                    let _ = tx.send(ok.as_bool());
                }
                Ok(())
            })),
            &mut token,
        )?;
        let (begin, operation) = channel();
        let dest = file.map(|p| HSTRING::from(p.as_os_str()));
        let mut armed = false;
        let ready = std::rc::Rc::new(std::cell::Cell::new(false));
        let click = ready.clone();
        web.cast::<ICoreWebView2_4>()?.add_DownloadStarting(
            &DownloadStartingEventHandler::create(Box::new(move |_, args| {
                if let Some(a) = args {
                    a.SetHandled(true)?;
                    a.SetCancel(true)?;
                    if let Some(path) = &dest
                        && click.get()
                        && !armed
                    {
                        let op = a.DownloadOperation()?;
                        let mut raw = PWSTR::null();
                        op.Uri(&mut raw)?;
                        let uri = take_pwstr(raw);
                        let mut size = 0;
                        op.TotalBytesToReceive(&mut size)?;
                        if site(&uri) && size <= 1 << 30 {
                            a.SetResultFilePath(path)?;
                            a.SetCancel(false)?;
                            armed = true;
                            let _ = begin.send(op);
                        }
                    }
                }
                Ok(())
            })),
            &mut token,
        )?;
        web.Navigate(&HSTRING::from(url.as_str()))?;
        ensure!(wait(rx, 30)?, "Не удалось открыть VSTHEMES");
        let loaded = Instant::now();
        loop {
            let state=eval(&web,if file.is_none(){r#"document.readyState!=='loading' && !document.title.includes('Загрузка') && !!document.body && (document.readyState==='complete'||!!document.querySelector('a[href*="/wallpapers/"][href*=".html"] img'))"#}else{r#"document.readyState==='complete' && !document.title.includes('Загрузка') && !!document.body"#}).unwrap_or_default();
            if state == "true" {
                break;
            }
            ensure!(loaded.elapsed().as_secs() < 22, "Сайт задерживает загрузку");
            for _ in 0..15 {
                pump()
            }
        }
        if file.is_none() {
            return eval(
                &web,
                r#"(()=>{
              const a=[...document.links];
              const items=a.filter(e=>/\/wallpapers\/(?:[\w-]+\/)*\d+-/.test(e.pathname)&&e.querySelector('img')).slice(0,80).map(e=>{
                const img=e.querySelector('img');
                return [e.href,e.title||img.alt||e.innerText,img.dataset.src||img.currentSrc||img.src]
              });
              return {items,next:a.find(e=>e.innerText.trim()==='Дальше'||e.rel==='next')?.href||'',title:document.title};
            })()"#,
            );
        }
        for _ in 0..28 {
            pump()
        }
        while windows.try_recv().is_ok() {}
        ready.set(true);
        let state = eval(
            &web,
            r#"(()=>{
            const a=document.querySelector('.downloadMultinode .perfectButton');
            if(!a)return document.title;
            a.click(); return true;
        })()"#,
        )?;
        ensure!(state == "true", "Не найдена кнопка скачивания · {state}");
        let start = Instant::now();
        let mut redirected = false;
        let op = loop {
            if let Ok(op) = operation.try_recv() {
                break op;
            }
            if let Ok(uri) = windows.try_recv()
                && !redirected
            {
                redirected = true;
                let target = serde_json::to_string(&uri)?;
                let _ = eval(&web, &format!("location.assign({target})"));
            }
            ensure!(
                start.elapsed().as_secs() < 20,
                "Сайт не начал загрузку архива"
            );
            pump();
        };
        let start = Instant::now();
        loop {
            let mut state = COREWEBVIEW2_DOWNLOAD_STATE_IN_PROGRESS;
            op.State(&mut state)?;
            let mut size = 0;
            op.BytesReceived(&mut size)?;
            if size > 1 << 30 || start.elapsed().as_secs() > 240 {
                op.Cancel()?;
                bail!("Превышен лимит загрузки")
            }
            if state == COREWEBVIEW2_DOWNLOAD_STATE_COMPLETED {
                return Ok(size.to_string());
            }
            ensure!(
                state != COREWEBVIEW2_DOWNLOAD_STATE_INTERRUPTED,
                "Скачивание прервано"
            );
            pump();
        }
    }
}
