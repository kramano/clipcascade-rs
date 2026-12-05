//! The CCB1 relay envelope, not the encrypted/inner clipboard format.
//!
//! Parsing examines only the bounded UTF-8 JSON header. The caller retains and
//! forwards the original STOMP body unchanged, including the opaque payload.
//! The enclosing STOMP decoder independently enforces the transport byte limit.
use std::{collections::BTreeMap, fmt};

use serde::{
    Deserialize, Deserializer,
    de::{MapAccess, Visitor},
};
use serde_json::value::RawValue;

const PREFIX_BYTES: usize = 8;
const MAX_HEADER_BYTES: usize = 65_536;
const MAX_CONTENT_SIZE: u64 = (1 << 53) - 1;

#[derive(Clone, Copy, Debug, Eq, PartialEq, thiserror::Error)]
#[error("{0}")]
pub struct Error(&'static str);

struct Fields<'a>(BTreeMap<String, &'a RawValue>);

impl<'de> Deserialize<'de> for Fields<'de> {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct FieldsVisitor;

        impl<'de> Visitor<'de> for FieldsVisitor {
            type Value = Fields<'de>;

            fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                formatter.write_str("a JSON object")
            }

            fn visit_map<M: MapAccess<'de>>(self, mut map: M) -> Result<Self::Value, M::Error> {
                let mut fields = BTreeMap::new();
                while let Some((key, value)) = map.next_entry::<&RawValue, &RawValue>()? {
                    // RawValue validates JSON syntax and UTF-8 for every key and
                    // value. JSON permits escaped lone surrogates in unknown
                    // names; those cannot equal any recognized ASCII field.
                    // Original bytes, including these extra fields, are relayed.
                    if let Ok(key) = serde_json::from_str::<String>(key.get()) {
                        fields.insert(key, value);
                    }
                }
                Ok(Fields(fields))
            }
        }

        deserializer.deserialize_map(FieldsVisitor)
    }
}

/// Validate the outer envelope and extract the advertised original-content size.
///
/// This is an untrusted routing hint, not the payload length or a claim that the
/// encrypted content is valid. No payload allocation, transcoding or decryption
/// occurs. An empty payload is valid for the relay.
pub fn decode(body: &[u8]) -> Result<u64, Error> {
    let (header, _) = split(body)?;
    // RawValue preserves integral-vs-floating number syntax and prevents client
    // objects from impersonating serde_json's arbitrary-precision Number token.
    // Maps also match Jackson's last-value semantics for duplicate JSON keys.
    let Fields(header): Fields<'_> =
        serde_json::from_slice(header).map_err(|_| Error("Invalid CCB1 JSON header"))?;
    let kind = header
        .get("type")
        .and_then(|value| serde_json::from_str::<String>(value.get()).ok());
    if !matches!(kind.as_deref(), Some("text" | "image" | "files"))
        || !matches!(
            header.get("encrypted").map(|value| value.get()),
            Some("true" | "false")
        )
    {
        return Err(Error("Invalid CCB1 envelope"));
    }
    let Fields(metadata): Fields<'_> = header
        .get("metadata")
        .and_then(|value| serde_json::from_str(value.get()).ok())
        .ok_or(Error("Invalid CCB1 metadata"))?;
    if metadata
        .get("isFragmented")
        .is_some_and(|value| fragmented(value))
    {
        return Err(Error("Fragmented CCB1 relay envelope"));
    }
    metadata
        .get("contentSizeBytes")
        .and_then(|value| content_size(value))
        .ok_or(Error("Invalid CCB1 content size"))
}

fn split(body: &[u8]) -> Result<(&[u8], &[u8]), Error> {
    if body.len() < PREFIX_BYTES || &body[..4] != b"CCB1" {
        return Err(Error("Invalid CCB1 prefix"));
    }
    let length = u32::from_be_bytes([body[4], body[5], body[6], body[7]]);
    // Convert only after the 64 KiB check: no cast can truncate the length on a
    // supported target. Subtraction uses the prefix bound established above;
    // addition happens only once it is known to fit in this actual input.
    if length > MAX_HEADER_BYTES as u32 || length as usize > body.len() - PREFIX_BYTES {
        return Err(Error("Invalid CCB1 header length"));
    }
    let end = PREFIX_BYTES + length as usize;
    Ok((&body[PREFIX_BYTES..end], &body[end..]))
}

