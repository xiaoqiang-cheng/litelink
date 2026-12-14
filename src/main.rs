mod config;
#[cfg(target_os = "linux")]
mod linux_service;
mod mesh;
mod platform;
mod pty;
mod startup;
mod tls;
mod web;
#[cfg(windows)]
mod windows_service;

use anyhow::{Context, Result, ensure};
use clap::{Parser, Subcommand};
use config::{Peer, Profile};
use std::{
    fs,
    net::{Ipv4Addr, SocketAddr},
    path::PathBuf,
};

#[derive(Parser)]
#[command(name = "litelink", version, about = "LiteLink · 私人组网与浏览器终端")]
struct Options {
    #[arg(long)]
    dir: Option<PathBuf>,
    #[arg(long, default_value = "127.0.0.1:8443")]
    listen: SocketAddr,
    #[arg(long)]
    name: Option<String>,
    #[arg(long, requires = "key")]
    cert: Option<PathBuf>,
    #[arg(long, requires = "cert")]
    key: Option<PathBuf>,
    #[arg(long)]
    seed: Option<String>,
    /// 本机组网端口，与令牌中的公网地址独立
    #[arg(long, default_value_t=mesh::DEFAULT_PORT, value_parser=clap::value_parser!(u16).range(1024..))]
    mesh_port: u16,
    #[arg(long, value_enum, default_value = "both")]
    transport: mesh::Transport,
    #[arg(long)]
    ip: Option<Ipv4Addr>,
    #[command(subcommand)]
    action: Option<Action>,
}

#[derive(Subcommand)]
enum Action {
    #[command(hide = true)]
    MeshWorker {
        #[arg(allow_hyphen_values = true)]
        endpoint: String,
    },
    #[cfg(target_os = "linux")]
    #[command(hide = true)]
    MeshService { uid: u32 },
    #[cfg(windows)]
    #[command(hide = true)]
    MeshService,
    #[cfg(windows)]
    #[command(hide = true)]
    InstallAdapter,
    #[cfg(windows)]
    #[command(hide = true)]
    RemoveAdapter,
    /// 初始化本机密码和 HTTPS 证书
    Init,
    /// 启动 Web 服务，不自动打开浏览器
    Serve,
    /// 修改密码，重启 Web 服务后生效
    Passwd,
    /// 登记目标设备的私网地址和 SHA-256 证书指纹
    Trust {
        name: String,
        address: SocketAddr,
        pin: String,
    },
    /// 移除已登记设备
    Forget { name: String },
    /// 生成私人网络和成员令牌
    Create,
    /// 凭令牌加入网络
    Join,
    /// 从系统启动项运行已初始化的入口，不打开浏览器
    Background,
    /// 仅启动内嵌 EasyTier 网络
    Mesh,
    /// 在空目录生成新的 HTTPS 证书和私钥，不覆盖已有文件
    NewCert,
    /// 查看依赖许可说明
    Licenses,
}

async fn shutdown() {
    #[cfg(unix)]
    if let Ok(mut term) = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
    {
        tokio::select! {_ = term.recv()=>{},_ = tokio::signal::ctrl_c()=>{}}
        return;
    }
    let _ = tokio::signal::ctrl_c().await;
}

