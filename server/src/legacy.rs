//! Wire normalization, deliberately separate from the verified recipient policy.
use std::collections::BTreeMap;

use bytes::Bytes;
use serde::{Deserialize, Serialize};
use serde_json::value::RawValue;

const MAX_SAFE_INTEGER: u64 = (1 << 53) - 1;

#[derive(Deserialize, Serialize)]
struct Envelope {
    payload: Option<String>,
    #[serde(rename = "type")]
    kind: Option<String>,
    metadata: Option<BTreeMap<String, Box<RawValue>>>,
}

pub struct Publication {
    pub body: Bytes,
    pub content_size: Option<u64>,
}

pub fn decode(body: &[u8]) -> Result<Publication, serde_json::Error> {
    let mut envelope: Envelope = serde_json::from_slice(body)?;
    if envelope.kind.is_none() {
        envelope.kind = Some("text".into());
    }
    let content_size = envelope
        .metadata
        .as_ref()
        .and_then(|metadata| metadata.get("contentSizeBytes"))
        .and_then(|value| content_size(value));
    Ok(Publication {
        body: serde_json::to_vec(&envelope)?.into(),
        content_size,
    })
}

// Keep metadata values as raw validated JSON. serde_json's arbitrary-precision
// Value representation recognizes an internal object key as a number token;
// interpreting arbitrary client objects as Value would change their wire type.
fn content_size(value: &RawValue) -> Option<u64> {
    let raw = value.get();
    // Jackson decodes the integral JSON -0 as integer zero. Decimal/exponent
    // forms are floating-point metadata and do not activate recipient limits.
    if raw == "-0" {
        return Some(0);
    }
    if !raw.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    raw.parse::<u64>()
        .ok()
        .filter(|size| *size <= MAX_SAFE_INTEGER)
}

pub fn receive_limit(value: Option<&str>) -> Option<u64> {
    let value = value?;
    if value.is_empty() || value.len() > 16 || !value.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    value.parse::<u64>().ok().filter(|v| *v <= MAX_SAFE_INTEGER)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};

    #[test]
    fn preserves_envelope_and_defaults_only_missing_or_null_type() {
        for input in [r#"{"payload":""}"#, r#"{"payload":"","type":null}"#] {
            let decoded = decode(input.as_bytes()).unwrap();
            assert_eq!(
                serde_json::from_slice::<Value>(&decoded.body).unwrap(),
                json!({"payload":"", "type":"text", "metadata":null})
            );
        }
        let input =
            json!({"payload":"Привет 🦀\u{0}", "type":"", "metadata":{"x":[null,true,"🦀"]}});
        let decoded = decode(&serde_json::to_vec(&input).unwrap()).unwrap();
        assert_eq!(
            serde_json::from_slice::<Value>(&decoded.body).unwrap(),
            input
        );
        assert_eq!(decode(b"{}").unwrap().content_size, None);
    }

    #[test]
    fn declared_size_preserves_json_number_kind_and_safe_integer_boundary() {
        for (value, expected) in [
            ("0", Some(0)),
            ("-0", Some(0)),
            ("4", Some(4)),
            ("9007199254740991", Some(MAX_SAFE_INTEGER)),
            ("9007199254740992", None),
            ("-1", None),
            ("4.0", None),
            ("4e0", None),
            ("\"4\"", None),
            ("null", None),
            ("true", None),
            ("10000000000000000000000000000000001", None),
        ] {
            let input = format!(r#"{{"payload":"x","metadata":{{"contentSizeBytes":{value}}}}}"#);
            let decoded = decode(input.as_bytes()).unwrap();
            assert_eq!(decoded.content_size, expected, "{value}");
            let output: Value = serde_json::from_slice(&decoded.body).unwrap();
            assert_eq!(
                output["metadata"]["contentSizeBytes"],
                serde_json::from_str::<Value>(value).unwrap()
            );
        }
    }

    #[test]
    fn metadata_objects_cannot_spoof_serde_number_tokens() {
        let input = br#"{"payload":"x","metadata":{"contentSizeBytes":{"$serde_json::private::Number":"1"}}}"#;
        let decoded = decode(input).unwrap();
        assert_eq!(decoded.content_size, None);
        assert!(
            std::str::from_utf8(&decoded.body)
                .unwrap()
                .contains(r#""contentSizeBytes":{"$serde_json::private::Number":"1"}"#)
        );
        let input = br#"{"payload":"x","metadata":{"nested":[{"$serde_json::private::Number":"1"},{"$serde_json::private::RawValue":"false"}],"huge":10000000000000000000000000000000001}}"#;
        let decoded = decode(input).unwrap();
        let output = std::str::from_utf8(&decoded.body).unwrap();
        assert!(output.contains(
            r#"[{"$serde_json::private::Number":"1"},{"$serde_json::private::RawValue":"false"}]"#
        ));
        assert!(output.contains("10000000000000000000000000000000001"));
    }

    #[test]
    fn receive_limit_wire_rules() {
        for (input, expected) in [
            ("0", Some(0)),
            ("000004", Some(4)),
            ("9007199254740991", Some(MAX_SAFE_INTEGER)),
            ("9007199254740992", None),
            ("00000000000000000", None),
            ("-1", None),
            (" 4", None),
            ("4.0", None),
            ("", None),
            ("unlimited", None),
            ("４", None),
        ] {
            assert_eq!(receive_limit(Some(input)), expected, "{input}");
        }
        assert_eq!(receive_limit(None), None);
    }
}
