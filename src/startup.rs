//! Explicit opt-in only. The browser selects a boolean, never a path, user or command.
use anyhow::{Result, ensure};
use serde::Serialize;
use std::path::Path;

#[derive(Serialize)]
pub struct State {
    pub enabled: Option<bool>,
    pub mode: &'static str,
    pub message: &'static str,
}

impl State {
    pub fn unavailable(message: &'static str) -> Self {
        Self {
            enabled: None,
            mode: "unavailable",
            message,
        }
    }
}

pub async fn status(standard: bool, change: Option<bool>) -> Result<State> {
    ensure!(standard, "只支持默认入口和配置目录");
    let exe = std::env::current_exe()?;
    let state = native::apply(&exe, change).await?;
    if let Some(enabled) = change {
        ensure!(state.enabled == Some(enabled), "系统未确认启动设置");
    }
    Ok(state)
}

#[cfg(target_os = "linux")]
mod native {
    use super::*;
    use std::{process::Stdio, time::Duration};
    use tokio::process::Command;
    const UNIT: &str = "/usr/lib/systemd/system/litelink@.service";
    const APP: &str = "/usr/bin/litelink";

    async fn systemctl(action: &str, unit: &str) -> Result<std::process::Output> {
        let mut cmd = Command::new("/usr/bin/systemctl");
        cmd.args(["--system", action, unit])
            .env("LC_ALL", "C")
            .stdin(Stdio::null())
            .kill_on_drop(true);
        Ok(tokio::time::timeout(Duration::from_secs(45), cmd.output()).await??)
    }

    async fn system_state(unit: &str) -> Result<bool> {
        let result = systemctl("is-enabled", unit).await?;
        match result.stdout.trim_ascii() {
            b"enabled" if result.status.success() => Ok(true),
            b"disabled" => Ok(false),
            _ => anyhow::bail!("无法确认 systemd 服务状态"),
        }
    }
    pub async fn apply(exe: &Path, change: Option<bool>) -> Result<State> {
        if exe == Path::new(APP) && Path::new(UNIT).is_file() {
            // SAFETY: geteuid has no arguments or failure mode.
            let uid = unsafe { libc::geteuid() };
            ensure!(
                uid != 0 && Path::new("/run/systemd/system").is_dir(),
                "需要普通账户和 systemd"
            );
            let dirs = directories::BaseDirs::new().ok_or_else(|| anyhow::anyhow!("无用户目录"))?;
            ensure!(
                dirs.config_dir() == dirs.home_dir().join(".config"),
                "系统服务需要默认用户配置目录"
            );
            let unit = format!("litelink@{uid}.service");
            let mut enabled = system_state(&unit).await?;
            if let Some(want) = change
                && enabled != want
            {
                let op = if want { "enable" } else { "disable" };
                ensure!(
                    systemctl(op, &unit).await?.status.success(),
                    "请在本机完成系统授权"
                );
                enabled = system_state(&unit).await?;
            }
            return Ok(State {
                enabled: Some(enabled),
                mode: "boot",
                message: "系统启动时以当前用户运行，无需登录。修改需系统授权。",
            });
        }
        ensure!(
            std::env::var_os("DISPLAY").is_some() || std::env::var_os("WAYLAND_DISPLAY").is_some(),
            "无桌面会话"
        );
        let base =
            directories::BaseDirs::new().ok_or_else(|| anyhow::anyhow!("无法读取配置目录"))?;
        let file = base.config_dir().join("autostart/litelink.desktop");
        let spec = desktop(exe)?;
        let enabled = super::file_entry(&file, spec.as_bytes(), change)?;
        Ok(State {
            enabled: Some(enabled),
            mode: "login",
            message: "便携版在当前用户登录桌面后启动。服务器开机启动请安装 DEB 包。",
        })
    }

    pub(super) fn desktop(exe: &Path) -> Result<String> {
        let path = super::path_text(exe)?;
        // Quoting follows the Desktop Entry spec. Exec is parsed twice.
        let escaped = path
            .replace('\\', "\\\\")
            .replace('"', "\\\"")
            .replace('$', "\\$")
            .replace('`', "\\`")
            .replace('%', "%%")
            .replace('\\', "\\\\");
        Ok(format!(
            r#"[Desktop Entry]
Type=Application
Name=LiteLink
Exec="{escaped}" background
Terminal=false
"#
        ))
    }
}

#[cfg(target_os = "macos")]
mod native {
    use super::*;
    pub async fn apply(exe: &Path, change: Option<bool>) -> Result<State> {
        let base =
            directories::BaseDirs::new().ok_or_else(|| anyhow::anyhow!("无法读取用户目录"))?;
        let file = base
            .home_dir()
            .join("Library/LaunchAgents/io.github.xiaoqiang-cheng.litelink.plist");
        let path = super::path_text(exe)?
            .replace('&', "&amp;")
            .replace('<', "&lt;")
            .replace('>', "&gt;");
        let xml = format!(
            r#"<?xml version="1.0" encoding="UTF-8"?>
<plist version="1.0"><dict>
<key>Label</key><string>io.github.xiaoqiang-cheng.litelink</string>
<key>ProgramArguments</key><array><string>{path}</string><string>background</string></array>
<key>RunAtLoad</key><true/>
</dict></plist>
"#
        );
        let enabled = super::file_entry(&file, xml.as_bytes(), change)?;
        Ok(State {
            enabled: Some(enabled),
            mode: "login",
            message: "当前用户登录 macOS 后启动。可在系统设置的登录项中查看。",
        })
    }
}

