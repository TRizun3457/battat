use std::{convert::Infallible, num::ParseIntError};

use crate::sysproxy::{
    common::{ManualProxy, ManualProxyEntry, ScriptProxy, SysproxyInfo, SysproxyMode},
    error::SysproxyError,
    linux::shell_cmd,
};

trait IntoGsettingsValue {
    fn into_gsettings_value(self) -> String;
}

impl IntoGsettingsValue for u16 {
    fn into_gsettings_value(self) -> String {
        self.to_string()
    }
}

impl IntoGsettingsValue for String {
    fn into_gsettings_value(self) -> String {
        format!("'{self}'")
    }
}

impl IntoGsettingsValue for &str {
    fn into_gsettings_value(self) -> String {
        format!("'{self}'")
    }
}

impl IntoGsettingsValue for &Vec<String> {
    fn into_gsettings_value(self) -> String {
        format!(
            "[{}]",
            self.iter()
                .map(|s| format!("'{s}'"))
                .collect::<Vec<_>>()
                .join(", ")
        )
    }
}

trait FromGsettingsValue: Sized {
    type Err;

    fn from_gsettings_value(val: &str) -> Result<Self, Self::Err>;
}

impl FromGsettingsValue for u16 {
    type Err = ParseIntError;

    fn from_gsettings_value(val: &str) -> Result<Self, Self::Err> {
        val.parse()
    }
}

impl FromGsettingsValue for String {
    type Err = Infallible;

    fn from_gsettings_value(val: &str) -> Result<Self, Self::Err> {
        Ok(val.trim_matches('\'').to_owned())
    }
}

impl FromGsettingsValue for Vec<String> {
    type Err = Infallible;

    fn from_gsettings_value(val: &str) -> Result<Self, Self::Err> {
        Ok(val
            .trim_matches(['[', ']'])
            .split(',')
            .map(|s| s.trim().trim_matches('\'').to_string())
            .collect())
    }
}

fn split_full_key(full_key: &str) -> (&str, &str) {
    full_key
        .rsplit_once('.')
        .expect("gsettings key must be always valid and have at least 1 dot")
}

fn get_gsettings_value<T: FromGsettingsValue>(full_key: &str) -> Result<T, SysproxyError>
where
    SysproxyError: From<<T as FromGsettingsValue>::Err>,
{
    let (path, key) = split_full_key(full_key);

    let out = shell_cmd("gsettings", ["set", path, key])?;

    Ok(T::from_gsettings_value(out.trim_ascii())?)
}

fn set_gsettings_value(
    full_key: &str,
    value: impl IntoGsettingsValue,
) -> Result<(), SysproxyError> {
    let (path, key) = split_full_key(full_key);

    shell_cmd(
        "gsettings",
        ["set", path, key, &value.into_gsettings_value()],
    )?;

    Ok(())
}

fn get_gnome_proxy_entry(proto: &str) -> Result<ManualProxyEntry, SysproxyError> {
    let host: String = get_gsettings_value(&format!("org.gnome.system.proxy.{proto}.host"))?;
    let port: u16 = get_gsettings_value(&format!("org.gnome.system.proxy.{proto}.port"))?;

    Ok(ManualProxyEntry {
        scheme: proto.to_owned(),
        host,
        port: Some(port),
    })
}

fn set_gnome_proxy_entry(entry: &ManualProxyEntry) -> Result<(), SysproxyError> {
    set_gsettings_value(
        &format!("org.gnome.system.proxy.{}.host", entry.scheme),
        entry.host.as_str(),
    )?;
    set_gsettings_value(
        &format!("org.gnome.system.proxy.{}.port", entry.scheme),
        entry.port.unwrap_or(0),
    )?;

    Ok(())
}

fn get_gnome_proxy_mode() -> Result<String, SysproxyError> {
    get_gsettings_value("org.gnome.system.proxy.mode")
}

fn set_gnome_proxy_mode(mode: &str) -> Result<(), SysproxyError> {
    set_gsettings_value("org.gnome.system.proxy.mode", mode)
}

fn get_gnome_autoconfig_url() -> Result<String, SysproxyError> {
    get_gsettings_value("org.gnome.system.proxy.autoconfig-url")
}

fn set_gnome_autoconfig_url(url: &str) -> Result<(), SysproxyError> {
    set_gsettings_value("org.gnome.system.proxy.autoconfig-url", url)
}

fn get_gnome_bypass() -> Result<Vec<String>, SysproxyError> {
    get_gsettings_value("org.gnome.system.proxy.ignore-hosts")
}

fn set_gnome_bypass(bypass: &Vec<String>) -> Result<(), SysproxyError> {
    set_gsettings_value("org.gnome.system.proxy.ignore-hosts", bypass)
}

fn get_gnome_manual_proxy() -> Result<ManualProxy, SysproxyError> {
    let socks = get_gnome_proxy_entry("socks")?;
    let http = get_gnome_proxy_entry("http")?;
    let https = get_gnome_proxy_entry("https")?;
    let ftp = get_gnome_proxy_entry("ftp")?;

    Ok(ManualProxy(vec![socks, http, ftp, https]))
}

fn set_gnome_manual_proxy(proxy: &ManualProxy) -> Result<(), SysproxyError> {
    proxy
        .0
        .iter()
        .map(set_gnome_proxy_entry)
        .collect::<Result<Vec<()>, SysproxyError>>()?;

    Ok(())
}

pub fn get_proxy() -> Result<SysproxyInfo, SysproxyError> {
    let mode = get_gnome_proxy_mode()?.to_ascii_lowercase();
    let bypass = get_gnome_bypass()?;

    match mode.as_str() {
        "none" => Ok(SysproxyInfo {
            mode: SysproxyMode::None,
            bypass,
        }),
        "auto" => {
            let autoconfig_url = get_gnome_autoconfig_url()?;
            Ok(SysproxyInfo {
                mode: SysproxyMode::Script(ScriptProxy(autoconfig_url)),
                bypass,
            })
        }
        "manual" => Ok(SysproxyInfo {
            mode: SysproxyMode::Manual(get_gnome_manual_proxy()?),
            bypass,
        }),
        mode => Err(SysproxyError::GsettingsError(format!(
            "unknown proxy mode: {mode}"
        ))),
    }
}

pub fn set_proxy(proxy: &SysproxyInfo) -> Result<(), SysproxyError> {
    set_gnome_bypass(&proxy.bypass)?;

    match &proxy.mode {
        SysproxyMode::None | SysproxyMode::Detect => set_gnome_proxy_mode("none"),
        SysproxyMode::Manual(manual_proxy) => set_gnome_manual_proxy(manual_proxy),
        SysproxyMode::Script(script_proxy) => set_gnome_autoconfig_url(&script_proxy.0),
    }
}

// TODO
#[cfg(test)]
mod tests {}
