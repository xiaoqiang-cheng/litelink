//! The browser selects a boolean, never a path, user or command.
use anyhow::Context;
use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    net::SocketAddr,
    path::{Path, PathBuf},
};

// The OS launches a fixed executable with a single literal argument. Only the
// local CLI can supply paths. No browser input ever becomes a command line.
#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Plan {
    pub dir: PathBuf,
    pub listen: SocketAddr,
    pub cert: Option<PathBuf>,
    pub key: Option<PathBuf>,
    pub mesh: crate::mesh::Listen,
    pub enabled: bool,
}

pub fn base() -> Result<PathBuf> {
    let dirs = directories::BaseDirs::new().context("没有用户配置目录")?;
    #[cfg(target_os = "linux")]
    if native::packaged(&std::env::current_exe()?) {
        // The system service has no desktop XDG environment.
        return Ok(dirs.home_dir().join(".config/LiteLink"));
    }
    Ok(dirs.config_dir().join("LiteLink"))
}

impl Plan {
    pub fn read() -> Result<Option<Self>> {
        let root = base()?;
        if !root.try_exists()? {
            return Ok(None);
        }
        crate::config::prepare_dir(&root, &root)?;
        let path = root.join("startup.json");
        if !path.try_exists()? {
            return Ok(None);
        }
        ensure!(path.metadata()?.len() <= 65536, "启动配置过大");
        let plan: Self = serde_json::from_slice(&fs::read(path)?)?;
        ensure!(
            plan.dir.is_absolute()
                && plan.cert.is_some() == plan.key.is_some()
                && plan
                    .cert
                    .iter()
                    .chain(plan.key.iter())
                    .all(|p| p.is_absolute())
                && plan.mesh.port >= 1024
                && plan.listen.port() != 0,
            "启动配置无效"
        );
        Ok(Some(plan))
    }

    pub fn save(&self) -> Result<()> {
        let root = base()?;
        crate::config::prepare_dir(&root, &root)?;
        let bytes = serde_json::to_vec_pretty(self)?;
        ensure!(
            bytes.len() <= 65536 && self.listen.port() != 0,
            "自启需固定端口和有效路径"
        );
        crate::config::write(&root.join("startup.json"), &bytes, true)
    }

    fn matches(&self, active: &Self) -> bool {
        self.dir == active.dir
            && self.listen == active.listen
            && self.cert == active.cert
            && self.key == active.key
            && self.mesh.port == active.mesh.port
            && self.mesh.transport == active.mesh.transport
    }
}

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

pub async fn status(active: &Plan, change: Option<bool>) -> Result<State> {
    if active.listen.port() == 0 {
        ensure!(change.is_none(), "自启需要固定端口");
        return Ok(State::unavailable(
            "本次使用随机端口，指定固定端口后即可自启。",
        ));
    }
    let exe = std::env::current_exe()?;
    let mut stored = Plan::read()?;
    let mut state = native::apply(&exe, None).await?;
    if let Some(enabled) = change {
        let mut next = active.clone();
        next.enabled = enabled;
        // A DEB unit is registered by the administrator once. Its unprivileged
        // process checks the user's preference before opening any listeners.
        if state.mode != "boot" || (enabled && state.enabled != Some(true)) {
            state = native::apply(&exe, Some(enabled)).await?;
            ensure!(state.enabled == Some(enabled), "系统未确认启动设置");
        }
        if let Err(err) = next.save() {
            if enabled && state.mode != "boot" && stored.as_ref().is_none_or(|s| !s.enabled) {
                let _ = native::apply(&exe, Some(false)).await;
            }
            return Err(err);
        }
        stored = Plan::read()?;
    }
    if state.enabled == Some(true) {
        if let Some(plan) = stored {
            state.enabled = Some(plan.enabled && plan.matches(active));
            if plan.enabled && !plan.matches(active) {
                state.message = "其他配置已开启自启。开启后将改用本次启动参数。";
            }
        } else if active.dir != base()?
            || active.listen != SocketAddr::from(([127, 0, 0, 1], 8443))
            || active.cert.is_some()
        {
            state.enabled = Some(false);
            state.message = "开启后将改用本次启动参数。";
        }
    }
    if let Some(enabled) = change {
        ensure!(state.enabled == Some(enabled), "未确认启动设置");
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
    pub(super) fn packaged(exe: &Path) -> bool {
        exe == Path::new(APP)
            && Path::new(UNIT).is_file()
            && Path::new("/run/systemd/system").is_dir()
    }
    pub async fn apply(exe: &Path, change: Option<bool>) -> Result<State> {
        if packaged(exe) {
            // SAFETY: geteuid has no arguments or failure mode.
            let uid = unsafe { libc::geteuid() };
            ensure!(
                uid != 0 && Path::new("/run/systemd/system").is_dir(),
                "需要普通账户和 systemd"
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
                message: "开机后自动运行，无需登录。",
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
            message: "登录 macOS 后自动运行。",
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
            message: "登录 Windows 后自动运行。",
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
