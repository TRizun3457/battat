use crate::config::XrayConfig;

#[test]
fn imports_basic_config() {
    const CONF: &str = r#"{
          "log": {
            "logLevel": "warning"
          },
          "inbounds": [
            {
              "tag": "socks-in",
              "listen": "127.0.0.1",
              "port": 10808,
              "protocol": "socks",
              "settings": {
                "udp": true
              }
            }
          ],
          "outbounds": [
            {
              "tag": "proxy",
              "protocol": "freedom"
            }
          ]
        }"#;

    let conf: XrayConfig = serde_json::from_str(CONF).unwrap();

    assert_eq!(conf.log.unwrap().log_level.unwrap(), "warning".to_string());
    assert_eq!(
        serde_plain::to_string(
            conf.outbounds
                .unwrap()
                .first()
                .unwrap()
                .protocol
                .as_ref()
                .unwrap()
        )
        .unwrap(),
        "freedom"
    );
}
