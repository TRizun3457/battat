use crate::config::sockopt::SockoptObject;

#[derive(Debug, Clone, Copy, Default, serde::Serialize, serde::Deserialize, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub enum SecurityType {
    #[default]
    None,
    Reality,
    Tls,
}

#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct RealityObject {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub show: Option<bool>,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target: Option<String>,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub xver: Option<u16>,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub server_names: Option<Vec<String>>,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub private_key: Option<String>,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min_client_ver: Option<String>,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_client_ver: Option<String>,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_time_diff: Option<u64>,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub short_ids: Option<String>,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mldsa65_seed: Option<String>,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit_fallback_upload: Option<FallbackLimit>,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit_fallback_download: Option<FallbackLimit>,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub server_name: Option<String>,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fingerprint: Option<String>,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub password: Option<String>,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub short_id: Option<String>,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mldsa65_verify: Option<String>,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub spider_x: Option<String>,
}

#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct FallbackLimit {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub after_bytes: Option<u64>,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bytes_per_sec: Option<u64>,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub burst_bytes_per_sec: Option<u64>,
}

#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct TlsObject {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub server_name: Option<String>,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub verify_peer_cert_by_name: Option<String>,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reject_unknown_sni: Option<bool>,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub allow_insecure: Option<bool>,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub alpn: Option<Vec<String>>,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min_version: Option<String>,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_version: Option<String>,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cipher_suites: Option<String>,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub certificates: Option<Vec<CertificateObject>>,

    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        rename = "useSystemCA"
    )]
    pub use_system_ca: Option<bool>,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub disable_system_root: Option<bool>,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub enable_system_resumption: Option<bool>,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fingerprint: Option<String>,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pinned_peer_cert_sha256: Option<String>,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub curve_preferences: Option<Vec<String>>,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub master_key_log: Option<String>,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ech_server_keys: Option<String>,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ech_config_list: Option<String>,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ech_sockopt: Option<SockoptObject>,
}

#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct CertificateObject {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ocsp_stapling: Option<u32>,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub one_time_loading: Option<bool>,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub usage: Option<CertificateUsage>,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub build_chain: Option<bool>,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub certificate_file: Option<String>,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key_file: Option<String>,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub certificate: Option<Vec<String>>,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key: Option<Vec<String>>,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub enum CertificateUsage {
    Encipherment,
    Verify,
    Issue,
}
