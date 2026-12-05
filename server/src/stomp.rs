//! Bounded STOMP byte framing. Application commands, auth and routing live elsewhere.
//!
//! `push` bounds the pending wire bytes. Feed large transport chunks in pieces no
//! larger than `remaining_capacity`, draining `decode_next` between pieces. A transport
//! message may contain many STOMP frames; its size is not a STOMP frame limit.
use bytes::{Buf, Bytes, BytesMut};

const MAX_HEADER_LINE: usize = 8 * 1024;
const TARGET_HEADER: &[u8] = b"x-clipcascade-recipients:";
const MAX_TARGET_LINE: usize = TARGET_HEADER.len() + 32768 + 2; // value + CRLF
const MAX_HEADERS: usize = 128;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Version {
    V10,
    V11,
    V12,
}

impl Version {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::V10 => "1.0",
            Self::V11 => "1.1",
            Self::V12 => "1.2",
        }
    }
}

/// Absence of accept-version is the STOMP 1.0 fallback. No trimming in 1.1/1.2.
pub fn negotiate(accept: Option<&str>) -> Result<Version, Error> {
    let Some(accept) = accept else {
        return Ok(Version::V10);
    };
    [Version::V12, Version::V11, Version::V10]
        .into_iter()
        .find(|version| accept.split(',').any(|offer| offer == version.as_str()))
        .ok_or(Error("no supported STOMP version"))
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Frame {
    pub command: String,
    pub headers: Vec<(String, String)>,
    pub body: Bytes,
}

impl Frame {
    /// STOMP repeated headers use the first value, including content-length.
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(key, _)| key == name)
            .map(|(_, value)| value.as_str())
    }
}

#[derive(Debug, Eq, PartialEq)]
pub enum Item {
    Frame(Frame),
    Heartbeat,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, thiserror::Error)]