#[tokio::main(worker_threads = 2)]
async fn main() -> Result<()> {
    let _ = rustls::crypto::ring::default_provider().install_default();
    let args = Options::parse();
    if let Some(Action::MeshWorker { endpoint }) = &args.action {
        return mesh::worker(endpoint).await;
    }
    #[cfg(target_os = "linux")]
    if let Some(Action::MeshService { uid }) = args.action {
        return linux_service::serve(uid).await;
    }
    #[cfg(windows)]
    match args.action {
        Some(Action::MeshService) => return windows_service::dispatch(),
        Some(Action::InstallAdapter) => return windows_service::install(),
        Some(Action::RemoveAdapter) => return windows_service::uninstall(),
        _ => {}
    }
    let mesh_listen = mesh::Listen {
        port: args.mesh_port,
        transport: args.transport,
    };
    if matches!(args.action, Some(Action::Licenses)) {
        print!("{}", include_str!("../THIRD_PARTY.txt"));
        return Ok(());
    }
    let standard = args.dir.is_none()
        && args.cert.is_none()
        && args.listen == SocketAddr::from(([127, 0, 0, 1], 8443));
    let background = matches!(args.action, Some(Action::Background));
    let dir = match args.dir {
        Some(d) => d,
        None => directories::BaseDirs::new()
            .context("没有用户配置目录")?
            .config_dir()
            .join("LiteLink"),
    };
    fs::create_dir_all(&dir)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        ensure!(
            dir.metadata()?.mode() & 0o022 == 0,
            "配置目录不可允许组或其他用户写入"
        );
    }
    match args.action {
        Some(Action::NewCert) => {
            tls::generate(&dir, args.listen.ip())?;
            let (_, pin) = tls::server(&dir.join("cert.pem"), &dir.join("key.pem"))?;
            println!(
                "已在 {} 生成新证书。更新其他入口的登记指纹后再使用。\n证书 SHA-256 {pin}",
                dir.display()
            );
            return Ok(());
        }
        Some(Action::Mesh) => return mesh::run(&dir).await,
        Some(Action::Create | Action::Join) => {
            return mesh::setup(
                &dir,
                args.ip,
                args.seed,
                matches!(args.action, Some(Action::Join)),
                mesh_listen,
            );
        }
        _ => {}
    }
    let file = dir.join("device.json");
    let fresh = !file.try_exists()?;
    if background {
        ensure!(!fresh && standard, "自启需要已初始化的默认配置");
    }
    let mut profile = if !fresh {
        ensure!(
            !matches!(args.action, Some(Action::Init)),
            "已初始化，请使用 passwd 修改密码"
        );
        Profile::read(&file)?
    } else {
        ensure!(
            matches!(args.action, Some(Action::Init | Action::Serve) | None),
            "请先运行 litelink init"
        );
        let name = args
            .name
            .unwrap_or_else(|| gethostname::gethostname().to_string_lossy().into_owned());
        if args.cert.is_none()
            && !dir.join("cert.pem").try_exists()?
            && !dir.join("identity.pem").try_exists()?
        {
            tls::generate(&dir, args.listen.ip())?;
        }
        if matches!(args.action, Some(Action::Init)) {
            let p = Profile::create(name)?;
            config::write(&file, &serde_json::to_vec_pretty(&p)?, false)?;
            p
        } else {
            Profile::pending(name)?
        }
    };
    match args.action {
        Some(Action::Passwd) => profile.password()?,
        Some(Action::Forget { name }) => profile.peers.retain(|p| p.name != name),
        Some(Action::Trust { name, address, pin }) => {
            profile.peers.retain(|p| p.name != name);
            profile.peers.push(Peer {
                name,
                address,
                pin: pin.to_ascii_lowercase(),
            });
        }
        _ => {
            let external = args.cert.is_some();
            let identity = dir.join("identity.pem");
            let (acceptor, pin) = if let (Some(cert), Some(key)) = (args.cert, args.key) {
                tls::server(&cert, &key)?
            } else if identity.try_exists()? {
                tls::server(&identity, &identity)?
            } else {
                tls::server(&dir.join("cert.pem"), &dir.join("key.pem"))?
            };
            println!("设备 {}\n证书 SHA-256 {pin}", profile.name);
            if matches!(args.action, Some(Action::Init)) {
                return Ok(());
            }
            let elevated = config::elevated()?;
            ensure!(
                !elevated || args.listen.ip().is_loopback(),
                "请使用普通账户运行非本机 Web 终端"
            );
            if elevated {
                eprintln!("管理员权限，仅允许回环测试，请勿转发此端口。");
            }
            return web::serve(
                profile,
                file,
                web::Launch {
                    pin,
                    tls: acceptor,
                    address: args.listen,
                    elevated,
                    mesh_listen,
                    external,
                    fresh,
                    standard,
                    #[cfg(windows)]
                    background,
                    open: args.action.is_none(),
                },
            )
            .await;
        }
    };
    profile.save(&file)?;
    println!("配置已保存，重启 Web 服务后生效。");
    Ok(())
}

#[cfg(test)]
mod checks;
