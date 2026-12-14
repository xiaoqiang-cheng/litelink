//! The only boundary between LiteLink and the vendored EasyTier API.
use crate::config::{fingerprint, prompt_secret, random, write};
use anyhow::{Context, Result, ensure};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD as B64};
use easytier::{
    common::config::{ConfigLoader, TomlConfigLoader},
    instance::instance::Instance,
};
use serde::{Deserialize, Serialize};
use std::{fs, net::Ipv4Addr, path::Path, time::Duration};
use url::Url;

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Invite {
    secret: String,
    seed: String,
}

pub const DEFAULT_PORT: u16 = 11010;

#[derive(Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, clap::ValueEnum)]
#[serde(rename_all = "lowercase")]
pub enum Transport {
    #[default]
    Both,
    Tcp,
    Udp,
    Proxy,
}

#[derive(Clone, Copy, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Listen {
    pub port: u16,
    pub transport: Transport,
}

impl Default for Listen {
    fn default() -> Self {
        Self {
            port: DEFAULT_PORT,
            transport: Transport::Both,
        }
    }
}

impl Listen {
    fn endpoints(self) -> Result<String> {
        ensure!(self.port >= 1024, "组网端口范围为 1024–65535");
        if self.transport == Transport::Proxy {
            // TLS terminates at the local HTTPS reverse proxy, never on a public ws listener.
            return Ok(serde_json::to_string(&[format!(
                "ws://127.0.0.1:{}/mesh",
                self.port
            )])?);
        }
        let mut endpoints = Vec::new();
        if self.transport != Transport::Udp {
            endpoints.push(format!("tcp://0.0.0.0:{}", self.port));
        }
        if self.transport != Transport::Tcp {
            endpoints.push(format!("udp://0.0.0.0:{}", self.port));
        }
        Ok(serde_json::to_string(&endpoints)?)
    }
}

impl Invite {
    fn parse(token: &str) -> Result<Self> {
        ensure!(token.len() <= 1500, "组网令牌过长");
        let raw = B64.decode(
            token
                .strip_prefix("litelink1.")
                .context("未知组网令牌格式")?,
        )?;
        serde_json::from_slice(&raw).map_err(|_| anyhow::anyhow!("组网令牌无效"))
    }
    fn render(&self, ip: Option<Ipv4Addr>, join: bool, listen: Listen) -> Result<String> {
        ensure!(
            B64.decode(&self.secret).is_ok_and(|v| v.len() == 32),
            "组网令牌无效"
        );
        ensure!(self.seed.len() <= 300, "引导地址过长");
        let u = Url::parse(&self.seed).map_err(|_| anyhow::anyhow!("无效引导地址"))?;
        let host = u.host_str().context("缺少引导主机")?;
        ensure!(
            host.len() < 254
                && !host.is_empty()
                && host
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-')),
            "无效引导主机"
        );
        let advertised = match (u.scheme(), u.port()) {
            ("wss", None) => format!("wss://{host}/mesh"),
            ("tcp" | "udp", Some(port)) if port > 0 => format!("{}://{host}:{port}", u.scheme()),
            _ => anyhow::bail!("无效引导协议或端口"),
        };
        ensure!(self.seed == advertised, "无效引导地址");
        if !join {
            ensure!(
                matches!(
                    (u.scheme(), listen.transport),
                    ("wss", Transport::Proxy)
                        | ("tcp", Transport::Both | Transport::Tcp)
                        | ("udp", Transport::Both | Transport::Udp)
                ),
                "引导协议与本机监听不匹配"
            );
        }
        let endpoints = listen.endpoints()?;
        let addr = match ip {
            Some(addr) => {
                ensure!(
                    addr.is_private() && !matches!(addr.octets()[3], 0 | 255),
                    "请指定可用的私网 IPv4"
                );
                format!("ipv4 = \"{addr}\"")
            }
            None => "dhcp = true".into(),
        };
        let name = &fingerprint(self.secret.as_bytes())[..16];
        let mut text = format!(
            r#"{addr}
listeners = {endpoints}
[network_identity]
network_name = "litelink-{name}"
network_secret = "{}"
[flags]
private_mode = true
enable_encryption = true
encryption_algorithm = "aes-gcm"
disable_upnp = true
"#,
            self.secret
        );
        if join {
            text += &format!("[[peer]]\nuri = \"{}\"\n", self.seed);
        }
        Ok(text)
    }
}

