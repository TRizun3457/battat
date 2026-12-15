use std::{env, error::Error};

use tonic_prost_build::configure;

const PROTOS: &[&str] = &[
    "app/commander/config.proto",
    "app/dispatcher/config.proto",
    "app/dns/fakedns/fakedns.proto",
    "app/dns/config.proto",
    "app/geodata/config.proto",
    "app/log/command/config.proto",
    "app/log/config.proto",
    "app/metrics/config.proto",
    "app/observatory/burst/config.proto",
    "app/observatory/command/command.proto",
    "app/observatory/config.proto",
    "app/policy/config.proto",
    "app/proxyman/command/command.proto",
    "app/proxyman/config.proto",
    "app/reverse/config.proto",
    "app/router/command/command.proto",
    "app/router/config.proto",
    "app/stats/command/command.proto",
    "app/stats/config.proto",
    "common/geodata/geodat.proto",
    "common/log/log.proto",
    "common/net/address.proto",
    "common/net/destination.proto",
    "common/net/network.proto",
    "common/net/port.proto",
    "common/protocol/headers.proto",
    "common/protocol/server_spec.proto",
    "common/protocol/user.proto",
    "common/serial/typed_message.proto",
    "core/config.proto",
    "proxy/blackhole/config.proto",
    "proxy/dns/config.proto",
    "proxy/dokodemo/config.proto",
    "proxy/freedom/config.proto",
    "proxy/http/config.proto",
    "proxy/hysteria/account/config.proto",
    "proxy/hysteria/config.proto",
    "proxy/loopback/config.proto",
    "proxy/masque/config.proto",
    "proxy/shadowsocks/config.proto",
    "proxy/shadowsocks_2022/config.proto",
    "proxy/socks/config.proto",
    "proxy/trojan/config.proto",
    "proxy/tun/config.proto",
    "proxy/vless/encoding/addons.proto",
    "proxy/vless/inbound/config.proto",
    "proxy/vless/outbound/config.proto",
    "proxy/vless/account.proto",
    "proxy/vmess/inbound/config.proto",
    "proxy/vmess/outbound/config.proto",
    "proxy/vmess/account.proto",
    "proxy/wireguard/config.proto",
    "transport/internet/finalmask/filter/config.proto",
    "transport/internet/finalmask/fragment/config.proto",
    "transport/internet/finalmask/header/custom/config.proto",
    "transport/internet/finalmask/mkcp/aes128gcm/config.proto",
    "transport/internet/finalmask/mkcp/header/config.proto",
    "transport/internet/finalmask/mkcp/original/config.proto",
    "transport/internet/finalmask/noise/config.proto",
    "transport/internet/finalmask/realm/config.proto",
    "transport/internet/finalmask/salamander/config.proto",
    "transport/internet/finalmask/sudoku/config.proto",
    "transport/internet/finalmask/udphop/config.proto",
    "transport/internet/finalmask/xdns/config.proto",
    "transport/internet/finalmask/xicmp/config.proto",
    "transport/internet/finalmask/xmc/config.proto",
    "transport/internet/grpc/encoding/stream.proto",
    "transport/internet/grpc/config.proto",
    "transport/internet/headers/http/config.proto",
    "transport/internet/headers/noop/config.proto",
    "transport/internet/httpupgrade/config.proto",
    "transport/internet/hysteria/config.proto",
    "transport/internet/kcp/config.proto",
    "transport/internet/masque/config.proto",
    "transport/internet/reality/config.proto",
    "transport/internet/splithttp/config.proto",
    "transport/internet/tcp/config.proto",
    "transport/internet/tls/config.proto",
    "transport/internet/udp/config.proto",
    "transport/internet/websocket/config.proto",
    "transport/internet/xdrive/config.proto",
    "transport/internet/config.proto",
];

fn main() -> Result<(), Box<dyn Error>> {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=../../proto/xray");

    if env::var_os("CARGO_FEATURE_GRPC").is_none() {
        return Ok(());
    }

    configure()
        .build_server(false)
        .build_client(true)
        .compile_protos(PROTOS, &["../../proto/xray"])?;

    Ok(())
}
