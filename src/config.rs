use anyhow::{Context, Result, ensure};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD as B64};
use ring::{
    digest, pbkdf2,
    rand::{SecureRandom, SystemRandom},
};
use serde::{Deserialize, Serialize};
use std::{io::Write, net::SocketAddr, num::NonZeroU32, path::Path};

const ROUNDS: NonZeroU32 = NonZeroU32::new(600_000).unwrap();

#[cfg(not(windows))]
pub use rpassword::prompt_password as prompt_secret;

#[cfg(windows)]
pub fn prompt_secret(prompt: &str) -> std::io::Result<String> {
    use std::{fs::OpenOptions, io, os::windows::io::AsRawHandle};
    use windows_sys::Win32::System::Console::WriteConsoleW;

    // rpassword writes prompt bytes directly to CONOUT$, which interprets
    // them in the active code page. Use Unicode without changing the shell.
    let console = OpenOptions::new().write(true).open("CONOUT$")?;
    let text: Vec<u16> = prompt.encode_utf16().collect();
    let mut written = 0;
    // SAFETY: The file and UTF-16 buffer stay live for this synchronous call.
    let ok = unsafe {
        WriteConsoleW(
            console.as_raw_handle(),
            text.as_ptr(),
            text.len() as u32,
            &mut written,
            std::ptr::null(),
        )
    };
    if ok == 0 {
        return Err(io::Error::last_os_error());
    }
    if written as usize != text.len() {
        return Err(io::ErrorKind::WriteZero.into());
    }
    rpassword::read_password()
}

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
/// Create private directories at mkdir time, even with a permissive umask.
/// Only LiteLink's own default directory may be repaired in place.
pub fn prepare_dir(dir: &Path, default_dir: &Path) -> Result<()> {
    let mut builder = std::fs::DirBuilder::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(0o700);
    }
    builder
        .recursive(true)
        .create(dir)
        .with_context(|| format!("无法创建配置目录 {}", dir.display()))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt};
        let directory = std::fs::OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_DIRECTORY | libc::O_NOFOLLOW)
            .open(dir)
            .with_context(|| {
                format!("无法打开配置目录 {}，请使用可访问的真实目录", dir.display())
            })?;
        let meta = directory.metadata()?;
        if meta.mode() & 0o022 != 0 {
            // SAFETY: geteuid takes no arguments and cannot fail.
            let uid = unsafe { libc::geteuid() };
            ensure!(
                dir == default_dir && meta.uid() == uid,
                "配置目录 {} 允许其他用户写入（权限 {:o}）。请使用当前账户的专用目录，或通过 --dir 指定新目录",
                dir.display(),
                meta.mode() & 0o777
            );
            // Use the same open directory for ownership, chmod and readback.
            directory
                .set_permissions(std::fs::Permissions::from_mode(0o700))
                .with_context(|| format!("无法收紧配置目录 {} 的权限", dir.display()))?;
            ensure!(
                directory.metadata()?.mode() & 0o077 == 0,
                "配置目录 {} 无法设为私有，请通过 --dir 选择支持 Unix 权限的目录",
                dir.display()
            );
        }
    }
    #[cfg(not(unix))]
    let _ = default_dir;
    Ok(())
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

#[derive(Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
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
    !s.is_empty() && s.trim() == s && s.len() <= 128 && !s.chars().any(char::is_control)
}

#[derive(Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Profile {
    pub name: String,
    salt: String,
    hash: String,
    pub peers: Vec<Peer>,
}
impl Profile {
    pub fn pending(name: String) -> Result<Self> {
        ensure!(valid_name(&name), "无效的设备名");
        let p = Self {
            name,
            salt: String::new(),
            hash: String::new(),
            peers: Vec::new(),
        };
        Ok(p)
    }
    pub fn create(name: String) -> Result<Self> {
        let mut p = Self::pending(name)?;
        p.password()?;
        Ok(p)
    }
    pub fn password(&mut self) -> Result<()> {
        let pass = prompt_secret("设置本机 Web 密码（至少 12 个字符） > ")?;
        ensure!(pass == prompt_secret("确认密码 > ")?, "密码不一致");
        self.set_password(&pass)
    }
    pub fn set_password(&mut self, pass: &str) -> Result<()> {
        ensure!(
            pass.chars().count() >= 12 && pass.len() <= 256 && !pass.trim().is_empty(),
            "密码应至少 12 个字符，最多 256 字节"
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
    pub fn validate(&self) -> Result<()> {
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
        let mut names = std::collections::HashSet::from([&self.name]);
        ensure!(
            self.peers.iter().all(|peer| names.insert(&peer.name)),
            "设备名重复"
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
        let data = serde_json::to_vec_pretty(self)?;
        ensure!(data.len() < 65536, "设备配置过大");
        write(file, &data, true)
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
