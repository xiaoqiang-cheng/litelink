//! A demand-start service, not a privileged web server. Each activation runs
//! exactly one adapter session, using the same bounded protocol as the UAC worker.
use anyhow::{Result, ensure};
use std::{
    io,
    ptr::{null, null_mut},
    sync::OnceLock,
};
use tokio_util::sync::CancellationToken;
use windows_sys::Win32::{
    Foundation::{CloseHandle, ERROR_SERVICE_DOES_NOT_EXIST, LocalFree},
    Security::{Authorization::*, *},
    System::{
        Services::*,
        Threading::{GetCurrentProcess, OpenProcessToken},
    },
};

const NAME: &str = "LiteLinkMesh";
fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}

struct Handle(SC_HANDLE);
impl Drop for Handle {
    fn drop(&mut self) {
        // SAFETY: this wrapper owns one valid SCM handle.
        unsafe {
            CloseServiceHandle(self.0);
        }
    }
}
fn handle(raw: SC_HANDLE) -> io::Result<Handle> {
    if raw.is_null() {
        Err(io::Error::last_os_error())
    } else {
        Ok(Handle(raw))
    }
}

fn open(access: u32) -> io::Result<Handle> {
    // SAFETY: null selects the local SCM. The service name lives through the call.
    unsafe {
        let manager = handle(OpenSCManagerW(null(), null(), SC_MANAGER_CONNECT))?;
        handle(OpenServiceW(manager.0, wide(NAME).as_ptr(), access))
    }
}

pub fn available() -> bool {
    open(SERVICE_START).is_ok()
}

pub fn start(key: &str) -> Result<bool> {
    let Ok(service) = open(SERVICE_START) else {
        return Ok(false);
    };
    let key = wide(key);
    // SAFETY: StartService copies the single null-terminated argument. It is
    // a one-shot pipe identifier, never a credential or a command line.
    if unsafe { StartServiceW(service.0, 1, &key.as_ptr()) } == 0 {
        return Err(io::Error::last_os_error().into());
    }
    Ok(true)
}

fn user_sid() -> Result<String> {
    // SAFETY: TOKEN_USER and its SID share one aligned, bounded buffer. The
    // OS-generated string remains valid until LocalFree.
    unsafe {
        let mut token = null_mut();
        ensure!(
            OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) != 0,
            "无法读取安装账户"
        );
        let mut info = [0usize; 128];
        let mut needed = 0;
        let ok = GetTokenInformation(
            token,
            TokenUser,
            info.as_mut_ptr().cast(),
            size_of_val(&info) as u32,
            &mut needed,
        );
        CloseHandle(token);
        ensure!(ok != 0, "无法读取用户身份");
        let mut ptr = null_mut();
        let sid = (*info.as_ptr().cast::<TOKEN_USER>()).User.Sid;
        ensure!(ConvertSidToStringSidW(sid, &mut ptr) != 0, "无效的用户身份");
        let mut len = 0;
        while *ptr.add(len) != 0 {
            len += 1;
        }
        let result = String::from_utf16(std::slice::from_raw_parts(ptr, len));
        LocalFree(ptr.cast());
        Ok(result?)
    }
}

