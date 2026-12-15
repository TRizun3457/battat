#[derive(Debug, Clone, serde::Serialize, serde::Deserialize, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub enum InboundProtocol {
    Tunnel,
    DokodemoDoor,
    Http,
    Shadowsocks,
    Mixed,
    Socks,
    Vless,
    Vmess,
    Trojan,
    Wireguard,
    Hysteria,
    Masque,
    Tun,
}

#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SocksInboundConfigurationObject {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub auth: Option<SocksAuth>,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub users: Option<Vec<UserObject>>,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub udp: Option<bool>,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ip: Option<String>,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub user_level: Option<u16>,
}

#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UserObject {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub user: Option<String>,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pass: Option<String>,
}

#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum SocksAuth {
    #[default]
    Noauth,
    Password,
}

#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HttpInboundConfigurationObject {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub users: Option<Vec<UserObject>>,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub allow_transparent: Option<bool>,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub user_level: Option<u16>,
}