fn load(text: &str) -> Result<TomlConfigLoader> {
    // Upstream TOML errors include the full input and therefore the network key.
    let conf = TomlConfigLoader::new_from_str(text).map_err(|_| anyhow::anyhow!("网络配置无效"))?;
    let mut flags = conf.get_flags();
    ensure!(
        flags.private_mode && flags.enable_encryption && flags.encryption_algorithm == "aes-gcm",
        "LiteLink 需要私有网络和 AES-GCM"
    );
    flags.disable_upnp = true;
    conf.set_flags(flags);
    let identity = conf.get_network_identity();
    ensure!(
        identity
            .network_secret
            .is_some_and(|s| B64.decode(&s).is_ok_and(|b| b.len() == 32)),
        "缺少有效网络密钥"
    );
    ensure!(
        conf.get_dhcp() || conf.get_ipv4().is_some(),
        "缺少虚拟地址或 DHCP 配置"
    );
    Ok(conf)
}
#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Plan {
    invite: Invite,
    pub ip: Option<Ipv4Addr>,
    pub join: bool,
    pub resume: bool,
    #[serde(default)]
    pub listen: Listen,
}
impl Plan {
    pub fn new(
        token: Option<&str>,
        seed: Option<String>,
        ip: Option<Ipv4Addr>,
        listen: Listen,
    ) -> Result<Self> {
        let join = token.is_some();
        let mut invite = match token {
            Some(s) => Invite::parse(s.trim())?,
            None => Invite {
                secret: random::<32>()?,
                seed: String::new(),
            },
        };
        if let Some(s) = seed {
            invite.seed = s;
        }
        let plan = Self {
            invite,
            ip,
            join,
            resume: false,
            listen,
        };
        plan.config()?;
        Ok(plan)
    }
    fn config(&self) -> Result<TomlConfigLoader> {
        // EasyTier DHCP waits for an existing route. Give the creator the
        // first address of a deterministic private /24 before any peers join.
        let ip = if !self.join && self.ip.is_none() {
            let bytes = ring::digest::digest(&ring::digest::SHA256, self.invite.secret.as_bytes());
            let b = bytes.as_ref();
            Some(Ipv4Addr::new(10, 64 + b[0] % 64, b[1], 1))
        } else {
            self.ip
        };
        load(&self.invite.render(ip, self.join, self.listen)?)
    }
    pub fn validate(&self) -> Result<()> {
        self.config().map(|_| ())
    }
    pub fn seed(&self) -> &str {
        &self.invite.seed
    }
    pub fn token(&self) -> Result<String> {
        Ok(format!(
            "litelink1.{}",
            B64.encode(serde_json::to_vec(&self.invite)?)
        ))
    }
    pub fn read(dir: &Path) -> Result<Option<Self>> {
        let file = dir.join("network.json");
        if !file.try_exists()? {
            return Ok(None);
        }
        ensure!(file.metadata()?.len() <= 4096, "网络配置过大");
        let plan: Self = serde_json::from_slice(&fs::read(file)?)
            .map_err(|_| anyhow::anyhow!("网络配置无效"))?;
        plan.config()?;
        Ok(Some(plan))
    }
    pub fn save(&self, dir: &Path, replace: bool) -> Result<()> {
        self.config()?;
        write(
            &dir.join("network.json"),
            &serde_json::to_vec(self)?,
            replace,
        )
    }
}

pub fn setup(
    dir: &Path,
    ip: Option<Ipv4Addr>,
    seed: Option<String>,
    join: bool,
    listen: Listen,
) -> Result<()> {
    let token = if join {
        Some(prompt_secret("粘贴组网令牌 > ")?)
    } else {
        None
    };
    let plan = Plan::new(token.as_deref(), seed, ip, listen)?;
    plan.save(dir, false)
        .context("无法创建网络配置，请检查权限或已有网络")?;
    if !join {
        println!(
            "组网令牌含网络密钥，请保密保存并只分发给可信成员。\n{}",
            plan.token()?
        );
    }
    println!("配置已写入。运行 litelink mesh 或在浏览器中启动网络。");
    Ok(())
}
#[cfg(windows)]
fn driver() -> Result<tempfile::TempDir> {
    let dir = tempfile::Builder::new().prefix("litelink-tun-").tempdir()?;
    let path = dir.path().join("wintun.dll");
    let bytes = include_bytes!("../third_party/EasyTier/easytier/third_party/x86_64/wintun.dll");
    ensure!(
        fingerprint(bytes) == "e5da8447dc2c320edc0fc52fa01885c103de8c118481f683643cacc3220dafce",
        "驱动校验失败"
    );
    write(&path, bytes, false)?;
    easytier::instance::virtual_nic::LINK_WINTUN
        .set(path.canonicalize()?)
        .map_err(|_| anyhow::anyhow!("驱动已初始化"))?;
    Ok(dir)
}

