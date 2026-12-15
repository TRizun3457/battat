mod fallback;
mod gsettings;
mod kioslaverc;
mod network_manager;
mod xfconf;

use std::{env, ffi::OsStr, process::Command};

use crate::sysproxy::{common::SysproxyInfo, error::SysproxyError};

#[derive(Debug, Clone, Copy)]
pub enum LinuxSysproxyBackend {
    Gsettings,
    Kioslaverc,
    Networkmanager,
    Xfconf,
    Fallback,
}

impl Default for LinuxSysproxyBackend {
    fn default() -> Self {
        let Ok(xdg_current_desktop) = env::var("XDG_CURRENT_DESKTOP").map(|d| d.to_lowercase())
        else {
            return Self::Fallback;
        };

        xdg_current_desktop
            .split(':')
            .find_map(|desktop| {
                if desktop.contains("gnome")
                    || desktop.contains("mate")
                    || desktop.contains("budgie")
                    || desktop.contains("cinnamon")
                {
                    return Some(Self::Gsettings);
                }

                if desktop.contains("plasma") || desktop.contains("kde") {
                    return Some(Self::Kioslaverc);
                }

                if desktop.contains("cosmic") {
                    return Some(Self::Networkmanager);
                }

                if desktop.contains("xfce") {
                    return Some(Self::Xfconf);
                }

                // Hyprland, Sway, Niri, Unknown ones -> Fallback
                None
            })
            .unwrap_or(Self::Fallback)
    }
}

impl LinuxSysproxyBackend {
    pub fn get_proxy(&self) -> Result<SysproxyInfo, SysproxyError> {
        match self {
            LinuxSysproxyBackend::Gsettings => gsettings::get_proxy(),
            LinuxSysproxyBackend::Kioslaverc => kioslaverc::get_proxy(),
            LinuxSysproxyBackend::Networkmanager => network_manager::get_proxy(),
            LinuxSysproxyBackend::Xfconf => xfconf::get_proxy(),
            LinuxSysproxyBackend::Fallback => fallback::get_proxy(),
        }
    }

    pub fn set_proxy(&self, proxy_info: &SysproxyInfo) -> Result<(), SysproxyError> {
        match self {
            LinuxSysproxyBackend::Gsettings => gsettings::set_proxy(proxy_info),
            LinuxSysproxyBackend::Kioslaverc => kioslaverc::set_proxy(proxy_info),
            LinuxSysproxyBackend::Networkmanager => network_manager::set_proxy(proxy_info),
            LinuxSysproxyBackend::Xfconf => xfconf::set_proxy(proxy_info),
            LinuxSysproxyBackend::Fallback => fallback::set_proxy(proxy_info),
        }
    }
}

fn shell_cmd<I, S>(process: &str, args: I) -> Result<String, SysproxyError>
where
    I: IntoIterator<Item = S>,
    S: AsRef<OsStr>,
{
    let output = Command::new(process).args(args).output()?;

    if !output.status.success() {
        return Err(SysproxyError::ExitCodeError(output.status.code()));
    }

    Ok(String::from_utf8(output.stdout)?)
}