#[error("{0}")]
pub struct Error(&'static str);

pub struct Decoder {
    buffer: BytesMut,
    max_frame: usize,
    version: Option<Version>,
    command: Option<String>,
    headers: Vec<(String, String)>,
    line_start: usize,
    scanned: usize,
    body_start: Option<usize>,
    content_length: Option<usize>,
    failed: bool,
}

impl Decoder {
    pub fn new(max_frame: usize) -> Self {
        Self {
            buffer: BytesMut::new(),
            max_frame,
            version: None,
            command: None,
            headers: Vec::new(),
            line_start: 0,
            scanned: 0,
            body_start: None,
            content_length: None,
            failed: false,
        }
    }

    pub fn set_version(&mut self, version: Version) {
        self.version = Some(version);
    }

    pub fn remaining_capacity(&self) -> usize {
        self.max_frame.saturating_sub(self.buffer.len())
    }

    pub fn push(&mut self, chunk: &[u8]) -> Result<(), Error> {
        if self.failed {
            return Err(Error("decoder already failed"));
        }
        if chunk.len() > self.remaining_capacity() {
            self.fail();
            return Err(Error("STOMP frame buffer limit exceeded"));
        }
        self.buffer.extend_from_slice(chunk);
        Ok(())
    }

    pub fn decode_next(&mut self) -> Result<Option<Item>, Error> {
        if self.failed {
            return Err(Error("decoder already failed"));
        }
        let result = self.decode();
        if result.is_err() {
            self.fail();
        }
        result
    }

    fn fail(&mut self) {
        self.failed = true;
        self.buffer = BytesMut::new();
        self.headers = Vec::new();
        self.command = None;
    }

    fn decode(&mut self) -> Result<Option<Item>, Error> {
        if self.command.is_none() && self.line_start == 0 {
            match self.buffer.first() {
                Some(b'\n') => {
                    self.buffer.advance(1);
                    return Ok(Some(Item::Heartbeat));
                }
                Some(b'\r') if self.buffer.get(1) == Some(&b'\n') => {
                    self.buffer.advance(2);
                    self.scanned = 0;
                    return Ok(Some(Item::Heartbeat));
                }
                _ => {}
            }
        }
        // Scan each header byte only once, even if the transport sends one byte
        // at a time. Full line validation happens after its LF arrives.
        while self.body_start.is_none() && self.scanned < self.buffer.len() {
            let byte = self.buffer[self.scanned];
            self.scanned += 1;
            if self.scanned - self.line_start > MAX_HEADER_LINE {
                // The addressed P2S contract permits a 32 KiB target list. Keep
                // the old bound for every other header, and preserve the total
                // frame bound even for this specific, fully buffered prefix.
                let targeted = self.command.is_some()
                    && self.buffer[self.line_start..self.scanned].starts_with(TARGET_HEADER);
                if !targeted || self.scanned - self.line_start > MAX_TARGET_LINE {
                    return Err(Error("STOMP header line limit exceeded"));
                }
            }
            if byte == 0 {
                return Err(Error("NUL in STOMP command or header"));
            }
            if byte != b'\n' {
                continue;
            }
            let line = &self.buffer[self.line_start..self.scanned - 1];
            // CRLF is accepted as a compatibility extension in 1.0/1.1 too;
            // escapes still follow the negotiated version.
            let line = line.strip_suffix(b"\r").unwrap_or(line);
            let line = std::str::from_utf8(line).map_err(|_| Error("non-UTF-8 STOMP header"))?;
            if self.command.is_none() {
                if !valid_command(line) {
                    return Err(Error("invalid STOMP command"));
                }
                self.command = Some(line.to_owned());
            } else if line.is_empty() {
                self.body_start = Some(self.scanned);
                // Initial header validation depends on the negotiated version:
                // STOMP uses escapes, and old versions allow literal CR inside
                // headers. CONNECT remains unescaped in every version.
                if self.version.is_none()
                    && matches!(self.command.as_deref(), Some("CONNECT" | "STOMP"))
                {
                    let version = negotiate(
                        self.headers
                            .iter()
                            .find(|(key, _)| key == "accept-version")
                            .map(|(_, value)| value.as_str()),
                    )
                    // The adapter owns negotiation and must be able to return
                    // ERROR with the supported versions for either command.
                    // Until then, unsupported offers use 1.2 header syntax.
                    .unwrap_or(Version::V12);
                    let escape = escaped(self.command.as_deref().unwrap(), version);
                    for (key, value) in &mut self.headers {
                        for part in [key, value] {
                            if part.contains(['\\', ':', '\r']) {
                                *part = decode_header(part, escape, version)?;
                            }
                        }
                    }
                }
                self.content_length = self
                    .headers
                    .iter()
                    .find(|(key, _)| key == "content-length")
                    .map(|(_, value)| parse_length(value))
                    .transpose()?;
                if let Some(length) = self.content_length {
                    let end = self
                        .scanned
                        .checked_add(length)
                        .and_then(|end| end.checked_add(1))
                        .ok_or(Error("STOMP content-length overflow"))?;
                    if end > self.max_frame {
                        return Err(Error("STOMP frame limit exceeded"));
                    }
                }
            } else {
                if self.headers.len() >= MAX_HEADERS {
                    return Err(Error("STOMP header count limit exceeded"));
                }
                let (key, value) = line
                    .split_once(':')
                    .ok_or(Error("STOMP header missing colon"))?;
                if key.is_empty() {
                    return Err(Error("empty STOMP header name"));
                }
                let pending_handshake = self.version.is_none()
                    && matches!(self.command.as_deref(), Some("CONNECT" | "STOMP"));
                let (key, value) = if pending_handshake {
                    (key.to_owned(), value.to_owned())
                } else {
                    let version = self.version.unwrap_or(Version::V12);
                    let escape = escaped(self.command.as_deref().unwrap(), version);
                    (
                        decode_header(key, escape, version)?,
                        decode_header(value, escape, version)?,
                    )
                };
                self.headers.push((key, value));
            }
            self.line_start = self.scanned;
        }
        if let Some(start) = self.body_start {
            let end = match self.content_length {
                Some(length) => {
                    let end = start + length; // checked above, before assigning length
                    if self.buffer.len() <= end {
                        return self.incomplete();
                    }
                    if self.buffer[end] != 0 {
                        return Err(Error("missing STOMP body terminator"));
                    }
                    Some(end)
                }
                None => {
                    let relative = self.buffer[self.scanned..].iter().position(|&b| b == 0);
                    let end = relative.map(|offset| self.scanned + offset);
                    self.scanned = self.buffer.len();
                    end
                }
            };
            if let Some(end) = end {
                let command = self.command.take().unwrap();
                if end > start && !allows_body(&command, self.version.unwrap_or(Version::V12)) {
                    return Err(Error("body forbidden for STOMP command"));
                }
                // Copy only the body so a small frame never retains a large
                // aggregate transport buffer through Bytes' shared allocation.
                let body = Bytes::copy_from_slice(&self.buffer[start..end]);
                let headers = std::mem::take(&mut self.headers);
                self.buffer.advance(end + 1);
                self.line_start = 0;
                self.scanned = 0;
                self.body_start = None;
                self.content_length = None;
                return Ok(Some(Item::Frame(Frame {
                    command,
                    headers,
                    body,
                })));
            }
        }
        self.incomplete()
    }

    fn incomplete(&self) -> Result<Option<Item>, Error> {
        if self.buffer.len() >= self.max_frame {
            Err(Error("STOMP frame limit exceeded"))
        } else {
            Ok(None)
        }
    }
}

fn valid_command(command: &str) -> bool {
    matches!(
        command,
        "CONNECT"
            | "STOMP"
            | "CONNECTED"
            | "SEND"
            | "SUBSCRIBE"
            | "UNSUBSCRIBE"
            | "DISCONNECT"
            | "MESSAGE"
            | "RECEIPT"
            | "ERROR"
            | "ACK"
            | "NACK"
            | "BEGIN"
            | "COMMIT"
            | "ABORT"
    )
}

fn parse_length(value: &str) -> Result<usize, Error> {
    if value.is_empty() || !value.bytes().all(|b| b.is_ascii_digit()) {
        return Err(Error("invalid STOMP content-length"));
    }
    value
        .parse()
        .map_err(|_| Error("STOMP content-length overflow"))
}

fn escaped(command: &str, version: Version) -> bool {
    version != Version::V10 && command != "CONNECT" && command != "CONNECTED"
}

fn allows_body(command: &str, version: Version) -> bool {
    matches!(command, "SEND" | "MESSAGE" | "ERROR")
        // STOMP 1.0 explicitly says the SUBSCRIBE body is ignored. The adapter
        // ignores it after framing; 1.1/1.2 forbid a body on this command.
        || (version == Version::V10 && command == "SUBSCRIBE")
}

fn decode_header(value: &str, escape: bool, version: Version) -> Result<String, Error> {
    if value.contains('\0')
        || (version == Version::V12 && value.contains('\r'))
        || (escape && value.contains(':'))
    {
        return Err(Error("unescaped STOMP header delimiter"));
    }
    if !escape || !value.contains('\\') {
        return Ok(value.to_owned());
    }
    let mut result = String::with_capacity(value.len());
    let mut chars = value.chars();
    while let Some(ch) = chars.next() {
        if ch != '\\' {
            result.push(ch);
            continue;
        }
        result.push(match chars.next() {
            Some('n') => '\n',
            Some('c') => ':',
            Some('\\') => '\\',
            Some('r') if version == Version::V12 => '\r',
            _ => return Err(Error("invalid STOMP header escape")),
        });
    }
    Ok(result)
}

/// Encodes one complete frame with a byte content-length, overriding any supplied
/// length. Payload bytes remain opaque; only headers use UTF-8 and escaping.
pub fn encode(
    command: &str,
    headers: &[(&str, &str)],
    body: &[u8],
    version: Version,
) -> Result<Bytes, Error> {
    if !valid_command(command) {
        return Err(Error("invalid STOMP command"));
    }
    if !body.is_empty() && !allows_body(command, version) {
        return Err(Error("body forbidden for STOMP command"));
    }
    let mut output = Vec::new();
    output.extend_from_slice(command.as_bytes());
    output.push(b'\n');
    let escape = escaped(command, version);
    for &(key, value) in headers {
        if key == "content-length" {
            continue;
        }
        if key.is_empty() {
            return Err(Error("empty STOMP header name"));
        }
        encode_header(&mut output, key, escape, true, version)?;
        output.push(b':');
        encode_header(&mut output, value, escape, false, version)?;
        output.push(b'\n');
    }
    output.extend_from_slice(format!("content-length:{}\n\n", body.len()).as_bytes());
    output.extend_from_slice(body);
    output.push(0);
    Ok(Bytes::from(output))
}

fn encode_header(
    output: &mut Vec<u8>,
    value: &str,
    escape: bool,
    key: bool,
    version: Version,
) -> Result<(), Error> {
    // With the legacy CRLF extension, a final raw CR in a value is ambiguous
    // with the line ending. Reject it rather than silently change the value.
    if version != Version::V12 && !key && value.ends_with('\r') {
        return Err(Error(
            "trailing CR is ambiguous with STOMP header line ending",
        ));
    }
    for byte in value.bytes() {
        match byte {
            0 => return Err(Error("NUL in STOMP header")),
            b'\r' if escape && version == Version::V12 => output.extend_from_slice(b"\\r"),
            b'\n' if escape => output.extend_from_slice(b"\\n"),
            b':' if escape => output.extend_from_slice(b"\\c"),
            b'\\' if escape => output.extend_from_slice(b"\\\\"),
            b'\r' if version != Version::V12 => output.push(byte),
            b'\r' | b'\n' => return Err(Error("header cannot be represented in STOMP version")),
            b':' if key => return Err(Error("colon in unescaped STOMP header name")),
            byte => output.push(byte),
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    fn collect(
        wire: &[u8],
        version: Version,
        chunks: &[usize],
        max: usize,
    ) -> Result<Vec<Item>, Error> {
        let mut decoder = Decoder::new(max);
        decoder.set_version(version);
        let mut items = Vec::new();
        let mut offset = 0;
        for size in chunks.iter().copied().chain(std::iter::repeat(max)) {
            if offset == wire.len() {
                break;
            }
            let end = offset
                + size
                    .max(1)
                    .min(decoder.remaining_capacity())
                    .min(wire.len() - offset);
            decoder.push(&wire[offset..end])?;
            while let Some(item) = decoder.decode_next()? {
                items.push(item);
            }
            offset = end;
        }
        Ok(items)
    }

    fn one(wire: &[u8], version: Version) -> Frame {
        let mut items = collect(wire, version, &[1; 128], 4096).unwrap();
        assert_eq!(items.len(), 1);
        let Item::Frame(frame) = items.pop().unwrap() else {
            panic!("expected frame")
        };
        frame
    }

    #[test]
    fn negotiation_and_connect_literal_headers() {
        assert_eq!(negotiate(None), Ok(Version::V10));
        assert_eq!(negotiate(Some("1.0,1.1")), Ok(Version::V11));
        assert_eq!(negotiate(Some("1.1,9.9,1.2")), Ok(Version::V12));
        assert!(negotiate(Some("9.9")).is_err());
        assert!(negotiate(Some("")).is_err());
        let frame = one(b"CONNECT\nlogin:a\\n:b\n\n\0", Version::V12);
        assert_eq!(frame.header("login"), Some("a\\n:b"));
        let bytes = encode("CONNECTED", &[("server", "a:b\\n")], &[], Version::V12).unwrap();
        assert!(
            bytes
                .windows(b"server:a:b\\n\n".len())
                .any(|w| w == b"server:a:b\\n\n")
        );
    }

    #[test]
    fn escapes_follow_version_and_first_header_wins() {
        assert_eq!(
            one(b"SEND\ndestination:a\\t\n\n\0", Version::V10).header("destination"),
            Some("a\\t")
        );
        assert_eq!(
            one(b"SEND\nx:a\\cb\\nc\\\\\n\n\0", Version::V11).header("x"),
            Some("a:b\nc\\")
        );
        assert!(collect(b"SEND\nx:a\\r\n\n\0", Version::V11, &[], 4096).is_err());
        assert_eq!(
            one(b"SEND\nx:a\\r\n\n\0", Version::V12).header("x"),
            Some("a\r")
        );
        let frame = one(b"SEND\ndestination:first\ndestination:second\ncontent-length:1\ncontent-length:8\n\nx\0", Version::V12);
        assert_eq!(frame.header("destination"), Some("first"));
        assert_eq!(frame.body.as_ref(), b"x");
    }

    #[test]
    fn literal_carriage_return_follows_version_and_crlf_extension() {
        for version in [Version::V10, Version::V11] {
            let frame = one(b"SEND\nx\ry:a\rb\n\n\0", version);
            assert_eq!(frame.header("x\ry"), Some("a\rb"));
            let bytes = encode("MESSAGE", &[("x\ry", "a\rb")], &[], version).unwrap();
            assert!(bytes.windows(8).any(|w| w == b"x\ry:a\rb\n"));
            assert_eq!(one(&bytes, version).header("x\ry"), Some("a\rb"));
            // The explicit CRLF extension takes precedence at a line ending.
            assert_eq!(one(b"SEND\nx:a\r\n\n\0", version).header("x"), Some("a"));
            assert!(encode("MESSAGE", &[("x", "a\r")], &[], version).is_err());
        }
        assert!(collect(b"SEND\nx:a\rb\n\n\0", Version::V12, &[], 4096).is_err());
        assert!(collect(b"SEND\nx:a\\r\n\n\0", Version::V11, &[], 4096).is_err());
        assert_eq!(
            one(b"SEND\nx:a\\r\n\n\0", Version::V12).header("x"),
            Some("a\r")
        );
    }

    #[test]
    fn only_10_subscribe_may_carry_an_ignored_body() {
        let wire = b"SUBSCRIBE\ndestination:/user/queue/cliptext\ncontent-length:3\n\na\0b\0";
        assert_eq!(one(wire, Version::V10).body.as_ref(), b"a\0b");
        assert!(encode("SUBSCRIBE", &[], b"ignored", Version::V10).is_ok());
        for version in [Version::V11, Version::V12] {
            assert!(collect(wire, version, &[1; 128], 4096).is_err());
            assert!(encode("SUBSCRIBE", &[], b"ignored", version).is_err());
        }
        assert!(collect(b"UNSUBSCRIBE\n\nx\0", Version::V10, &[], 4096).is_err());
    }

    #[test]
    fn independent_unicode_binary_crlf_and_case_fixture() {
        let wire = b"\n\r\nSEND\r\ndestination:a\r\ncontent-length:6\r\n\r\n\xc3\xa9\xf0\x9f\x99\x82\0SEND\nContent-Length:999\n\n\xff\0";
        for version in [Version::V10, Version::V11, Version::V12] {
            let items = collect(wire, version, &[1; 128], 256).unwrap();
            assert_eq!(items.len(), 4);
            assert_eq!(items[0], Item::Heartbeat);
            assert_eq!(items[1], Item::Heartbeat);
            let Item::Frame(ref frame) = items[2] else {
                panic!()
            };
            assert_eq!(frame.body.as_ref(), "é🙂".as_bytes());
            let Item::Frame(ref frame) = items[3] else {
                panic!()
            };
            assert_eq!(frame.body.as_ref(), &[255]);
        }
        assert_eq!(
            one(b"SEND\ncontent-length:3\n\n\xff\0\xfe\0", Version::V12)
                .body
                .as_ref(),
            &[255, 0, 254]
        );
    }

    #[test]
    fn malformed_and_limits_fail_closed() {
        for wire in [
            b"x\0".as_slice(),
            b"SEND\nx:\xff\n\n\0",
            b"SEND\nx:a\\q\n\n\0",
            b"SEND\ncontent-length:-1\n\n\0",
            b"SEND\ncontent-length:18446744073709551615\n\n\0",
            b"SEND\ncontent-length:1\n\nxy",
            b"CONNECT\n\nx\0",
        ] {
            assert!(
                collect(wire, Version::V12, &[1; 128], 128).is_err(),
                "{wire:?}"
            );
        }
        let mut decoder = Decoder::new(8);
        assert!(decoder.push(b"123456789").is_err());
        assert_eq!(decoder.buffer.len(), 0);
        assert!(decoder.decode_next().is_err());
        assert!(decoder.push(b"\n").is_err());
        let many_headers = format!("SEND\n{}\n\0", "x:y\n".repeat(MAX_HEADERS + 1));
        assert!(collect(many_headers.as_bytes(), Version::V12, &[], 16384).is_err());
        let long_line = format!("SEND\nx:{}\n\n\0", "y".repeat(MAX_HEADER_LINE));
        assert!(collect(long_line.as_bytes(), Version::V12, &[], 16384).is_err());
        assert!(collect(b"SEND\n\n1234", Version::V12, &[], 10).is_err());
        assert!(collect(b"SEND\ncontent-length:1000\n\n", Version::V12, &[], 64).is_err());
        assert_eq!(
            collect(&b"SEND\n\nx\0".repeat(100), Version::V12, &[], 9)
                .unwrap()
                .len(),
            100
        );
    }

    #[test]
    fn initial_stomp_escape_rules_use_negotiated_version_after_all_headers() {
        for (offer, expected) in [("1.0", "a\\t"), ("1.1", "a:b"), ("1.2", "a\r")] {
            let raw = match offer {
                "1.0" => "a\\t",
                "1.1" => "a\\cb",
                _ => "a\\r",
            };
            let wire = format!("STOMP\nx:{raw}\naccept-version:{offer}\nhost:localhost\n\n\0");
            let mut decoder = Decoder::new(512);
            for chunk in wire.as_bytes().chunks(1) {
                decoder.push(chunk).unwrap();
            }
            let Some(Item::Frame(frame)) = decoder.decode_next().unwrap() else {
                panic!()
            };
            assert_eq!(frame.header("x"), Some(expected));
        }
        let mut decoder = Decoder::new(512);
        decoder
            .push(b"STOMP\nx:a\\r\naccept-version:1.1\nhost:localhost\n\n\0")
            .unwrap();
        assert!(decoder.decode_next().is_err());
    }

    #[test]
    fn initial_connect_and_stomp_validate_raw_cr_after_version_is_known() {
        for command in ["CONNECT", "STOMP"] {
            for version in ["1.0", "1.1", "1.2"] {
                let wire =
                    format!("{command}\nx:a\rb\naccept-version:{version}\nhost:localhost\n\n\0");
                let mut decoder = Decoder::new(512);
                decoder.push(wire.as_bytes()).unwrap();
                if version == "1.2" {
                    assert!(decoder.decode_next().is_err());
                } else {
                    let Some(Item::Frame(frame)) = decoder.decode_next().unwrap() else {
                        panic!()
                    };
                    assert_eq!(frame.header("x"), Some("a\rb"));
                }
            }
        }
    }

    #[test]
    fn unsupported_offer_reaches_adapter_for_version_error_response() {
        for command in ["CONNECT", "STOMP"] {
            let wire = format!("{command}\naccept-version:9.9\nhost:localhost\n\n\0");
            let mut decoder = Decoder::new(512);
            decoder.push(wire.as_bytes()).unwrap();
            let Some(Item::Frame(frame)) = decoder.decode_next().unwrap() else {
                panic!()
            };
            assert_eq!(frame.header("accept-version"), Some("9.9"));
            assert!(negotiate(frame.header("accept-version")).is_err());
        }
    }

    #[test]
    fn exact_frame_boundary_and_truncation() {
        let wire = b"SEND\ncontent-length:3\n\nA\0B\0";
        assert_eq!(
            collect(wire, Version::V12, &[1; 128], wire.len())
                .unwrap()
                .len(),
            1
        );
        assert!(collect(wire, Version::V12, &[1; 128], wire.len() - 1).is_err());
        for end in 0..wire.len() {
            assert!(
                collect(&wire[..end], Version::V12, &[1; 128], wire.len())
                    .unwrap()
                    .is_empty()
            );
        }
        let empty = one(b"SEND\ncontent-length:0\n\n\0", Version::V12);
        assert!(empty.body.is_empty());
        // No content-length: the first NUL, not the last, delimits the body.
        let frames = collect(b"SEND\n\na\0SEND\n\nb\0", Version::V12, &[1; 128], 128).unwrap();
        assert_eq!(frames.len(), 2);
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(256))]
        #[test]
        fn independent_binary_frames_survive_arbitrary_splits(
            body in prop::collection::vec(any::<u8>(), 0..1024),
            chunks in prop::collection::vec(1usize..80, 0..100),
            repeats in 1usize..8,
        ) {
            // Literal framing is independent of the implementation's encoder.
            let mut frame = format!("SEND\ndestination:first\ncontent-length:{}\n\n", body.len()).into_bytes();
            frame.extend_from_slice(&body); frame.push(0);
            let items = collect(&frame.repeat(repeats), Version::V12, &chunks, 1200).unwrap();
            prop_assert_eq!(items.len(), repeats);
            for item in items {
                let Item::Frame(decoded) = item else { prop_assert!(false); unreachable!() };
                prop_assert_eq!(decoded.body.as_ref(), body.as_slice());
                prop_assert_eq!(decoded.header("destination"), Some("first"));
            }
        }

        #[test]
        fn roundtrip_representable_headers_and_opaque_bodies(
            header in "[^\\x00\\r]{0,100}",
            body in prop::collection::vec(any::<u8>(), 0..512),
            version in prop_oneof![Just(Version::V11), Just(Version::V12)],
            chunks in prop::collection::vec(1usize..50, 0..50),
        ) {
            let wire = encode("MESSAGE", &[("x", &header)], &body, version).unwrap();
            let items = collect(&wire, version, &chunks, 4096).unwrap();
            prop_assert_eq!(items.len(), 1);
            let Item::Frame(frame) = &items[0] else { prop_assert!(false); unreachable!() };
            prop_assert_eq!(frame.header("x"), Some(header.as_str()));
            prop_assert_eq!(frame.body.as_ref(), body.as_slice());
        }

        #[test]
        fn arbitrary_input_is_bounded_and_does_not_panic(input in prop::collection::vec(any::<u8>(), 0..4096)) {
            let mut decoder = Decoder::new(256);
            for chunk in input.chunks(17) {
                if decoder.push(chunk).is_err() { break; }
                loop {
                    match decoder.decode_next() {
                        Ok(Some(_)) => continue,
                        Ok(None) => break,
                        Err(_) => { prop_assert!(decoder.buffer.is_empty()); return Ok(()) }
                    }
                }
                prop_assert!(decoder.buffer.len() <= 256);
            }
        }
    }
    #[test]
    fn only_recipient_header_has_the_contract_32k_value_budget() {
        for newline in ["\n", "\r\n"] {
            let raw = format!(
                "SEND{newline}x-clipcascade-recipients:{}{newline}{newline}\0",
                "a".repeat(32768)
            );
            let mut decoder = Decoder::new(65536);
            decoder.set_version(Version::V12);
            // Split inside the prefix and at the former limit.
            let mut frames = 0;
            for chunk in raw.as_bytes().chunks(7) {
                decoder.push(chunk).unwrap();
                if let Some(Item::Frame(frame)) = decoder.decode_next().unwrap() {
                    frames += 1;
                    assert_eq!(
                        frame.header("x-clipcascade-recipients").unwrap().len(),
                        32768
                    );
                }
            }
            assert_eq!(frames, 1);
        }
        for (name, length) in [("ordinary", 8192), ("x-clipcascade-recipients", 32770)] {
            let raw = format!("SEND\n{name}:{}\n\n\0", "a".repeat(length));
            let mut decoder = Decoder::new(65536);
            decoder.push(raw.as_bytes()).unwrap();
            assert!(decoder.decode_next().is_err());
        }
    }
}