pub fn install() -> Result<()> {
    ensure!(crate::config::elevated()?, "需要管理员安装");
    let exe = std::env::current_exe()?;
    let system = winreg::RegKey::predef(winreg::enums::HKEY_LOCAL_MACHINE)
        .open_subkey(r"SOFTWARE\Microsoft\Windows\CurrentVersion")?;
    let base = std::path::PathBuf::from(system.get_value::<String, _>("ProgramFilesDir")?);
    let expected = base.join("LiteLink").join("litelink.exe");
    ensure!(
        exe == expected
            && exe.canonicalize()? == base.canonicalize()?.join("LiteLink").join("litelink.exe"),
        "必须从安装目录配置服务"
    );
    let command = wide(&format!(r#""{}" mesh-service"#, exe.display()));
    let name = wide(NAME);
    // GA for System and local Administrators. RP and LC only (start and
    // query status) for the installing account, including its filtered token.
    let acl = wide(&format!(
        "D:(A;;GA;;;SY)(A;;GA;;;BA)(A;;RPLC;;;{})",
        user_sid()?
    ));
    // SAFETY: the local SCM copies the name and command. The descriptor is
    // allocated by advapi32 and freed after the ACL is copied.
    unsafe {
        let manager = handle(OpenSCManagerW(null(), null(), SC_MANAGER_CREATE_SERVICE))?;
        let service = handle(CreateServiceW(
            manager.0,
            name.as_ptr(),
            wide("LiteLink Network Adapter").as_ptr(),
            SERVICE_ALL_ACCESS,
            SERVICE_WIN32_OWN_PROCESS,
            SERVICE_DEMAND_START,
            SERVICE_ERROR_NORMAL,
            command.as_ptr(),
            null(),
            null_mut(),
            null(),
            null(),
            null(),
        ))?;
        let mut descriptor = null_mut();
        let parsed = ConvertStringSecurityDescriptorToSecurityDescriptorW(
            acl.as_ptr(),
            SDDL_REVISION_1,
            &mut descriptor,
            null_mut(),
        );
        let applied = parsed != 0
            && SetServiceObjectSecurity(service.0, DACL_SECURITY_INFORMATION, descriptor) != 0;
        if !descriptor.is_null() {
            LocalFree(descriptor);
        }
        if !applied {
            DeleteService(service.0);
            anyhow::bail!("组网服务授权失败");
        }
    }
    Ok(())
}

pub fn uninstall() -> Result<()> {
    ensure!(crate::config::elevated()?, "需要管理员卸载");
    match open(0x10000 /* DELETE */) {
        // SAFETY: only the named LiteLink adapter service can be opened.
        Ok(h) => ensure!(unsafe { DeleteService(h.0) } != 0, "无法移除组网服务"),
        Err(e) if e.raw_os_error() == Some(ERROR_SERVICE_DOES_NOT_EXIST as i32) => {}
        Err(e) => return Err(e.into()),
    }
    Ok(())
}

static CANCEL: OnceLock<CancellationToken> = OnceLock::new();
unsafe extern "system" fn control(
    code: u32,
    _: u32,
    _: *mut core::ffi::c_void,
    _: *mut core::ffi::c_void,
) -> u32 {
    if matches!(code, SERVICE_CONTROL_STOP | SERVICE_CONTROL_SHUTDOWN) {
        if let Some(token) = CANCEL.get() {
            token.cancel();
        }
    } else if code != SERVICE_CONTROL_INTERROGATE {
        return 120;
    }
    0
}
unsafe extern "system" fn service_main(count: u32, args: *mut *mut u16) {
    let stop = CANCEL.get_or_init(CancellationToken::new);
    // SAFETY: SCM calls this function with count null-terminated strings.
    let handle =
        unsafe { RegisterServiceCtrlHandlerExW(wide(NAME).as_ptr(), Some(control), null()) };
    if handle.is_null() {
        return;
    }
    let report = |state, exit| {
        let status = SERVICE_STATUS {
            dwServiceType: SERVICE_WIN32_OWN_PROCESS,
            dwCurrentState: state,
            dwControlsAccepted: if state == SERVICE_RUNNING {
                SERVICE_ACCEPT_STOP | SERVICE_ACCEPT_SHUTDOWN
            } else {
                0
            },
            dwWin32ExitCode: exit,
            dwServiceSpecificExitCode: 0,
            dwCheckPoint: 0,
            dwWaitHint: 0,
        };
        // SAFETY: the registration remains valid until SERVICE_STOPPED.
        unsafe {
            SetServiceStatus(handle, &status);
        }
    };
    let run = || -> Result<()> {
        ensure!(count == 2 && !args.is_null(), "缺少本地通道");
        let ptr = unsafe { *args.add(1) };
        ensure!(!ptr.is_null(), "缺少本地通道");
        let mut key = String::new();
        for i in 0..=43 {
            let u = unsafe { *ptr.add(i) };
            if u == 0 {
                break;
            }
            ensure!(u < 128 && i < 43, "无效本地通道");
            key.push(u as u8 as char);
        }
        report(SERVICE_RUNNING, 0);
        tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()?
            .block_on(async {
                tokio::select! {r=crate::mesh::worker(&key)=>r,_=stop.cancelled()=>Ok(())}
            })
    };
    report(SERVICE_STOPPED, if run().is_ok() { 0 } else { 1 });
}

pub fn dispatch() -> Result<()> {
    let mut name = wide(NAME);
    let table = [
        SERVICE_TABLE_ENTRYW {
            lpServiceName: name.as_mut_ptr(),
            lpServiceProc: Some(service_main),
        },
        SERVICE_TABLE_ENTRYW {
            lpServiceName: null_mut(),
            lpServiceProc: None,
        },
    ];
    // SAFETY: both the name and terminated table outlive this blocking call.
    ensure!(
        unsafe { StartServiceCtrlDispatcherW(table.as_ptr()) } != 0,
        "请通过 Windows 服务管理器启动组网服务"
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    #[test]
    fn installation_identity_is_a_sid() {
        assert!(super::user_sid().unwrap().starts_with("S-1-"));
    }
}
