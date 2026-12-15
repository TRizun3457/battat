use std::{iter, str::FromStr};

use base64::{
    Engine as _,
    engine::general_purpose::{STANDARD, STANDARD_NO_PAD, URL_SAFE, URL_SAFE_NO_PAD},
};
use battat_xray::config::XrayConfig;
use percent_encoding::percent_decode_str;
use serde_json::Value;
use url::Url;

use crate::{
    error::AppError,
    storage::model::{ConnectionConfigToml, ServerToml},
};

const MAX_TITLE_CHARS: usize = 30;
const DESCRIPTION_KEY: &str = "serverDescription";

#[derive(Debug, Default)]
pub struct ImportResult {
    pub servers: Vec<ServerToml>,
    pub errors: Vec<String>,
}

/// Parses clipboard contents as one or more share URLs, a JSON config, or an
/// array of JSON configs. A JSON config may also follow URL lines.
pub fn parse_clipboard(text: &str) -> Result<ImportResult, AppError> {
    let text = text.trim();

    if text.is_empty() {
        return Err(AppError::ImportError("clipboard is empty".to_string()));
    }

    if text.starts_with('{') || text.starts_with('[') {
        return parse_json(text);
    }

    let json_offset = json_start_offset(text);

    match json_offset {
        Some(offset) => parse_urls_and_json(text, offset),
        None => parse_urls(text),
    }
}

/// Finds the start of a JSON value that follows URL lines.
fn json_start_offset(text: &str) -> Option<usize> {
    iter::once(0)
        .chain(text.match_indices('\n').map(|(offset, _)| offset + 1))
        .find(|&offset| {
            let rest = text[offset..].trim_start();

            rest.starts_with('{') || rest.starts_with('[')
        })
}

fn parse_urls_and_json(text: &str, json_offset: usize) -> Result<ImportResult, AppError> {
    let urls = text[..json_offset].trim();

    let mut result = if urls.is_empty() {
        ImportResult::default()
    } else {
        parse_urls(urls)?
    };

    let json = parse_json(&text[json_offset..])?;

    result.servers.extend(json.servers);
    result.errors.extend(json.errors);

    Ok(result)
}

fn parse_urls(text: &str) -> Result<ImportResult, AppError> {
    let mut servers = Vec::new();
    let mut errors = Vec::new();

    for line in text.lines().map(str::trim).filter(|line| !line.is_empty()) {
        match parse_url(line) {
            Ok(server) => servers.push(server),
            Err(err) => errors.push(format!("{line}: {err}")),
        }
    }

    finish(servers, errors)
}

fn parse_url(line: &str) -> Result<ServerToml, AppError> {
    let url = Url::from_str(line)?;
    let (title, description) = url_metadata(&url);

    // Validate the URL before storing it. The server model parses it again
    // when finalizing, but doing it here gives per-line import errors.
    let _ = XrayConfig::try_from(url)?;

    Ok(ServerToml {
        name: title.unwrap_or_default(),
        description,
        connection_config: ConnectionConfigToml::Url(line.to_string()),
    })
}

fn url_metadata(url: &Url) -> (Option<String>, String) {
    let Some(fragment) = url.fragment() else {
        return (None, String::new());
    };

    let (raw_title, raw_query) = fragment.split_once('?').unwrap_or((fragment, ""));
    let title = truncate_title(&percent_decode_str(raw_title).decode_utf8_lossy());

    let description = raw_query
        .split('&')
        .find_map(|pair| {
            let (key, value) = pair.split_once('=')?;

            (key == DESCRIPTION_KEY).then(|| {
                let value = percent_decode_str(value).decode_utf8_lossy();

                decode_base64(&value).unwrap_or_default()
            })
        })
        .unwrap_or_default();

    (title, description)
}

