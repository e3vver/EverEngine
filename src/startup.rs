use anyhow::{Context, Result, ensure};
use std::{os::windows::process::CommandExt, path::PathBuf, process::Command};
const KEY: &str = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run";
fn entry(exe: &std::path::Path) -> String {
    format!("\"{}\" --tray", exe.display())
}
pub fn sync(enabled: bool) -> Result<()> {
    if cfg!(test) {
        return Ok(());
    }
    let path =
        PathBuf::from(std::env::var_os("SystemRoot").context("Windows")?).join("System32/reg.exe");
    let run = |verb: &str, args: &[&str]| {
        Command::new(&path)
            .creation_flags(0x08000000)
            .args([verb, KEY, "/v", "EverEngine"])
            .args(args)
            .output()
    };
    let value = entry(&std::env::current_exe()?);
    if enabled {
        ensure!(
            value.encode_utf16().count() <= 260,
            "Слишком длинный путь для автозапуска"
        );
        ensure!(
            run("add", &["/t", "REG_SZ", "/d", &value, "/f"])?
                .status
                .success(),
            "Не удалось включить автозапуск"
        );
    } else if run("query", &[])?.status.success() {
        ensure!(
            run("delete", &["/f"])?.status.success(),
            "Не удалось отключить автозапуск"
        );
    }
    Ok(())
}
#[test]
fn quoted_tray() {
    assert_eq!(
        entry(std::path::Path::new(r"D:\Мои программы\EverEngine.exe")),
        r#""D:\Мои программы\EverEngine.exe" --tray"#
    );
}