fn content_size(value: &RawValue) -> Option<u64> {
    let raw = value.get();
    // Jackson's integral -0 is zero; 0.0 and 0e0 remain floating-point nodes.
    if raw == "-0" {
        return Some(0);
    }
    if !raw.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    raw.parse().ok().filter(|size| *size <= MAX_CONTENT_SIZE)
}

// Match the pinned Java relay's JsonNode.asBoolean(false) for this legacy
// metadata field: true, nonzero integers and a trimmed string "true" are true.
// Floating numbers, arrays, objects, null and other strings use false.
fn fragmented(value: &RawValue) -> bool {
    let raw = value.get();
    if raw == "true" {
        return true;
    }
    let digits = raw.strip_prefix('-').unwrap_or(raw);
    if !digits.is_empty() && digits.bytes().all(|byte| byte.is_ascii_digit()) {
        return digits.bytes().any(|byte| byte != b'0');
    }
    raw.starts_with('"')
        && serde_json::from_str::<String>(raw)
            .is_ok_and(|value| value.trim_matches(|character| character <= '\u{20}') == "true")
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    // Independent fixture builder. The relay deliberately has no CCB1 encoder:
    // accepted envelopes are forwarded as the original bytes, not reserialized.
    fn frame(header: &[u8], payload: &[u8]) -> Vec<u8> {
        let mut result = b"CCB1".to_vec();
        result.extend_from_slice(&u32::try_from(header.len()).unwrap().to_be_bytes());
        result.extend_from_slice(header);
        result.extend_from_slice(payload);
        result
    }

    fn sized(size: &str) -> Vec<u8> {
        frame(
            format!(
                r#"{{"type":"text","encrypted":false,"metadata":{{"contentSizeBytes":{size}}}}}"#
            )
            .as_bytes(),
            b"\x00\xff\x80\x00",
        )
    }

    #[test]
    fn independent_official_client_vector_and_opaque_payload() {
        // Desktop binary_protocol.encode_frame(bytes([0,255,128,0]), "files",
        // {"contentSizeBytes":4}, True), pinned source 2f027d88. Header is 67
        // ASCII bytes; neither this constant nor its expected result uses frame().
        let body = b"CCB1\x00\x00\x00\x43{\"type\":\"files\",\"metadata\":{\"contentSizeBytes\":4},\"encrypted\":true}\x00\xff\x80\x00";
        assert_eq!(decode(body), Ok(4));
        assert_eq!(split(body).unwrap().1, &[0, 255, 128, 0]);
        for kind in ["text", "image", "files"] {
            for encrypted in [false, true] {
                let body = frame(
                    format!(r#"{{"type":"{kind}","encrypted":{encrypted},"metadata":{{"contentSizeBytes":0}}}}"#)
                        .as_bytes(),
                    b"",
                );
                assert_eq!(decode(&body), Ok(0));
                assert!(split(&body).unwrap().1.is_empty());
            }
        }
    }

    #[test]
    fn byte_lengths_and_exact_header_boundary() {
        let header = r#"{"type":"text","encrypted":false,"metadata":{"contentSizeBytes":9007199254740991,"note":"🦀\u0000"}}"#;
        let body = frame(header.as_bytes(), b"\0\xffopaque");
        assert_eq!(decode(&body), Ok(MAX_CONTENT_SIZE));
        assert_eq!(
            split(&body).unwrap(),
            (header.as_bytes(), &b"\0\xffopaque"[..])
        );
        let mut bounded = header.as_bytes().to_vec();
        bounded.resize(MAX_HEADER_BYTES, b' ');
        assert_eq!(decode(&frame(&bounded, b"")), Ok(MAX_CONTENT_SIZE));
        bounded.push(b' ');
        assert!(decode(&frame(&bounded, b"")).is_err());
    }

    #[test]
    fn invalid_prefix_lengths_and_json_fail_safely() {
        for body in [
            &b""[..],
            b"CCB1",
            b"CCB1\0\0\0",
            b"CCB2\0\0\0\0",
            b"CCB1\xff\xff\xff\xff",
            b"CCB1\x80\0\0\0",
            b"CCB1\0\x01\0\x01",
            b"CCB1\0\0\0\x01",
            b"CCB1\0\0\0\0",
        ] {
            assert!(decode(body).is_err(), "{body:?}");
        }
        for header in [
            &b"null"[..],
            b"true",
            b"[]",
            b"1",
            b"{}",
            b"\xff",
            b"{\"type\":\"text\0\"}",
            b"{}{}",
        ] {
            assert!(decode(&frame(header, b"anything")).is_err(), "{header:?}");
        }
        let mut body = sized("0");
        let impossible_length = u32::try_from(body.len()).unwrap();
        body[4..8].copy_from_slice(&impossible_length.to_be_bytes());
        assert!(decode(&body).is_err());
    }

    #[test]
    fn required_envelope_fields_are_typed() {
        let valid = r#"{"type":"text","encrypted":false,"metadata":{"contentSizeBytes":0}}"#;
        for (field, replacement) in [
            (r#""text""#, "null"),
            (r#""text""#, r#""unknown""#),
            (r#""text""#, "1"),
            ("false", r#""false""#),
            ("false", "0"),
            ("false", "null"),
            (r#"{"contentSizeBytes":0}"#, "[]"),
            (r#"{"contentSizeBytes":0}"#, "null"),
            (r#"{"contentSizeBytes":0}"#, "{}"),
        ] {
            assert!(decode(&frame(valid.replace(field, replacement).as_bytes(), b"")).is_err());
        }
    }

    #[test]
    fn content_size_is_integral_original_size_not_wire_length() {
        for (size, expected) in [
            ("0", Some(0)),
            ("-0", Some(0)),
            ("4", Some(4)),
            ("9007199254740991", Some(MAX_CONTENT_SIZE)),
            ("9007199254740992", None),
            ("18446744073709551615", None),
            ("18446744073709551616", None),
            ("-1", None),
            ("4.0", None),
            ("4e0", None),
            (r#""4""#, None),
            ("true", None),
            ("null", None),
            (r#"{"$serde_json::private::Number":"4"}"#, None),
        ] {
            assert_eq!(decode(&sized(size)).ok(), expected, "{size}");
        }
    }

    #[test]
    fn fragment_rejection_matches_pinned_jackson() {
        for (value, rejected) in [
            ("true", true),
            ("false", false),
            ("0", false),
            ("-0", false),
            ("1", true),
            ("-1", true),
            ("1000000000000000000000000000000000000000", true),
            ("1.0", false),
            ("1e0", false),
            (r#""true""#, true),
            (r#"" \u0000true\t ""#, true),
            (r#""TRUE""#, false),
            (r#""\u00a0true\u00a0""#, false),
            ("null", false),
            ("[]", false),
            ("{}", false),
        ] {
            let header = format!(
                r#"{{"type":"text","encrypted":false,"metadata":{{"contentSizeBytes":0,"isFragmented":{value}}}}}"#
            );
            assert_eq!(
                decode(&frame(header.as_bytes(), b"")).is_err(),
                rejected,
                "{value}"
            );
        }
    }

    #[test]
    fn unknown_metadata_and_duplicate_json_keys_remain_opaque() {
        let header = br#"{"type":"unknown","type":"image","encrypted":true,"encrypted":false,"metadata":{"contentSizeBytes":-1},"metadata":{"contentSizeBytes":3.0,"contentSizeBytes":3,"isFragmented":true,"isFragmented":false,"index":0,"totalFragments":1,"extra":{"$serde_json::private::Number":"5"},"huge":9999999999999999999999999999999999999999}}"#;
        let body = frame(header, b"\0\xff\x80");
        assert_eq!(decode(&body), Ok(3));
        assert_eq!(split(&body).unwrap(), (&header[..], &b"\0\xff\x80"[..]));
    }

    #[test]
    fn escaped_surrogate_keys_in_extra_fields_remain_opaque() {
        // JSON.stringify in the stock mobile codec emits these ASCII escapes.
        // Both stock decoders accept them; they are not invalid UTF-8 bytes.
        for key in [r"\ud800", r"\udc00"] {
            for metadata in [false, true] {
                let extra = format!(r#", "{key}":{{"extra":[1,true]}}"#);
                let header = if metadata {
                    format!(
                        r#"{{"type":"text","encrypted":false,"metadata":{{"contentSizeBytes":4{extra}}}}}"#
                    )
                } else {
                    format!(
                        r#"{{"type":"text","encrypted":false,"metadata":{{"contentSizeBytes":4}}{extra}}}"#
                    )
                };
                let body = frame(header.as_bytes(), b"\0\xff\x80\0");
                assert_eq!(decode(&body), Ok(4), "{header}");
                assert_eq!(
                    split(&body).unwrap(),
                    (header.as_bytes(), &b"\0\xff\x80\0"[..])
                );
            }
        }
    }

    #[test]
    fn raw_keys_keep_aliases_duplicate_semantics_and_required_field_validation() {
        let header = br#"{"type":"unknown","ty\u0070e":"image","encrypted":true,"\u0065ncrypted":false,"metadata":{},"met\u0061data":{"contentSizeBytes":-1,"contentSize\u0042ytes":3,"isFragmented":true,"is\u0046ragmented":false,"\ud800":null}}"#;
        assert_eq!(decode(&frame(header, b"\0\xff")), Ok(3));
        for (field, invalid) in [
            (r#""ty\u0070e":"image""#, r#""ty\u0070e":"unknown""#),
            (r#""\u0065ncrypted":false"#, r#""\u0065ncrypted":null"#),
            (
                r#""contentSize\u0042ytes":3"#,
                r#""contentSize\u0042ytes":3.0"#,
            ),
            (
                r#""is\u0046ragmented":false"#,
                r#""is\u0046ragmented":true"#,
            ),
        ] {
            let invalid = std::str::from_utf8(header).unwrap().replace(field, invalid);
            assert!(
                decode(&frame(invalid.as_bytes(), b"")).is_err(),
                "{invalid}"
            );
        }
    }

    #[test]
    fn raw_unknown_keys_and_values_still_require_utf8_and_valid_json() {
        for extra in [
            &b",\"\xff\":0"[..],
            b",\"unknown\":\"\xff\"",
            b",\"unknown\":{\"nested\":[\"\xff\"]}",
            br#", "\q":0"#,
            br#", "unknown": [1,]"#,
        ] {
            for metadata in [false, true] {
                let mut header =
                    br#"{"type":"text","encrypted":false,"metadata":{"contentSizeBytes":0"#
                        .to_vec();
                if !metadata {
                    header.push(b'}');
                }
                header.extend_from_slice(extra);
                header.extend_from_slice(if metadata { b"}}" } else { b"}" });
                assert!(decode(&frame(&header, b"")).is_err(), "{header:?}");
            }
        }
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(512))]

        #[test]
        fn arbitrary_bytes_and_claimed_lengths_do_not_panic(
            body in prop::collection::vec(any::<u8>(), 0..131_073),
            claimed in any::<u32>(),
        ) {
            let _ = decode(&body);
            let mut prefixed = b"CCB1".to_vec();
            prefixed.extend_from_slice(&claimed.to_be_bytes());
            prefixed.extend_from_slice(&body);
            let result = decode(&prefixed);
            if claimed > MAX_HEADER_BYTES as u32 || claimed as usize > body.len() {
                prop_assert!(result.is_err());
            }
        }

        #[test]
        fn independently_serialized_headers_and_arbitrary_payloads_preserve_bytes(
            payload in prop::collection::vec(any::<u8>(), 0..16_385),
            size in 0..=MAX_CONTENT_SIZE,
            kind in prop::sample::select(vec!["text", "image", "files"]),
            encrypted in any::<bool>(),
            note in ".{0,64}",
        ) {
            let header = serde_json::to_vec(&serde_json::json!({
                "type": kind, "encrypted": encrypted,
                "metadata": {"contentSizeBytes": size, "note": note}
            })).unwrap();
            let body = frame(&header, &payload);
            prop_assert_eq!(decode(&body), Ok(size));
            let (actual_header, actual_payload) = split(&body).unwrap();
            prop_assert_eq!(actual_header, header.as_slice());
            prop_assert_eq!(actual_payload, payload.as_slice());
            // Boundary remains the independently encoded byte count, regardless
            // of original-content declaration, Unicode, NUL or payload bytes.
            prop_assert_eq!(actual_payload.as_ptr(), body[PREFIX_BYTES + header.len()..].as_ptr());
            prop_assert_eq!(frame(actual_header, actual_payload), body);
        }
    }
}
