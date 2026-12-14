//! One network session per systemd activation. The socket lives in root-owned /run.
use anyhow::{Result, ensure};
use std::{
    env,
    os::unix::{
        fs::{FileTypeExt, MetadataExt},
        io::FromRawFd,
    },
    path::PathBuf,
    time::Duration,
};
use tokio::net::{UnixListener, UnixStream};

fn socket(uid: u32) -> PathBuf {
    PathBuf::from(format!("/run/litelink-mesh-{uid}.sock"))
}
pub fn available() -> Option<PathBuf> {
    // SAFETY: geteuid takes no arguments.
    let uid = unsafe { libc::geteuid() };
    let path = socket(uid);
    let meta = std::fs::symlink_metadata(&path).ok()?;
    (uid != 0 && meta.file_type().is_socket() && meta.uid() == uid && meta.mode() & 0o077 == 0)
        .then_some(path)
}

pub async fn connect(path: PathBuf) -> Result<UnixStream> {
    let stream = UnixStream::connect(path).await?;
    ensure!(stream.peer_cred()?.uid() == 0, "组网接口未由系统管理");
    Ok(stream)
}

pub async fn serve(uid: u32) -> Result<()> {
    ensure!(
        uid > 0
            && env::var("LISTEN_PID")? == std::process::id().to_string()
            && env::var("LISTEN_FDS")? == "1",
        "请通过 systemd 启动组网服务"
    );
    // SAFETY: duplicate the single activation descriptor and own only that duplicate.
    let fd = unsafe { libc::fcntl(3, libc::F_DUPFD_CLOEXEC, 4) };
    ensure!(fd >= 0, "无效的系统监听端口");
    // SAFETY: fcntl returned a fresh descriptor, closed by the listener.
    let listener = unsafe { std::os::unix::net::UnixListener::from_raw_fd(fd) };
    ensure!(
        listener.local_addr()?.as_pathname() == Some(socket(uid).as_path()),
        "系统监听路径不匹配"
    );
    listener.set_nonblocking(true)?;
    let listener = UnixListener::from_std(listener)?;
    let (channel, _) = tokio::time::timeout(Duration::from_secs(10), listener.accept()).await??;
    ensure!(channel.peer_cred()?.uid() == uid, "组网账户不匹配");
    crate::mesh::run_channel(channel).await
}
