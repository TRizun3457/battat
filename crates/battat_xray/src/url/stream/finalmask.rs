use std::{borrow::Cow, collections::HashMap};

use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD as B64_URL_SAFE_NO_PAD};

use crate::{
    config::finalmask::{
        FinalMaskObject, FragmentSettings, GeckoSettings, HeaderPacket, NoiseSettings,
        SalamanderSettings, TcpMask, UdpMask,
    },
    url::error::XrayUrlError,
};

impl TryFrom<&HashMap<Cow<'_, str>, Cow<'_, str>>> for FinalMaskObject {
    type Error = XrayUrlError;

    fn try_from(value: &HashMap<Cow<'_, str>, Cow<'_, str>>) -> Result<Self, Self::Error> {
        if let Some(b64_fm) = value.get("fm") {
            return Ok(serde_json::from_slice(
                &B64_URL_SAFE_NO_PAD.decode(b64_fm.as_ref())?,
            )?);
        }

        let tcp = read_tcp_masks(value)?;
        let tcp = if tcp.is_empty() { None } else { Some(tcp) };

        let udp = read_udp_masks(value)?;
        let udp = if udp.is_empty() { None } else { Some(udp) };

        Ok(Self {
            tcp,
            udp,
            ..Default::default()
        })
    }
}

fn read_tcp_masks(
    params: &HashMap<Cow<'_, str>, Cow<'_, str>>,
) -> Result<Vec<TcpMask>, XrayUrlError> {
    let mut masks = Vec::new();

    if let Some(fragment) = params.get("fragment") {
        let mut parts = fragment.split(',');

        let length = parts.next().map(|s| vec![s.to_string()]);
        let interval = parts.next().map(|s| vec![s.to_string()]);
        let packets = parts.next().map(ToString::to_string);
        let max_split = parts.next().map(ToString::to_string);

        masks.push(TcpMask::Fragment(FragmentSettings {
            packets,
            lengths: length,
            delays: interval,
            max_split,
        }));
    } else if let Some(fragment_packets) = params.get("fragmentPackets")
        && let Some(fragment_length) = params.get("fragmentLength")
        && let Some(fragment_interval) = params.get("fragmentInterval")
    {
        masks.push(TcpMask::Fragment(FragmentSettings {
            packets: Some(serde_plain::from_str(fragment_packets)?),
            lengths: Some(vec![fragment_length.to_string()]),
            delays: Some(vec![fragment_interval.to_string()]),
            ..Default::default()
        }));
    }

    Ok(masks)
}

fn read_udp_masks(
    params: &HashMap<Cow<'_, str>, Cow<'_, str>>,
) -> Result<Vec<UdpMask>, XrayUrlError> {
    let mut masks = Vec::new();

    match params.get("obfs").map(AsRef::as_ref) {
        Some("salamander") => {
            masks.push(read_salamander(params));
        }
        Some("gecko") => {
            masks.push(UdpMask::Gecko(GeckoSettings {
                ..Default::default()
            }));
        }
        _ => {}
    }

    if let Some(noises) = params.get("noises") {
        let mut parts = noises.split(',');

        let packet_type = parts.next().map(AsRef::as_ref);
        let packet = parts.next().map(ToString::to_string);
        let delay = parts.next().map(ToString::to_string);

        match packet_type {
            Some("rand") => {
                masks.push(UdpMask::Noise(NoiseSettings {
                    noise: Some(HeaderPacket {
                        delay,
                        rand: packet,
                        packet_type: Some("rand".to_string()),
                        ..Default::default()
                    }),
                    ..Default::default()
                }));
            }
            Some("array") => {
                return Err(XrayUrlError::NotImplemented(
                    "\"array\" packet type in noises".to_string(),
                ));
            }
            Some(packet_type) => {
                masks.push(UdpMask::Noise(NoiseSettings {
                    noise: Some(HeaderPacket {
                        delay,
                        packet_type: Some(packet_type.to_string()),
                        packet: packet.map(serde_json::Value::String),
                        ..Default::default()
                    }),
                    ..Default::default()
                }));
            }
            None => {
                return Err(XrayUrlError::InvalidValue {
                    key: "noises".to_string(),
                    value: noises.to_string(),
                });
            }
        }
    }

    Ok(masks)
}

fn read_salamander(params: &HashMap<Cow<'_, str>, Cow<'_, str>>) -> UdpMask {
    let password = {
        if let Some(password) = params.get("obfs-password").map(ToString::to_string) {
            Some(password)
        } else {
            params.get("obfsPassword").map(ToString::to_string)
        }
    };

    UdpMask::Salamander(SalamanderSettings {
        password,
        ..Default::default()
    })
}
