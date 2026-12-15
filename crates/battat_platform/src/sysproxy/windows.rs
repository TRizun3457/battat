use winproxy::DefaultConnectionSettings;

use crate::sysproxy::{
    common::{ManualProxy, ManualProxyEntry, ScriptProxy, SysproxyInfo, SysproxyMode},
    error::SysproxyError,
};

pub fn get_proxy() -> Result<SysproxyInfo, SysproxyError> {
    let settings = DefaultConnectionSettings::from_registry()?;

    let bypass = settings.bypass_list.clone();

    if settings.is_auto_detect_enabled() {
        Ok(SysproxyInfo {
            mode: SysproxyMode::Detect,
            bypass,
        })
    } else if settings.is_script_enabled() {
        Ok(extract_script_proxy(&settings))
    } else if settings.is_proxy_enabled() {
        extract_manual_proxy(&settings)
    } else {
        Ok(SysproxyInfo {
            mode: SysproxyMode::None,
            bypass,
        })
    }
}

fn extract_script_proxy(settings: &DefaultConnectionSettings) -> SysproxyInfo {
    SysproxyInfo {
        mode: SysproxyMode::Script(ScriptProxy(settings.script_address.clone())),
        bypass: settings.bypass_list.clone(),
    }
}

fn extract_manual_proxy(
    settings: &DefaultConnectionSettings,
) -> Result<SysproxyInfo, SysproxyError> {
    let bypass = settings.bypass_list.clone();

    if settings.proxy_address.is_empty() {
        Ok(SysproxyInfo {
            mode: SysproxyMode::Manual(ManualProxy::default()),
            bypass,
        })
    } else {
        Ok(SysproxyInfo {
            mode: SysproxyMode::Manual(manual_proxy_from_str(&settings.proxy_address)?),
            bypass,
        })
    }
}

pub fn set_proxy(proxy_info: SysproxyInfo) -> Result<(), SysproxyError> {
    let mut settings = DefaultConnectionSettings::from_registry()?;

    settings.bypass_list = proxy_info.bypass;

    match proxy_info.mode {
        SysproxyMode::None => set_none_proxy(&mut settings),
        SysproxyMode::Detect => set_detect_proxy(&mut settings),
        SysproxyMode::Manual(proxy) => set_manual_proxy(&mut settings, &proxy),
        SysproxyMode::Script(proxy) => set_script_proxy(&mut settings, proxy),
    }

    settings.version += 1;
    settings.write_registry()?;

    Ok(())
}

pub fn set_none_proxy(settings: &mut DefaultConnectionSettings) {
    settings.disable_auto_detect();
    settings.disable_proxy();
    settings.disable_script();
}

pub fn set_detect_proxy(settings: &mut DefaultConnectionSettings) {
    settings.enable_proxy();
    settings.disable_script();
    settings.enable_auto_detect();
}

pub fn set_script_proxy(settings: &mut DefaultConnectionSettings, proxy: ScriptProxy) {
    settings.enable_proxy();
    settings.disable_auto_detect();
    settings.enable_script();

    settings.script_address = proxy.0;
}

// TODO: proper IPv6 generation (?)
fn manual_proxy_entry_to_string(p: &ManualProxyEntry) -> String {
    match p.port {
        Some(port) => format!("{}={}:{}", p.scheme, p.host, port),
        None => format!("{}={}", p.scheme, p.host),
    }
}

fn manual_proxy_to_string(proxy: &ManualProxy) -> String {
    let proxy_list = &proxy.0;

    proxy_list
        .iter()
        .map(manual_proxy_entry_to_string)
        .collect::<Vec<String>>()
        .join(";")
}

fn manual_proxy_entry_from_str(entry: &str) -> Result<ManualProxyEntry, SysproxyError> {
    if let Some((proto, addr)) = entry.split_once('=') {
        manual_proxy_entry_from_split_proto_addr(proto, addr)
    } else {
        manual_proxy_entry_from_split_proto_addr("http", entry)
    }
}

// TODO: proper IPv6 extraction
fn manual_proxy_entry_from_split_proto_addr(
    proto: &str,
    addr: &str,
) -> Result<ManualProxyEntry, SysproxyError> {
    if let Some((host, port)) = addr.rsplit_once(':') {
        Ok(ManualProxyEntry {
            scheme: proto.to_owned(),
            host: host.to_owned(),
            port: Some(port.parse()?),
        })
    } else {
        Ok(ManualProxyEntry {
            scheme: proto.to_owned(),
            host: addr.to_owned(),
            port: None,
        })
    }
}

fn manual_proxy_from_str(proxy_str: &str) -> Result<ManualProxy, SysproxyError> {
    Ok(ManualProxy(
        proxy_str
            .split(';')
            .map(manual_proxy_entry_from_str)
            .collect::<Result<Vec<ManualProxyEntry>, SysproxyError>>()?,
    ))
}

pub fn set_manual_proxy(settings: &mut DefaultConnectionSettings, proxy: &ManualProxy) {
    settings.enable_proxy();
    settings.disable_auto_detect();
    settings.disable_script();

    settings.proxy_address = manual_proxy_to_string(proxy);
}

#[cfg(test)]
mod tests {
    use crate::sysproxy::{
        common::{ManualProxy, ManualProxyEntry},
        windows::manual_proxy_from_str,
    };

    #[test]
    fn test_manual_proxy_from_str_host() {
        assert_eq!(
            manual_proxy_from_str("127.0.0.1").unwrap(),
            ManualProxy(vec![ManualProxyEntry {
                scheme: "http".to_string(),
                host: "127.0.0.1".to_string(),
                port: None,
            }])
        );
    }

    #[test]
    fn test_manual_proxy_from_str_host_port() {
        assert_eq!(
            manual_proxy_from_str("127.0.0.1:1080").unwrap(),
            ManualProxy(vec![ManualProxyEntry {
                scheme: "http".to_string(),
                host: "127.0.0.1".to_string(),
                port: Some(1080),
            }])
        );
    }

    #[test]
    fn test_manual_proxy_from_str_host_port_scheme() {
        assert_eq!(
            manual_proxy_from_str("socks=127.0.0.1:1080").unwrap(),
            ManualProxy(vec![ManualProxyEntry {
                scheme: "socks".to_string(),
                host: "127.0.0.1".to_string(),
                port: Some(1080),
            }])
        );
    }

    #[test]
    fn test_manual_proxy_from_str_host_scheme() {
        assert_eq!(
            manual_proxy_from_str("socks=127.0.0.1").unwrap(),
            ManualProxy(vec![ManualProxyEntry {
                scheme: "socks".to_string(),
                host: "127.0.0.1".to_string(),
                port: None,
            }])
        );
    }

    #[test]
    fn test_manual_proxy_from_str_mixed() {
        assert_eq!(
            manual_proxy_from_str("127.0.0.1;socks=192.168.0.104:1080;ftp=192.168.0.102").unwrap(),
            ManualProxy(vec![
                ManualProxyEntry {
                    scheme: "http".to_string(),
                    host: "127.0.0.1".to_string(),
                    port: None,
                },
                ManualProxyEntry {
                    scheme: "socks".to_string(),
                    host: "192.168.0.104".to_string(),
                    port: Some(1080),
                },
                ManualProxyEntry {
                    scheme: "ftp".to_string(),
                    host: "192.168.0.102".to_string(),
                    port: None,
                }
            ])
        );
    }
}
