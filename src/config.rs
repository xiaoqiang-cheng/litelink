use anyhow::{Context, Result, ensure};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD as B64};
use ring::{
    digest, pbkdf2,
    rand::{SecureRandom, SystemRandom},
};
use serde::{Deserialize, Serialize};
use std::{io::Write, net::SocketAddr, num::NonZeroU32, path::Path};

const ROUNDS: NonZeroU32 = NonZeroU32::new(600_000).unwrap();

pub fn random<const N: usize>() -> Result<String> {
    let mut data = [0u8; N];
    SystemRandom::new()
        .fill(&mut data)
        .map_err(|_| anyhow::anyhow!("系统随机数不可用"))?;
    Ok(B64.encode(data))
}
pub fn fingerprint(data: &[u8]) -> String {
    digest::digest(&digest::SHA256, data)
        .as_ref()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}
pub fn write(file: &Path, data: &[u8], replace: bool) -> Result<()> {
    let mut tmp = tempfile::NamedTempFile::new_in(file.parent().context("无效配置目录")?)?;
    tmp.write_all(data)?;
    tmp.as_file().sync_all()?;
    if replace {
        tmp.persist(file)?;
    } else {
        tmp.persist_noclobber(file)?;
    }
    Ok(())
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub struct Peer {
    pub name: String,
    pub address: SocketAddr,
    pub pin: String,
}
impl Peer {
    pub fn valid(&self) -> bool {
        let ip = self.address.ip();
        self.address.port() > 0
            && (ip.is_loopback()
                || match ip {
                    std::net::IpAddr::V4(v) => v.is_private(),
                    std::net::IpAddr::V6(v) => v.is_unique_local(),
                })
            && self.pin.len() == 64
            && self.pin.bytes().all(|b| b.is_ascii_hexdigit())
            && valid_name(&self.name)
    }
}
fn valid_name(s: &str) -> bool {
    !s.trim().is_empty() && s.len() <= 128 && !s.chars().any(char::is_control)
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub struct Profile {
    pub name: String,
    salt: String,
    hash: String,
    // Go emits null for a nil slice.
    #[serde(default, deserialize_with = "peers_or_empty")]
    pub peers: Vec<Peer>,
}
fn peers_or_empty<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Vec<Peer>, D::Error> {
    Ok(Option::<Vec<Peer>>::deserialize(d)?.unwrap_or_default())
}
impl Profile {
    pub fn create(name: String) -> Result<Self> {
        ensure!(valid_name(&name), "无效的设备名");
        let mut p = Self {
            name,
            salt: String::new(),
            hash: String::new(),
            peers: Vec::new(),
        };
        p.password()?;
        Ok(p)
    }
    pub fn password(&mut self) -> Result<()> {
        let pass = rpassword::prompt_password("设置本机 Web 密码（至少 12 个字符） > ")?;
        ensure!(
            pass.chars().count() >= 12 && pass.len() <= 256 && !pass.trim().is_empty(),
            "密码应至少 12 个字符，最多 256 字节"
        );
        ensure!(
            pass == rpassword::prompt_password("确认密码 > ")?,
            "密码不一致"
        );
        self.salt = random::<24>()?;
        let mut derived = [0u8; 32];
        pbkdf2::derive(
            pbkdf2::PBKDF2_HMAC_SHA256,
            ROUNDS,
            self.salt.as_bytes(),
            pass.as_bytes(),
            &mut derived,
        );
        self.hash = B64.encode(derived);
        Ok(())
    }
    pub fn verify(&self, pass: &[u8]) -> bool {
        let Ok(hash) = B64.decode(&self.hash) else {
            return false;
        };
        hash.len() == 32
            && pbkdf2::verify(
                pbkdf2::PBKDF2_HMAC_SHA256,
                ROUNDS,
                self.salt.as_bytes(),
                pass,
                &hash,
            )
            .is_ok()
    }
    fn validate(&self) -> Result<()> {
        ensure!(
            valid_name(&self.name)
                && !self.salt.is_empty()
                && B64.decode(&self.hash).is_ok_and(|v| v.len() == 32),
            "无效的设备配置"
        );
        ensure!(
            self.peers.len() <= 64 && self.peers.iter().all(Peer::valid),
            "请检查目标设备名、私网地址和证书指纹，最多 64 台"
        );
        Ok(())
    }
    pub fn read(file: &Path) -> Result<Self> {
        ensure!(file.metadata()?.len() < 65536, "设备配置过大");
        let p: Self = serde_json::from_slice(&std::fs::read(file)?)
            .map_err(|_| anyhow::anyhow!("设备配置格式错误"))?;
        p.validate()?;
        Ok(p)
    }
    pub fn save(&self, file: &Path) -> Result<()> {
        self.validate()?;
        write(file, &serde_json::to_vec_pretty(self)?, true)
    }
}
#[cfg(unix)]
pub fn elevated() -> Result<bool> {
    Ok(unsafe { libc::geteuid() } == 0)
}
#[cfg(windows)]
pub fn elevated() -> Result<bool> {
    use windows_sys::Win32::{
        Foundation::CloseHandle,
        Security::{GetTokenInformation, TOKEN_ELEVATION, TOKEN_QUERY, TokenElevation},
        System::Threading::{GetCurrentProcess, OpenProcessToken},
    };
    unsafe {
        let mut token = std::ptr::null_mut();
        ensure!(
            OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) != 0,
            "无法确定进程权限"
        );
        let mut result = TOKEN_ELEVATION { TokenIsElevated: 0 };
        let mut size = 0;
        let ok = GetTokenInformation(
            token,
            TokenElevation,
            (&raw mut result).cast(),
            size_of::<TOKEN_ELEVATION>() as u32,
            &mut size,
        );
        CloseHandle(token);
        ensure!(ok != 0, "无法读取进程权限");
        Ok(result.TokenIsElevated != 0)
    }
}

/// Resolve Web and mesh profiles independently. Never copy passwords, certificates
/// or network keys between the privileged and ordinary user directories.
pub fn default_dir(base: &Path, mesh: bool) -> Result<std::path::PathBuf> {
    let current = base.join("LiteLink");
    let old = base.join("LinkMesh");
    let file = if mesh { "network.toml" } else { "device.json" };
    if !current.join(file).try_exists()? && old.join(file).try_exists()? {
        eprintln!("继续使用旧配置目录 {}", old.display());
        return Ok(old);
    }
    Ok(current)
}
