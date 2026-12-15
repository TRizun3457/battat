pub mod app {
    pub mod commander {
        tonic::include_proto!("xray.app.commander");
    }
    pub mod dispatcher {
        tonic::include_proto!("xray.app.dispatcher");
    }
    pub mod dns {
        tonic::include_proto!("xray.app.dns");
        pub mod fakedns {
            tonic::include_proto!("xray.app.dns.fakedns");
        }
    }
    pub mod geodata {
        tonic::include_proto!("xray.app.geodata");
    }
    pub mod log {
        tonic::include_proto!("xray.app.log");
        pub mod command {
            tonic::include_proto!("xray.app.log.command");
        }
    }
    pub mod metrics {
        tonic::include_proto!("xray.app.metrics");
    }
    pub mod observatory {
        tonic::include_proto!("xray.core.app.observatory");
        pub mod burst {
            tonic::include_proto!("xray.core.app.observatory.burst");
        }
        pub mod command {
            tonic::include_proto!("xray.core.app.observatory.command");
        }
    }
    pub mod policy {
        tonic::include_proto!("xray.app.policy");
    }
    pub mod proxyman {
        tonic::include_proto!("xray.app.proxyman");
        pub mod command {
            tonic::include_proto!("xray.app.proxyman.command");
        }
    }
    pub mod reverse {
        tonic::include_proto!("xray.app.reverse");
    }
    pub mod router {
        tonic::include_proto!("xray.app.router");
        pub mod command {
            tonic::include_proto!("xray.app.router.command");
        }
    }
    pub mod stats {
        tonic::include_proto!("xray.app.stats");
        pub mod command {
            tonic::include_proto!("xray.app.stats.command");
        }
    }
}

pub mod common {
    pub mod geodata {
        tonic::include_proto!("xray.common.geodata");
    }
    pub mod log {
        tonic::include_proto!("xray.common.log");
    }
    pub mod net {
        tonic::include_proto!("xray.common.net");
    }
    pub mod protocol {
        tonic::include_proto!("xray.common.protocol");
    }
    pub mod serial {
        tonic::include_proto!("xray.common.serial");
    }
}

pub mod core {
    tonic::include_proto!("xray.core");
}

pub mod proxy {
    pub mod blackhole {
        tonic::include_proto!("xray.proxy.blackhole");
    }
    pub mod dns {
        tonic::include_proto!("xray.proxy.dns");
    }
    pub mod dokodemo {
        tonic::include_proto!("xray.proxy.dokodemo");
    }
    pub mod freedom {
        tonic::include_proto!("xray.proxy.freedom");
    }
    pub mod http {
        tonic::include_proto!("xray.proxy.http");
    }
    pub mod hysteria {
        tonic::include_proto!("xray.proxy.hysteria");
        pub mod account {
            tonic::include_proto!("xray.proxy.hysteria.account");
        }
    }
    pub mod loopback {
        tonic::include_proto!("xray.proxy.loopback");
    }
    pub mod masque {
        tonic::include_proto!("xray.proxy.masque");
    }
    pub mod shadowsocks {
        tonic::include_proto!("xray.proxy.shadowsocks");
    }
    pub mod shadowsocks_2022 {
        tonic::include_proto!("xray.proxy.shadowsocks_2022");
    }
    pub mod socks {
        tonic::include_proto!("xray.proxy.socks");
    }
    pub mod trojan {
        tonic::include_proto!("xray.proxy.trojan");
    }
    pub mod tun {
        tonic::include_proto!("xray.proxy.tun");
    }
    pub mod vless {
        pub mod encoding {
            tonic::include_proto!("xray.proxy.vless.encoding");
        }
        pub mod inbound {
            tonic::include_proto!("xray.proxy.vless.inbound");
        }
        pub mod outbound {
            tonic::include_proto!("xray.proxy.vless.outbound");
        }
        tonic::include_proto!("xray.proxy.vless");
    }
    pub mod vmess {
        pub mod inbound {
            tonic::include_proto!("xray.proxy.vmess.inbound");
        }
        pub mod outbound {
            tonic::include_proto!("xray.proxy.vmess.outbound");
        }
    }
    pub mod wireguard {
        tonic::include_proto!("xray.proxy.wireguard");
    }
}

pub mod transport {
    pub mod internet {
        pub mod finalmask {
            pub mod filter {
                tonic::include_proto!("xray.transport.internet.finalmask.filter");
            }
            pub mod fragment {
                tonic::include_proto!("xray.transport.internet.finalmask.fragment");
            }
            pub mod header {
                pub mod custom {
                    tonic::include_proto!("xray.transport.internet.finalmask.header.custom");
                }
            }
            pub mod mkcp {
                pub mod aes128gcm {
                    tonic::include_proto!("xray.transport.internet.finalmask.mkcp.aes128gcm");
                }
                pub mod header {
                    tonic::include_proto!("xray.transport.internet.finalmask.mkcp.header");
                }
                pub mod original {
                    tonic::include_proto!("xray.transport.internet.finalmask.mkcp.original");
                }
            }
            pub mod noise {
                tonic::include_proto!("xray.transport.internet.finalmask.noise");
            }
            pub mod realm {
                tonic::include_proto!("xray.transport.internet.finalmask.realm");
            }
            pub mod salamander {
                tonic::include_proto!("xray.transport.internet.finalmask.salamander");
            }
            pub mod sudoku {
                tonic::include_proto!("xray.transport.internet.finalmask.sudoku");
            }
            pub mod udphop {
                tonic::include_proto!("xray.transport.internet.finalmask.udphop");
            }
            pub mod xdns {
                tonic::include_proto!("xray.transport.internet.finalmask.xdns");
            }
            pub mod xicmp {
                tonic::include_proto!("xray.transport.internet.finalmask.xicmp");
            }
            pub mod xmc {
                tonic::include_proto!("xray.transport.internet.finalmask.xmc");
            }
        }
        pub mod grpc {
            pub mod encoding {
                tonic::include_proto!("xray.transport.internet.grpc.encoding");
            }
        }
        pub mod headers {
            pub mod http {
                tonic::include_proto!("xray.transport.internet.headers.http");
            }
            pub mod noop {
                tonic::include_proto!("xray.transport.internet.headers.noop");
            }
        }
        pub mod httpupgrade {
            tonic::include_proto!("xray.transport.internet.httpupgrade");
        }
        pub mod hysteria {
            tonic::include_proto!("xray.transport.internet.hysteria");
        }
        pub mod kcp {
            tonic::include_proto!("xray.transport.internet.kcp");
        }
        pub mod masque {
            tonic::include_proto!("xray.transport.internet.masque");
        }
        pub mod reality {
            tonic::include_proto!("xray.transport.internet.reality");
        }
        pub mod splithttp {
            tonic::include_proto!("xray.transport.internet.splithttp");
        }
        pub mod tcp {
            tonic::include_proto!("xray.transport.internet.tcp");
        }
        pub mod tls {
            tonic::include_proto!("xray.transport.internet.tls");
        }
        pub mod udp {
            tonic::include_proto!("xray.transport.internet.udp");
        }
        pub mod websocket {
            tonic::include_proto!("xray.transport.internet.websocket");
        }
        pub mod xdrive {
            tonic::include_proto!("xray.transport.internet.xdrive");
        }
        tonic::include_proto!("xray.transport.internet");
    }
}