#[derive(Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Device {
    pub name: String,
    pub ip: Ipv4Addr,
}
#[derive(Default, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Report {
    pub ip: Option<Ipv4Addr>,
    pub devices: Vec<Device>,
}
#[cfg(windows)]
type Channel = tokio::net::windows::named_pipe::NamedPipeClient;
#[cfg(unix)]
type Channel = tokio::net::UnixStream;

pub async fn send(
    w: &mut (impl tokio::io::AsyncWrite + Unpin),
    data: &impl Serialize,
) -> Result<()> {
    use tokio::io::AsyncWriteExt;
    let bytes = serde_json::to_vec(data)?;
    ensure!(bytes.len() <= 32768, "组网消息过长");
    w.write_u32(bytes.len() as u32).await?;
    w.write_all(&bytes).await?;
    Ok(())
}
pub async fn receive<T: serde::de::DeserializeOwned>(
    r: &mut (impl tokio::io::AsyncRead + Unpin),
) -> Result<T> {
    use tokio::io::AsyncReadExt;
    let size = r.read_u32().await? as usize;
    ensure!(size <= 32768, "组网消息过长");
    let mut data = vec![0; size];
    r.read_exact(&mut data).await?;
    serde_json::from_slice(&data).map_err(|_| anyhow::anyhow!("本地组网消息无效"))
}

pub async fn worker(endpoint: &str) -> Result<()> {
    ensure!(crate::config::elevated()?, "未取得网卡管理权限");
    let channel = crate::platform::connect(endpoint).await?;
    run_channel(channel).await
}

