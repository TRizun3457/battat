use std::{str::FromStr, time::Instant};

use url::Url;

use crate::config::XrayConfig;

#[test]
fn vless_reality_url() {
    let start = Instant::now();

    let url = Url::from_str("vless://13c4ff11-596e-4d91-a7fb-1e6434a7f7cd@127.0.0.1:42?encryption=none&security=reality&sni=nice.web.site&fp=chrome&pbk=7CH17F-QOB0_IFcw_F26qt-ecEO83trMVENvx6ZLEQc&sid=67b6986dfa8be2c4&type=tcp").unwrap();

    let xray_conf = serde_json::to_string_pretty(&XrayConfig::try_from(url).unwrap()).unwrap();

    let end = Instant::now();

    eprintln!("{xray_conf}");
    eprintln!("serialized in {:?}", end - start);
}