#[cfg(any(unix, test))]
fn file_entry(path: &Path, content: &[u8], change: Option<bool>) -> Result<bool> {
    use std::fs;
    fn read(path: &Path, content: &[u8]) -> Result<bool> {
        let meta = match fs::symlink_metadata(path) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(false),
            other => other?,
        };
        ensure!(
            meta.is_file() && meta.len() == content.len() as u64 && fs::read(path)? == content,
            "已有其他启动配置"
        );
        Ok(true)
    }
    let enabled = read(path, content)?;
    match change {
        Some(true) if !enabled => {
            fs::create_dir_all(path.parent().unwrap())?;
            crate::config::write(path, content, false)?;
        }
        Some(false) if enabled => fs::remove_file(path)?,
        _ => return Ok(enabled),
    }
    read(path, content)
}

fn path_text(path: &Path) -> Result<&str> {
    let s = path
        .to_str()
        .ok_or_else(|| anyhow::anyhow!("程序路径无效"))?;
    ensure!(
        path.is_absolute() && !s.chars().any(char::is_control),
        "程序路径无效"
    );
    Ok(s)
}

#[cfg(windows)]
mod native {
    use super::*;
    use std::io::ErrorKind;
    use winreg::{
        RegKey,
        enums::{HKEY_CURRENT_USER, KEY_READ, KEY_SET_VALUE},
    };
    const RUN: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
    const NAME: &str = "LiteLink";
    fn read(root: &RegKey, expected: &str) -> Result<bool> {
        let result = root
            .open_subkey(RUN)
            .and_then(|k| k.get_value::<String, _>(NAME));
        match result {
            Ok(value) => {
                ensure!(value == expected, "其他安装位置已有同名启动项");
                Ok(true)
            }
            Err(e) if e.kind() == ErrorKind::NotFound => Ok(false),
            Err(e) => Err(e.into()),
        }
    }
    fn update(root: &RegKey, expected: &str, change: Option<bool>) -> Result<bool> {
        let enabled = read(root, expected)?;
        match change {
            Some(true) if !enabled => {
                let (key, _) = root.create_subkey_with_flags(RUN, KEY_READ | KEY_SET_VALUE)?;
                key.set_value(NAME, &expected)?;
            }
            Some(false) if enabled => {
                root.open_subkey_with_flags(RUN, KEY_SET_VALUE)?
                    .delete_value(NAME)?;
            }
            _ => return Ok(enabled),
        }
        read(root, expected)
    }
    #[test]
    fn registry_opt_in_and_conflict() {
        let hkcu = RegKey::predef(HKEY_CURRENT_USER);
        let subkey = format!(
            r"Software\LiteLinkTest-{}",
            crate::config::random::<16>().unwrap()
        );
        let (root, _) = hkcu.create_subkey(&subkey).unwrap();
        let command = r#""C:\Test App\litelink.exe" background"#;
        assert!(!update(&root, command, None).unwrap());
        assert!(update(&root, command, Some(true)).unwrap());
        assert!(update(&root, "other", Some(false)).is_err());
        assert!(update(&root, command, None).unwrap());
        assert!(!update(&root, command, Some(false)).unwrap());
        drop(root);
        hkcu.delete_subkey_all(&subkey).unwrap();
    }
    pub async fn apply(exe: &Path, change: Option<bool>) -> Result<State> {
        let file = super::path_text(exe)?;
        let command = format!(r#""{file}" background"#);
        ensure!(
            command.encode_utf16().count() < 260 && !file.contains('"'),
            "程序路径无效或过长"
        );
        let root = RegKey::predef(HKEY_CURRENT_USER);
        let enabled = update(&root, &command, change)?;
        Ok(State {
            enabled: Some(enabled),
            mode: "login",
            message: "当前用户登录 Windows 后启动。若在任务管理器中禁用了启动项，还需在那里启用。",
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn manage_only_matching_startup_files() {
        let tmp = tempfile::tempdir().unwrap();
        let file = tmp.path().join("startup/entry");
        assert!(!file_entry(&file, b"one", None).unwrap());
        assert!(file_entry(&file, b"one", Some(true)).unwrap());
        assert!(file_entry(&file, b"one", Some(true)).unwrap());
        assert!(file_entry(&file, b"two", Some(false)).is_err());
        assert_eq!(std::fs::read(&file).unwrap(), b"one");
        assert!(!file_entry(&file, b"one", Some(false)).unwrap());
    }
    #[cfg(target_os = "linux")]
    #[test]
    fn desktop_quotes_paths_and_rejects_line_breaks() {
        let spec = native::desktop(Path::new("/opt/My App/100%/litelink")).unwrap();
        assert!(spec.contains("Exec=\"/opt/My App/100%%/litelink\" background\n"));
        assert!(native::desktop(Path::new("/x\nExec=something")).is_err());
    }
}
