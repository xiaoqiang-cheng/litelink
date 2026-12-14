//! The elevated copy only runs the mesh engine. Its single argument identifies
//! a private, one-shot local channel. No config, password or invite in argv.
use anyhow::{Result, ensure};
use std::process::Stdio;

#[cfg(windows)]
fn shell(verb: &str, file: &std::ffi::OsStr, args: &str, show: i32) -> Result<()> {
    use std::{os::windows::ffi::OsStrExt, ptr::null_mut};
    use windows_sys::Win32::UI::Shell::ShellExecuteW;
    let wide = |s: &std::ffi::OsStr| s.encode_wide().chain(Some(0)).collect::<Vec<u16>>();
    let (v, f, a) = (wide(verb.as_ref()), wide(file), wide(args.as_ref()));
    // SAFETY: all parameters are live NUL-terminated UTF-16 strings.
    let code = unsafe {
        ShellExecuteW(
            null_mut(),
            v.as_ptr(),
            f.as_ptr(),
            a.as_ptr(),
            std::ptr::null(),
            show,
        )
    };
    ensure!(code as isize > 32, "Windows 未批准启动");
    Ok(())
}

pub fn open_browser(url: &str) -> Result<()> {
    #[cfg(windows)]
    return shell("open", url.as_ref(), "", 1);
    #[cfg(unix)]
    {
        #[cfg(target_os = "linux")]
        ensure!(
            std::env::var_os("DISPLAY").is_some() || std::env::var_os("WAYLAND_DISPLAY").is_some(),
            "无桌面"
        );
        let program = if cfg!(target_os = "macos") {
            "/usr/bin/open"
        } else {
            "/usr/bin/xdg-open"
        };
        let mut child = std::process::Command::new(program)
            .arg(url)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()?;
        std::thread::spawn(move || {
            let _ = child.wait();
        });
        Ok(())
    }
}

#[cfg(windows)]
pub async fn launch() -> Result<tokio::net::windows::named_pipe::NamedPipeServer> {
    use tokio::net::windows::named_pipe::ServerOptions;
    let key = crate::config::random::<32>()?;
    let server = ServerOptions::new()
        .first_pipe_instance(true)
        .max_instances(1)
        .reject_remote_clients(true)
        .create(pipe(&key)?)?;
    let exe = std::env::current_exe()?;
    let id = key.clone();
    if tokio::task::spawn_blocking(move || crate::windows_service::start(&id)).await?? {
        tokio::time::timeout(std::time::Duration::from_secs(15), server.connect()).await??;
        return Ok(server);
    }
    if crate::config::elevated()? {
        let mut child = tokio::process::Command::new(exe)
            .args(["mesh-worker", &key])
            .creation_flags(0x08000000)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()?;
        tokio::spawn(async move {
            let _ = child.wait().await;
        });
    } else {
        tokio::task::spawn_blocking(move || {
            shell("runas", exe.as_os_str(), &format!("mesh-worker {key}"), 0)
        })
        .await??;
    }
    server.connect().await?;
    Ok(server)
}

#[cfg(windows)]
fn pipe(key: &str) -> Result<String> {
    ensure!(
        key.len() == 43
            && key
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-'),
        "无效的本地通道"
    );
    Ok(format!(r"\\.\pipe\LiteLink-{key}"))
}
#[cfg(windows)]
pub async fn connect(key: &str) -> Result<tokio::net::windows::named_pipe::NamedPipeClient> {
    Ok(tokio::net::windows::named_pipe::ClientOptions::new().open(pipe(key)?)?)
}

pub fn managed() -> bool {
    #[cfg(target_os = "linux")]
    return crate::linux_service::available().is_some();
    #[cfg(windows)]
    return crate::windows_service::available();
    #[cfg(target_os = "macos")]
    false
}

#[cfg(unix)]
pub async fn launch() -> Result<tokio::net::UnixStream> {
    use std::os::unix::fs::PermissionsExt;
    #[cfg(target_os = "linux")]
    if let Some(path) = crate::linux_service::available() {
        return crate::linux_service::connect(path).await;
    }
    let dir = tempfile::Builder::new()
        .prefix("litelink-")
        .tempdir_in("/tmp")?;
    std::fs::set_permissions(dir.path(), std::fs::Permissions::from_mode(0o700))?;
    let path = dir.path().join("control");
    let server = tokio::net::UnixListener::bind(&path)?;
    let exe = std::env::current_exe()?;
    let mut cmd = if crate::config::elevated()? {
        let mut cmd = tokio::process::Command::new(&exe);
        cmd.arg("mesh-worker").arg(&path);
        cmd
    } else {
        #[cfg(target_os = "macos")]
        {
            let mut cmd = tokio::process::Command::new("/usr/bin/osascript");
            // Only OS-generated paths, passed as positional arguments, never web input.
            cmd.arg("-e").arg(r#"on run argv
                do shell script (quoted form of item 1 of argv) & " mesh-worker " & (quoted form of item 2 of argv) with administrator privileges
            end run"#).arg(&exe).arg(&path);
            cmd
        }
        #[cfg(not(target_os = "macos"))]
        {
            let mut cmd = if std::path::Path::new("/usr/bin/pkexec").exists() {
                tokio::process::Command::new("/usr/bin/pkexec")
            } else {
                let mut c = tokio::process::Command::new("/usr/bin/sudo");
                c.arg("-n").arg("--");
                c
            };
            cmd.arg(&exe).arg("mesh-worker").arg(&path);
            cmd
        }
    };
    let mut child = cmd
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()?;
    let conn = tokio::select! {
        s=server.accept()=>s?.0,
        _=child.wait()=>anyhow::bail!("未取得系统授权"),
    };
    tokio::spawn(async move {
        let _ = child.wait().await;
    });
    ensure!(conn.peer_cred()?.uid() == 0, "组网进程权限异常");
    Ok(conn)
}
#[cfg(unix)]
pub async fn connect(path: &str) -> Result<tokio::net::UnixStream> {
    let id = path
        .strip_prefix("/tmp/litelink-")
        .and_then(|s| s.strip_suffix("/control"))
        .unwrap_or_default();
    ensure!(
        !id.is_empty() && id.bytes().all(|b| b.is_ascii_alphanumeric()),
        "无效的本地通道"
    );
    Ok(tokio::net::UnixStream::connect(path).await?)
}
