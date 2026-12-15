use crate::sysproxy::{common::SysproxyInfo, error::SysproxyError};

#[cfg(target_os = "windows")]
use crate::sysproxy::windows;

#[cfg(target_os = "linux")]
use crate::sysproxy::linux::LinuxSysproxyBackend;

#[cfg(target_os = "windows")]
pub fn get_sys_proxy() -> Result<SysproxyInfo, SysproxyError> {
    windows::get_proxy()
}

#[cfg(target_os = "linux")]
pub fn get_sys_proxy() -> Result<SysproxyInfo, SysproxyError> {
    LinuxSysproxyBackend::default().get_proxy()
}

#[cfg(not(any(target_os = "linux", target_os = "windows")))]
pub fn get_sys_proxy() -> Result<SysproxyInfo, SysproxyError> {
    Err(SysproxyError::UnsupportedOS(
        std::env::consts::OS.to_string(),
    ))
}

#[cfg(target_os = "windows")]
pub fn set_sys_proxy(proxy: SysproxyInfo) -> Result<(), SysproxyError> {
    windows::set_proxy(proxy)
}

#[cfg(target_os = "linux")]
#[expect(clippy::needless_pass_by_value, reason = "windows side parity")]
pub fn set_sys_proxy(proxy: SysproxyInfo) -> Result<(), SysproxyError> {
    LinuxSysproxyBackend::default().set_proxy(&proxy)
}

#[cfg(not(any(target_os = "linux", target_os = "windows")))]
pub fn set_sys_proxy() -> Result<(), SysproxyError> {
    Err(SysproxyError::UnsupportedOS(
        std::env::consts::OS.to_string(),
    ))
}
