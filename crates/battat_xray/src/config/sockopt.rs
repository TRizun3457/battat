use crate::config::DomainStrategy;

#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct SockoptObject {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mark: Option<u32>,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tcp_max_seg: Option<u32>,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tcp_fast_open: Option<TcpFastOpen>,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tproxy: Option<Tproxy>,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub domain_strategy: Option<DomainStrategy>,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub happy_eyeballs: Option<HappyEyeballsObject>,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dialer_proxy: Option<String>,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub accept_proxy_protocol: Option<bool>,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub trusted_x_forwarded_for: Option<Vec<String>>,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tcp_keep_alive_interval: Option<i32>,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tcp_keep_alive_idle: Option<u16>,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tcp_user_timeout: Option<u32>,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tcpcongestion: Option<String>,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub interface: Option<String>,

    #[serde(default, skip_serializing_if = "Option::is_none", rename = "V6Only")]
    pub v6_only: Option<bool>,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tcp_window_clamp: Option<u32>,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tcp_mptcp: Option<bool>,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub address_port_strategy: Option<AddressPortStrategy>,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub custom_sockopt: Option<Vec<serde_json::Map<String, serde_json::Value>>>,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize, PartialEq, Eq)]
pub enum TcpFastOpen {
    Bool(bool),
    Number(u32),
}

#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub enum Tproxy {
    Redirect,
    Tproxy,

    #[default]
    Off,
}

#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize, PartialEq, Eq)]
#[serde(rename_all = "PascalCase")]
pub enum AddressPortStrategy {
    #[serde(rename = "none")]
    #[default]
    None,

    SrvPortOnly,
    SrvAddressOnly,
    SrvPortAndAddress,
    TxtPortOnly,
    TxtAddressOnly,
    TxtPortAndAddress,
}

#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct HappyEyeballsObject {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub try_delay_ms: Option<u16>,

    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        rename = "prioritizeIPv6"
    )]
    pub prioritize_ipv6: Option<bool>,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub interleave: Option<u32>,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_concurrent_try: Option<u16>,
}