fn parse_json(text: &str) -> Result<ImportResult, AppError> {
    let value = serde_json::from_str::<Value>(text)?;

    if let Value::Array(items) = value {
        let mut servers = Vec::new();
        let mut errors = Vec::new();

        for (index, item) in items.into_iter().enumerate() {
            match server_from_json_value(item) {
                Ok(server) => servers.push(server),
                Err(err) => errors.push(format!("Item {}: {err}", index + 1)),
            }
        }

        finish(servers, errors)
    } else {
        Ok(ImportResult {
            servers: vec![server_from_json_value(value)?],
            errors: Vec::new(),
        })
    }
}

fn server_from_json_value(mut value: Value) -> Result<ServerToml, AppError> {
    let (title, description) = json_metadata(&value);

    // These fields belong to the share format, not to the Xray config.
    if let Value::Object(object) = &mut value {
        object.remove("meta");
        object.remove("remarks");
    }

    let raw = serde_json::to_string(&value)?;
    let _ = serde_json::from_value::<XrayConfig>(value)?;

    Ok(ServerToml {
        name: title.unwrap_or_default(),
        description,
        connection_config: ConnectionConfigToml::Json(raw),
    })
}

fn json_metadata(value: &Value) -> (Option<String>, String) {
    let meta = value.get("meta");

    let title = meta
        .and_then(|meta| {
            meta.get("title")
                .or_else(|| meta.get("name"))
                .or_else(|| meta.get("serverName"))
                .or_else(|| meta.get("remarks"))
        })
        .and_then(Value::as_str)
        .or_else(|| value.get("remarks").and_then(Value::as_str))
        .and_then(truncate_title);

    let description = meta
        .and_then(|meta| meta.get(DESCRIPTION_KEY))
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();

    (title, description)
}

fn truncate_title(title: &str) -> Option<String> {
    let title: String = title.trim().chars().take(MAX_TITLE_CHARS).collect();

    (!title.is_empty()).then_some(title)
}

fn decode_base64(value: &str) -> Option<String> {
    [&STANDARD, &STANDARD_NO_PAD, &URL_SAFE, &URL_SAFE_NO_PAD]
        .into_iter()
        .find_map(|engine| {
            engine
                .decode(value)
                .ok()
                .and_then(|bytes| String::from_utf8(bytes).ok())
        })
}

