#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct FinalMaskObject {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tcp: Option<Vec<TcpMask>>,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub udp: Option<Vec<UdpMask>>,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub quic_params: Option<QuicParams>,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize, PartialEq, Eq)]
#[serde(tag = "type", content = "settings", rename_all = "kebab-case")]
pub enum TcpMask {
    HeaderCustom(HeaderCustomSettings),
    Fragment(FragmentSettings),
    Sudoku(SudokuSettings),
    Filter(FilterSettings),
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize, PartialEq, Eq)]
#[serde(tag = "type", content = "settings", rename_all = "kebab-case")]
pub enum UdpMask {
    HeaderCustom(HeaderCustomSettings),
    MkcpLegacy(MkcpLegacySettings),
    Noise(NoiseSettings),
    Salamander(SalamanderSettings),
    Gecko(GeckoSettings),
    Sudoku(SudokuSettings),
    Xdns(XdnsSettings),
    Xicmp(XicmpSettings),
    Realm(RealmSettings),
    Udphop(UdphopSettings),
    Filter(FilterSettings),
}

#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct HeaderCustomSettings {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub clients: Option<Vec<Vec<HeaderPacket>>>,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub servers: Option<Vec<Vec<HeaderPacket>>>,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub errors: Option<Vec<Vec<HeaderPacket>>>,
}

#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct HeaderPacket {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub delay: Option<String>,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rand: Option<String>,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rand_range: Option<String>,

    #[serde(default, skip_serializing_if = "Option::is_none", rename = "type")]
    pub packet_type: Option<String>,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub packet: Option<serde_json::Value>,
}

#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct FragmentSettings {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub packets: Option<String>,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lengths: Option<Vec<String>>,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub delays: Option<Vec<String>>,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_split: Option<String>,
}

#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct SudokuSettings {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub password: Option<String>,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ascii: Option<String>,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub custom_table: Option<String>,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub custom_tables: Option<Vec<String>>,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub padding_min: Option<u32>,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub padding_max: Option<u32>,
}

#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct FilterSettings {
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        rename = "allowedSourceIPs"
    )]
    pub allowed_source_ips: Option<Vec<String>>,

    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        rename = "blockedSourceIPs"
    )]
    pub blocked_source_ips: Option<Vec<String>>,
}

#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct MkcpLegacySettings {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub header: Option<String>,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub value: Option<String>,
}

#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct NoiseSettings {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reset: Option<String>,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub noise: Option<HeaderPacket>,
}

#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct SalamanderSettings {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub password: Option<String>,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub packet_size: Option<String>,
}

#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct GeckoSettings {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub packet_size: Option<String>,
}

#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct XdnsSettings {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub domains: Option<Vec<XdnsDomain>>,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resolvers: Option<Vec<XdnsResolver>>,
}

#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct XdnsDomain {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub names: Option<Vec<String>>,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub len_limit: Option<u8>,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label_limit: Option<u8>,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub types: Option<u16>,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub edns0: Option<u16>,
}

#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct XdnsResolver {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub addrs: Option<Vec<String>>,
}

#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct XicmpSettings {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dgram: Option<bool>,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ips: Option<Vec<String>>,
}

#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct RealmSettings {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stun_servers: Option<Vec<String>>,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tls_config: Option<serde_json::Map<String, serde_json::Value>>,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ip_mode: Option<String>,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub port_mapping: Option<RealmPortMapping>,
}

#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct RealmPortMapping {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub enabled: Option<bool>,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timeout: Option<u16>,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lifetime: Option<u16>,
}

#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct UdphopSettings {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mode: Option<String>,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub interval: Option<String>,

    #[serde(default, skip_serializing_if = "Option::is_none", rename = "remoteIPs")]
    pub remote_ips: Option<Vec<String>>,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub remote_ports: Option<String>,
}

#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct QuicParams {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub congestion: Option<Congestion>,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bbr_profile: Option<BbrProfile>,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub debug: Option<bool>,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub brutal_up: Option<String>,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub brutal_down: Option<String>,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub udp_hop: Option<UdpHop>,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub init_stream_receive_window: Option<u32>,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_stream_receive_window: Option<u32>,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub init_connection_receive_window: Option<u32>,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_connection_receive_window: Option<u32>,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_idle_timeout: Option<u32>,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub keep_alive_period: Option<u32>,

    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        rename = "disablePathMTUDiscovery"
    )]
    pub disable_path_mtu_discovery: Option<bool>,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_incoming_streams: Option<u32>,
}

#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct UdpHop {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ports: Option<String>,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub interval: Option<u32>,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub enum Congestion {
    Reno,
    Bbr,
    Brutal,
    ForceBrutal,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub enum BbrProfile {
    Conservative,
    Standard,
    Aggressive,
}
