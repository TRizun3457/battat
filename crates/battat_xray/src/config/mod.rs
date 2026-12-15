use std::{collections::HashMap, path::PathBuf};

use crate::config::{
    finalmask::FinalMaskObject,
    inbounds::InboundProtocol,
    outbounds::OutboundProtocol,
    security::{RealityObject, SecurityType, TlsObject},
    sockopt::SockoptObject,
    transport::{
        GrpcObject, HttpUpgradeObject, HysteriaObject, KcpObject, MasqueObject, RawObject,
        TransportMethod, WebSocketObject, XhttpObject,
    },
};

pub mod finalmask;
pub mod inbounds;
pub mod outbounds;
pub mod security;
pub mod sockopt;
pub mod transport;
pub mod utils;

#[cfg(test)]
mod tests;

#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct XrayConfig {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub env: Option<HashMap<String, String>>,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub log: Option<LogObject>,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub api: Option<ApiObject>,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dns: Option<serde_json::Map<String, serde_json::Value>>,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fakedns: Option<FakeDnsObject>,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub inbounds: Option<Vec<InboundObject>>,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub outbounds: Option<Vec<OutboundObject>>,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub policy: Option<PolicyObject>,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub routing: Option<RoutingObject>,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stats: Option<StatsObject>,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub metrics: Option<MetricsObject>,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub observatory: Option<ObservatoryObject>,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub burst_observatory: Option<BurstObservatoryObject>,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub geodata: Option<GeodataObject>,
}

#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct LogObject {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub access: Option<PathBuf>,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<PathBuf>,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub log_level: Option<String>,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dns_log: Option<bool>,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mask_address: Option<String>,
}

#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ApiObject {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tag: Option<String>,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub listen: Option<String>,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub services: Option<Vec<String>>,
}

#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct FakeDnsObject {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ip_pool: Option<String>,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pool_size: Option<u32>,
}

#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct InboundObject {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub listen: Option<String>,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub port: Option<InboundPort>,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub protocol: Option<InboundProtocol>,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub settings: Option<serde_json::Map<String, serde_json::Value>>,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stream_settings: Option<StreamSettingsObject>,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tag: Option<String>,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sniffing: Option<SniffingObject>,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize, PartialEq, Eq)]
#[serde(untagged)]
pub enum InboundPort {
    Number(u16),
    String(String),
}

#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct SniffingObject {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub enabled: Option<bool>,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dest_override: Option<Vec<String>>,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub metadata_only: Option<bool>,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub domains_excluded: Option<Vec<String>>,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ips_excluded: Option<Vec<String>>,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub route_only: Option<bool>,
}

#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct OutboundObject {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub send_through: Option<String>,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub protocol: Option<OutboundProtocol>,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub settings: Option<serde_json::Map<String, serde_json::Value>>,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tag: Option<String>,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stream_settings: Option<StreamSettingsObject>,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mux: Option<MuxObject>,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target_strategy: Option<DomainStrategy>,
}

#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct StreamSettingsObject {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub method: Option<TransportMethod>,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub raw_settings: Option<RawObject>,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub xhttp_settings: Option<XhttpObject>,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kcp_settings: Option<KcpObject>,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub grpc_settings: Option<GrpcObject>,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ws_settings: Option<WebSocketObject>,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub httpupgrade_settings: Option<HttpUpgradeObject>,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hysteria_settings: Option<HysteriaObject>,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub masque_settings: Option<MasqueObject>,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub security: Option<SecurityType>,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reality_settings: Option<RealityObject>,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tls_settings: Option<TlsObject>,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub finalmask: Option<FinalMaskObject>,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sockopt: Option<SockoptObject>,
}

#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct MuxObject {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub enabled: Option<bool>,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub concurrency: Option<i16>,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub xudp_concurrency: Option<u16>,

    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        rename = "xudpProxyUDP443"
    )]
    pub xudp_proxy_udp_443: Option<String>,
}

#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct PolicyObject {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub level: Option<HashMap<String, LevelPolicyObject>>,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub system: Option<SystemPolicyObject>,
}

#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct LevelPolicyObject {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub handshake: Option<u32>,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub conn_idle: Option<u32>,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub uplink_only: Option<u32>,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub downlink_only: Option<u32>,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stats_user_uplink: Option<bool>,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stats_user_downlink: Option<bool>,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stats_user_online: Option<bool>,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub buffer_size: Option<u32>,
}

#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct SystemPolicyObject {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stats_inbound_uplink: Option<bool>,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stats_inbound_downlink: Option<bool>,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stats_outbound_uplink: Option<bool>,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stats_outbound_downlink: Option<bool>,
}

#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct RoutingObject {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub domain_strategy: Option<String>,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rules: Option<Vec<RuleObject>>,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub script: Option<String>,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub balancers: Option<Vec<serde_json::Map<String, serde_json::Value>>>,
}

#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct RuleObject {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub domain: Option<Vec<String>>,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ip: Option<Vec<String>>,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub port: Option<RulePort>,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_port: Option<RulePort>,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub local_port: Option<RulePort>,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub network: Option<RuleNetwork>,

    #[serde(default, skip_serializing_if = "Option::is_none", rename = "sourceIP")]
    pub source_ip: Option<Vec<String>>,

    #[serde(default, skip_serializing_if = "Option::is_none", rename = "localIP")]
    pub local_ip: Option<Vec<String>>,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub user: Option<Vec<String>>,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub vless_route: Option<VlessRoute>,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub inbound_tag: Option<Vec<String>>,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub protocol: Option<Vec<RuleProtocol>>,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub attrs: Option<serde_json::Map<String, serde_json::Value>>,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub process: Option<Vec<String>>,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub outbound_tag: Option<String>,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub balancer_tag: Option<String>,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rule_tag: Option<String>,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub webhook: Option<WebhookObject>,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize, PartialEq, Eq)]
#[serde(untagged)]
pub enum RulePort {
    Number(u16),
    String(String),
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize, PartialEq, Eq)]
#[serde(untagged)]
pub enum VlessRoute {
    Number(u16),
    String(String),
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub enum RuleNetwork {
    Tcp,
    Udp,
    #[serde(rename = "tcp,udp")]
    TcpUdp,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub enum RuleProtocol {
    Http,
    Tls,
    Quic,
    Bittorrent,
}

#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct WebhookObject {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub deduplication: Option<u16>,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub headers: Option<HashMap<String, String>>,
}

#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct StatsObject {}

#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct MetricsObject {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tag: Option<String>,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub listen: Option<String>,
}

#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ObservatoryObject {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub subject_selector: Option<Vec<String>>,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub probe_url: Option<String>,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub probe_interval: Option<String>,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub enable_concurrency: Option<bool>,
}

#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct BurstObservatoryObject {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub subject_selector: Option<Vec<String>>,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ping_config: Option<serde_json::Map<String, serde_json::Value>>,
}

#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct GeodataObject {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cron: Option<String>,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub outbound: Option<String>,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub assets: Option<Vec<AssetObject>>,
}

#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct AssetObject {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub file: Option<String>,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize, PartialEq, Eq)]
#[serde(rename_all = "PascalCase")]
pub enum DomainStrategy {
    AsIs,
    UseIP,
    UseIPv6v4,
    UseIPv6,
    UseIPv4v6,
    UseIPv4,
    ForceIP,
    ForceIPv6v4,
    ForceIPv6,
    ForceIPv4v6,
    ForceIPv4,
}