pub async fn run_channel(mut channel: Channel) -> Result<()> {
    let (plan, name): (Plan, String) =
        tokio::time::timeout(Duration::from_secs(8), receive(&mut channel)).await??;
    // Rebuild the complete engine configuration from validated fields. Never
    // accept a path, shell command, raw TOML or additional flags from the UI.
    let cfg = plan.config()?;
    ensure!(
        name.len() <= 128 && !name.chars().any(char::is_control),
        "无效设备名"
    );
    cfg.set_hostname(Some(name));
    engine(cfg, Some(channel)).await
}
pub async fn run(dir: &Path) -> Result<()> {
    let plan = Plan::read(dir)?.context("请先创建或加入网络")?;
    engine(plan.config()?, None).await
}
async fn engine(cfg: TomlConfigLoader, mut channel: Option<Channel>) -> Result<()> {
    use tokio::io::AsyncReadExt;
    #[cfg(windows)]
    let _driver = driver()?;
    let mut node = Instance::new(cfg);
    node.run()
        .await
        .map_err(|_| anyhow::anyhow!("EasyTier 启动失败，检查 TUN 权限、虚拟地址和监听端口"))?;
    let ctx = node.get_global_ctx();
    if channel.is_none() {
        println!("内嵌 EasyTier {} 已启动。Ctrl+C 停止。", easytier::VERSION);
    }
    let mut ticks = tokio::time::interval(Duration::from_secs(2));
    let mut last = None;
    // A Windows SCM adapter may have no console. Its control handler and
    // local channel own shutdown, so never wait on a failing Ctrl+C handler.
    let console_signals = !cfg!(windows) || channel.is_none();
    let closing = crate::shutdown();
    tokio::pin!(closing);
    loop {
        tokio::select! {
            _=&mut closing, if console_signals=>break,
            _=async{if let Some(c)=channel.as_mut(){let _=c.read_u8().await;}else{std::future::pending::<()>().await}}=>break,
            _=node.wait()=>anyhow::bail!("EasyTier 已停止"),
            _=ticks.tick()=>{
                let ip=ctx.get_ipv4().map(|a|a.address());
                let mut devices=Vec::new();
                for r in node.get_peer_manager().list_routes().await {
                    let Some(addr)=r.ipv4_addr.and_then(|v|v.address) else{continue};
                    let addr=Ipv4Addr::from(addr);
                    if !addr.is_private()||Some(addr)==ip{continue;}
                    devices.push(Device{ip:addr,name:r.hostname.chars().filter(|c|!c.is_control()).take(32).collect()});
                    if devices.len()>=64{break;}
                }
                devices.sort_by_key(|p|p.ip);
                let report=Report{ip,devices};
                if let Some(c)=channel.as_mut(){
                    if !matches!(tokio::time::timeout(Duration::from_secs(4),send(c,&report)).await,Ok(Ok(_))){break;}
                }else if last.as_ref()!=Some(&report){
                    println!("虚拟地址 {} · 对端路由 {}",ip.map(|v|v.to_string()).unwrap_or_else(||"待分配".into()),report.devices.len());
                    last=Some(report);
                }
            }
        }
    }
    node.clear_resources().await;
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn creator_bootstraps_dhcp_without_a_peer() {
        let plan = Plan::new(
            None,
            Some("udp://gateway.example:11010".into()),
            None,
            Listen::default(),
        )
        .unwrap();
        let first = plan.config().unwrap().get_ipv4().unwrap().address();
        assert!(first.is_private());
        assert_eq!(first.octets()[3], 1);
        let dir = tempfile::tempdir().unwrap();
        plan.save(dir.path(), false).unwrap();
        let saved = Plan::read(dir.path()).unwrap().unwrap();
        assert_eq!(saved.config().unwrap().get_ipv4().unwrap().address(), first);
        let join = Plan::new(Some(&saved.token().unwrap()), None, None, Listen::default()).unwrap();
        assert!(join.config().unwrap().get_dhcp());
        assert_eq!(join.token().unwrap(), plan.token().unwrap());
        assert!(plan.save(dir.path(), false).is_err());
    }

    #[test]
    fn advertised_endpoint_does_not_change_member_listeners() {
        let listen = Listen {
            port: 11020,
            transport: Transport::Udp,
        };
        let creator =
            Plan::new(None, Some("udp://edge.example:32100".into()), None, listen).unwrap();
        let urls = creator.config().unwrap().get_listener_uris();
        assert_eq!(urls.len(), 1);
        assert_eq!(urls[0].as_str(), "udp://0.0.0.0:11020");
        let token = creator.token().unwrap();
        let member = Plan::new(
            Some(&token),
            None,
            None,
            Listen {
                port: 32101,
                transport: Transport::Tcp,
            },
        )
        .unwrap();
        assert_eq!(member.seed(), "udp://edge.example:32100");
        assert_eq!(
            member.config().unwrap().get_listener_uris()[0].as_str(),
            "tcp://0.0.0.0:32101"
        );
        for port in [0, 80, 1023] {
            assert!(Plan::new(Some(&token), None, None, Listen { port, ..listen }).is_err());
        }
    }

    #[test]
    fn proxy_uses_loopback_and_only_accepts_canonical_https_endpoint() {
        let listen = Listen {
            port: 11020,
            transport: Transport::Proxy,
        };
        let seed = "wss://vpn.example.com/mesh";
        let plan = Plan::new(None, Some(seed.into()), None, listen).unwrap();
        assert_eq!(
            plan.config().unwrap().get_listener_uris()[0].as_str(),
            "ws://127.0.0.1:11020/mesh"
        );
        let peer = Plan::new(Some(&plan.token().unwrap()), None, None, Listen::default()).unwrap();
        assert_eq!(peer.seed(), seed);
        for s in [
            "wss://vpn.example.com/other",
            "wss://user@vpn.example.com/mesh",
            "wss://vpn.example.com/mesh?x",
            "ws://vpn.example.com/mesh",
            "udp://vpn.example.com:11020",
        ] {
            assert!(Plan::new(None, Some(s.into()), None, listen).is_err());
        }
    }

    #[test]
    fn parse_and_roundtrip() {
        let mut v = Invite {
            secret: random::<32>().unwrap(),
            seed: "udp://example.org:11010".into(),
        };
        let token = format!("litelink1.{}", B64.encode(serde_json::to_vec(&v).unwrap()));
        assert_eq!(Invite::parse(&token).unwrap().secret, v.secret);
        assert!(Invite::parse(&token[4..]).is_err());
        let text = v
            .render(Some("10.83.0.1".parse().unwrap()), false, Listen::default())
            .unwrap();
        let a = load(&text).unwrap();
        let b = load(&v.render(None, true, Listen::default()).unwrap()).unwrap();
        assert_eq!(
            a.get_network_identity().network_name,
            b.get_network_identity().network_name
        );
        assert_eq!(a.get_ipv4().unwrap().address().octets(), [10, 83, 0, 1]);
        assert!(!a.get_dhcp() && b.get_dhcp());
        assert!(a.get_flags().private_mode && a.get_flags().enable_encryption);
        assert!(load(&text.replace("aes-gcm", "xor")).is_err());
        assert!(
            !load(&(text + "\ninvalid syntax"))
                .err()
                .unwrap()
                .to_string()
                .contains(&v.secret)
        );
        for bad in [
            "file:///tmp/file",
            "udp://x:1234\n[flags]",
            "tcp://a:b@host:1",
            "tcp://x:1234/a",
        ] {
            v.seed = bad.into();
            assert!(v.render(None, true, Listen::default()).is_err());
        }
    }
}
