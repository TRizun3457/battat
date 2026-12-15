pub const LOCAL_IPS: &[&str] = &[
    "127.0.0.0/8",
    "10.0.0.0/8",
    "172.16.0.0/12",
    "192.168.0.0/16",
    "169.254.0.0/16",
    "::1/128",
    "fc00::/7",
    "fe80::/10",
];

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct BattatSettings {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub xray_path: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub geoip_path: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub geosite_path: Option<String>,
    pub http_inbound_port: Option<u16>,
    pub socks_inbound_port: Option<u16>,
    pub proxy_mode: ProxyMode,
    pub routing: RoutingSettings,
    pub theme: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub selected_server_hash: Option<String>,
}

impl Default for BattatSettings {
    fn default() -> Self {
        Self {
            socks_inbound_port: Some(10808),
            http_inbound_port: Some(10809),
            theme: "catppuccin-frappe".to_string(),
            routing: RoutingSettings::default(),
            proxy_mode: ProxyMode::default(),
            xray_path: None,
            geoip_path: None,
            geosite_path: None,
            selected_server_hash: None,
        }
    }
}

#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub enum ProxyMode {
    #[default]
    None,
    SysProxy,
    Tun,
}

#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]
pub struct RoutingEntry {
    pub ip: Vec<String>,
    pub domain: Vec<String>,
}

#[derive(Debug, Clone, Copy, Default, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum RoutingOrder {
    ProxyBlockDirect,
    ProxyDirectBlock,
    DirectProxyBlock,
    DirectBlockProxy,
    BlockProxyDirect,
    #[default]
    BlockDirectProxy,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct RoutingSettings {
    pub order: RoutingOrder,
    pub proxy: RoutingEntry,
    pub block: RoutingEntry,
    pub direct: RoutingEntry,
}

impl Default for RoutingSettings {
    fn default() -> Self {
        Self {
            order: RoutingOrder::default(),
            proxy: RoutingEntry::default(),
            block: RoutingEntry::default(),
            direct: RoutingEntry {
                ip: LOCAL_IPS.iter().map(ToString::to_string).collect(),
                domain: vec![],
            },
        }
    }
}