fn finish(servers: Vec<ServerToml>, errors: Vec<String>) -> Result<ImportResult, AppError> {
    if servers.is_empty() {
        return Err(AppError::ImportError(if errors.is_empty() {
            "no server configs found".to_string()
        } else {
            errors.join("\n")
        }));
    }

    Ok(ImportResult { servers, errors })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::storage::model::PersistentDataInternal;

    const VLESS_URL: &str = "vless://13c4ff11-596e-4d91-a7fb-1e6434a7f7cd@127.0.0.1:42?encryption=none&security=reality&sni=nice.web.site&fp=chrome&pbk=7CH17F-QOB0_IFcw_F26qt-ecEO83trMVENvx6ZLEQc&sid=67b6986dfa8be2c4&type=tcp";

    #[test]
    fn parses_url_title_and_description() {
        let description = STANDARD.encode("Nice server");
        let text = format!("{VLESS_URL}#MyServer?{DESCRIPTION_KEY}={description}");

        let result = parse_clipboard(&text).expect("url should be imported");
        let server = &result.servers[0];

        assert_eq!(server.name, "MyServer");
        assert_eq!(server.description, "Nice server");
    }

    #[test]
    fn url_without_metadata_has_empty_name_and_description() {
        let result = parse_clipboard(VLESS_URL).expect("url should be imported");
        let server = &result.servers[0];

        assert_eq!(server.name, "");
        assert_eq!(server.description, "");
    }

    #[test]
    fn url_title_is_truncated_to_thirty_chars() {
        let title = "a".repeat(40);
        let text = format!("{VLESS_URL}#{title}");

        let result = parse_clipboard(&text).expect("url should be imported");
        let server = &result.servers[0];

        assert_eq!(server.name.chars().count(), MAX_TITLE_CHARS);
        assert_eq!(server.name, "a".repeat(MAX_TITLE_CHARS));
    }

    #[test]
    fn invalid_base64_description_is_ignored() {
        let text = format!("{VLESS_URL}#Title?{DESCRIPTION_KEY}=not-base64");

        let result = parse_clipboard(&text).expect("url should be imported");

        assert_eq!(result.servers[0].name, "Title");
        assert_eq!(result.servers[0].description, "");
    }

    #[test]
    fn parses_multiple_urls() {
        let text = format!("{VLESS_URL}#First\n{VLESS_URL}#Second");

        let result = parse_clipboard(&text).expect("urls should be imported");

        assert_eq!(result.servers.len(), 2);
        assert_eq!(result.servers[0].name, "First");
        assert_eq!(result.servers[1].name, "Second");
    }

    #[test]
    fn parses_urls_followed_by_json() {
        let url = Url::from_str(VLESS_URL).expect("test url should parse");
        let json =
            serde_json::to_string(&XrayConfig::try_from(url).expect("test url should convert"))
                .expect("config should serialize");
        let text = format!("{VLESS_URL}#FromUrl\n{json}");

        let result = parse_clipboard(&text).expect("mixed content should be imported");

        assert_eq!(result.servers.len(), 2);
        assert_eq!(result.servers[0].name, "FromUrl");
        assert_eq!(result.servers[1].name, "");
    }

    #[test]
    fn json_uses_meta_description_and_title() {
        let url = Url::from_str(VLESS_URL).expect("test url should parse");
        let mut value =
            serde_json::to_value(XrayConfig::try_from(url).expect("test url should convert"))
                .expect("config should serialize");

        value["meta"] = serde_json::json!({
            "title": "JSON Server",
            "serverDescription": "From JSON"
        });
        value["remarks"] = serde_json::json!("Top-level remarks");

        let result =
            parse_clipboard(&serde_json::to_string(&value).expect("json should serialize"))
                .expect("json should be imported");
        let server = &result.servers[0];

        assert_eq!(server.name, "JSON Server");
        assert_eq!(server.description, "From JSON");

        let ConnectionConfigToml::Json(raw) = &server.connection_config else {
            panic!("expected JSON connection config");
        };

        let saved = serde_json::from_str::<Value>(raw).expect("saved config should be valid JSON");

        assert!(saved.get("meta").is_none());
        assert!(saved.get("remarks").is_none());
    }

    #[test]
    fn json_uses_top_level_remarks_as_title() {
        let url = Url::from_str(VLESS_URL).expect("test url should parse");
        let mut value =
            serde_json::to_value(XrayConfig::try_from(url).expect("test url should convert"))
                .expect("config should serialize");

        value["remarks"] = serde_json::json!("Remarks title");

        let result =
            parse_clipboard(&serde_json::to_string(&value).expect("json should serialize"))
                .expect("json should be imported");

        assert_eq!(result.servers[0].name, "Remarks title");
    }

    #[test]
    fn import_server_falls_back_to_uppercase_protocol() {
        let result = parse_clipboard(VLESS_URL).expect("url should be imported");
        let mut data = PersistentDataInternal::default();

        assert!(
            data.import_server(result.servers.into_iter().next().unwrap())
                .expect("server should import")
        );
        assert_eq!(data.servers[0].name, "VLESS");
        assert_eq!(data.servers[0].description, "");
    }

    #[test]
    fn duplicate_server_is_not_imported_twice() {
        let result = parse_clipboard(VLESS_URL).expect("url should be imported");
        let server = result.servers.into_iter().next().unwrap();
        let mut data = PersistentDataInternal::default();

        assert!(data.import_server(server.clone()).expect("first import"));
        assert!(!data.import_server(server).expect("second import"));
        assert_eq!(data.servers.len(), 1);
    }
}
