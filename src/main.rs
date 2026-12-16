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

use anyhow::{Result, ensure};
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
    #[arg(long)]
    listen: Option<SocketAddr>,
    #[arg(long)]
    name: Option<String>,
    #[arg(long, requires = "key")]
    cert: Option<PathBuf>,
    #[arg(long, requires = "cert")]
    key: Option<PathBuf>,
    #[arg(long)]
    seed: Option<String>,
    /// 本机组网端口，与令牌中的公网地址独立
    #[arg(long, value_parser=clap::value_parser!(u16).range(1024..))]
    mesh_port: Option<u16>,
    #[arg(long, value_enum)]
    transport: Option<mesh::Transport>,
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
    /// 保存启动参数，下次启动时使用
    Configure {
        /// 清除之前保存的启动参数，保留自启开关
        #[arg(long)]
        reset: bool,
    },
    /// 安装后以当前用户启动并打开网页
    Install,
    /// 打开正在运行的入口，无桌面时显示链接
    Open,
    /// 从系统启动项运行，不打开浏览器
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
    if matches!(args.action, Some(Action::Licenses)) {
        print!("{}", include_str!("../THIRD_PARTY.txt"));
        return Ok(());
    }
    let background = matches!(args.action, Some(Action::Background));
    let install = matches!(args.action, Some(Action::Install));
    let explicit_dir = args.dir.is_some();
    let saved = if !explicit_dir
        || matches!(
            args.action,
            Some(Action::Configure { .. } | Action::Background | Action::Install)
        ) {
        startup::Plan::read()?
    } else {
        None
    };
    let enabled = saved.as_ref().is_none_or(|s| s.enabled);
    if background && !enabled {
        return Ok(());
    }
    if install {
        ensure!(!config::elevated()?, "请从普通用户桌面打开 LiteLink");
    }
    let previous = saved.as_ref().filter(|_| {
        !explicit_dir && !matches!(args.action, Some(Action::Configure { reset: true }))
    });
    let absolute = |p: PathBuf| std::path::absolute(p);
    let dir = args
        .dir
        .map(absolute)
        .transpose()?
        .or_else(|| previous.map(|s| s.dir.clone()))
        .unwrap_or(startup::base()?);
    let listen = args
        .listen
        .or_else(|| previous.map(|s| s.listen))
        .unwrap_or_else(|| SocketAddr::from(([127, 0, 0, 1], 8443)));
    let cert = args
        .cert
        .map(absolute)
        .transpose()?
        .or_else(|| previous.and_then(|s| s.cert.clone()));
    let key = args
        .key
        .map(absolute)
        .transpose()?
        .or_else(|| previous.and_then(|s| s.key.clone()));
    let mesh_listen = mesh::Listen {
        port: args
            .mesh_port
            .or_else(|| previous.map(|s| s.mesh.port))
            .unwrap_or(mesh::DEFAULT_PORT),
        transport: args
            .transport
            .or_else(|| previous.map(|s| s.mesh.transport))
            .unwrap_or_default(),
    };
    let plan = startup::Plan {
        dir: dir.clone(),
        listen,
        cert: cert.clone(),
        key: key.clone(),
        mesh: mesh_listen,
        enabled,
    };
    if matches!(args.action, Some(Action::Configure { .. })) {
        if let (Some(c), Some(k)) = (&cert, &key) {
            tls::server(c, k)?;
        }
        ensure!(
            !config::elevated()? || listen.ip().is_loopback(),
            "请使用普通账户配置非本机 Web 终端"
        );
        plan.save()?;
        println!("启动配置已保存，下次启动使用 https://{listen}/");
        return Ok(());
    }
    let first_desktop =
        args.action.is_none() && !explicit_dir && saved.is_none() && !config::elevated()?;
    if matches!(args.action, Some(Action::Open)) {
        ensure!(dir.is_dir(), "请先启动 LiteLink");
    }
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
            tls::generate(&dir, listen.ip())?;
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
    let mut profile = if !fresh {
        ensure!(
            !matches!(args.action, Some(Action::Init)),
            "已初始化，请使用 passwd 修改密码"
        );
        Profile::read(&file)?
    } else {
        ensure!(
            matches!(
                args.action,
                Some(
                    Action::Init
                        | Action::Serve
                        | Action::Background
                        | Action::Install
                        | Action::Open
                ) | None
            ),
            "请先运行 litelink init"
        );
        let name = args
            .name
            .unwrap_or_else(|| gethostname::gethostname().to_string_lossy().into_owned());
        if !matches!(args.action, Some(Action::Open))
            && cert.is_none()
            && !dir.join("cert.pem").try_exists()?
            && !dir.join("identity.pem").try_exists()?
        {
            tls::generate(&dir, listen.ip())?;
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
            let identity = dir.join("identity.pem");
            let (acceptor, pin) = if let (Some(cert), Some(key)) = (cert, key) {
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
                !elevated || listen.ip().is_loopback(),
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
                    address: listen,
                    elevated,
                    mesh_listen,
                    fresh,
                    plan,
                    register: enabled && (install || first_desktop),
                    background,
                    #[cfg(windows)]
                    desktop: install || first_desktop,
                    open_only: matches!(args.action, Some(Action::Open)),
                    open: install
                        || args.action.is_none()
                        || matches!(args.action, Some(Action::Open)),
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
