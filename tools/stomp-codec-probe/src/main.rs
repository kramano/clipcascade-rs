use bytes::BytesMut;
use iridium_stomp::{StompCodec, codec::StompItem};
use stomp_parser::{client::ClientFrame, headers::DecodableValue};
use tokio_util::codec::{Decoder, Encoder};

fn parser(input: &[u8]) -> String {
    match ClientFrame::try_from(input.to_vec()) {
        Ok(ClientFrame::Send(f)) => format!(
            "SEND dest={:?} body={:?}",
            f.destination().decoded_value().unwrap(),
            f.body().unwrap()
        ),
        Ok(ClientFrame::Connect(f)) => format!(
            "CONNECT versions={:?} login={:?}",
            f.accept_version().value(),
            f.login().map(|v| v.value().to_owned())
        ),
        Ok(ClientFrame::Subscribe(f)) => format!("SUBSCRIBE id={}", f.id().value()),
        Ok(ClientFrame::Disconnect(_)) => "DISCONNECT".into(),
        Ok(_) => "other frame".into(),
        Err(_) => "ERROR".into(),
    }
}

fn iridium(input: &[u8], max: usize) -> String {
    let mut buffer = BytesMut::from(input);
    let mut codec = StompCodec::with_max_frame_size(max);
    match codec.decode(&mut buffer) {
        Ok(Some(StompItem::Frame(f))) => format!(
            "{} headers={:?} body={:?} remaining={}",
            f.command,
            f.headers,
            f.body,
            buffer.len()
        ),
        Ok(Some(StompItem::Heartbeat)) => format!("HEARTBEAT remaining={}", buffer.len()),
        Ok(None) => "INCOMPLETE".into(),
        Err(_) => "ERROR".into(),
    }
}

fn main() {
    let fixtures: Vec<(&str, Vec<u8>)> = vec![
        (
            "connect-1.0",
            b"CONNECT\nlogin:u\npasscode:p\n\n\0".to_vec(),
        ),
        (
            "connect-1.1",
            b"CONNECT\naccept-version:1.0,1.1\nhost:localhost\n\n\0".to_vec(),
        ),
        (
            "connect-1.2",
            b"STOMP\naccept-version:1.2\nhost:localhost\n\n\0".to_vec(),
        ),
        (
            "connect-unsupported-version",
            b"CONNECT\naccept-version:9.9\nhost:localhost\n\n\0".to_vec(),
        ),
        (
            "connect-literal-backslash",
            b"CONNECT\naccept-version:1.2\nhost:localhost\nlogin:a\\n\n\n\0".to_vec(),
        ),
        (
            "connect-literal-colon",
            b"CONNECT\naccept-version:1.2\nhost:localhost\nlogin:a:b\n\n\0".to_vec(),
        ),
        ("lf", b"SEND\ndestination:/app/cliptext\n\na\0".to_vec()),
        (
            "crlf",
            b"SEND\r\ndestination:/app/cliptext\r\n\r\na\0".to_vec(),
        ),
        (
            "escapes-1.2",
            b"SEND\ndestination:a\\cb\\nc\\rd\\\\\n\nx\0".to_vec(),
        ),
        (
            "undefined-r-escape-1.1",
            b"SEND\ndestination:a\\r\n\nx\0".to_vec(),
        ),
        (
            "literal-backslash-1.0",
            b"SEND\ndestination:a\\t\n\nx\0".to_vec(),
        ),
        (
            "repeated-header-first-wins",
            b"SEND\ndestination:first\ndestination:second\n\nx\0".to_vec(),
        ),
        (
            "partial",
            b"SEND\ndestination:/app/cliptext\n\nabc".to_vec(),
        ),
        (
            "two-frames",
            b"SEND\ndestination:first\n\na\0SEND\ndestination:second\n\nb\0".to_vec(),
        ),
        (
            "unicode-byte-length",
            "SEND\ndestination:/app/cliptext\ncontent-length:6\n\né🙂\0"
                .as_bytes()
                .to_vec(),
        ),
        (
            "length-too-short",
            b"SEND\ndestination:/app/cliptext\ncontent-length:1\n\nabc\0".to_vec(),
        ),
        (
            "binary-nul",
            b"SEND\ndestination:/app/cliptext\ncontent-length:3\n\n\xff\0\xfe\0".to_vec(),
        ),
        (
            "nul-without-length",
            b"SEND\ndestination:/app/cliptext\n\na\0b\0".to_vec(),
        ),
        ("heartbeat-lf", b"\n".to_vec()),
        ("heartbeat-crlf", b"\r\n".to_vec()),
        ("invalid-escape", b"SEND\ndestination:a\\q\n\nx\0".to_vec()),
        (
            "invalid-header-utf8",
            b"SEND\ndestination:\xff\n\nx\0".to_vec(),
        ),
        (
            "invalid-length",
            b"SEND\ndestination:a\ncontent-length:-1\n\nx\0".to_vec(),
        ),
        (
            "overflow-length",
            b"SEND\ndestination:a\ncontent-length:18446744073709551615\n\nx\0".to_vec(),
        ),
        (
            "noncanonical-length",
            b"SEND\ndestination:a\ncontent-length:+1\n\nx\0".to_vec(),
        ),
        (
            "case-sensitive-length",
            b"SEND\ndestination:a\nContent-Length:3\n\nx\0".to_vec(),
        ),
        (
            "empty-header-value",
            b"SEND\ndestination:a\nx:\n\nx\0".to_vec(),
        ),
        ("missing-command", b"x\0".to_vec()),
        ("disconnect-no-receipt", b"DISCONNECT\n\n\0".to_vec()),
        (
            "subscribe-1.0-no-id",
            b"SUBSCRIBE\ndestination:/user/queue/cliptext\n\n\0".to_vec(),
        ),
        (
            "repeated-length-first-wins",
            b"SEND\ndestination:a\ncontent-length:1\ncontent-length:3\n\nx\0".to_vec(),
        ),
        (
            "invalid-terminator",
            b"SEND\ndestination:a\ncontent-length:1\n\nxy".to_vec(),
        ),
        (
            "bounded-complete",
            [b"SEND\ndestination:a\n\n".as_slice(), &[b'x'; 1025], &[0]].concat(),
        ),
        (
            "bounded-input",
            [b"SEND\ndestination:a\n\n".as_slice(), &[b'x'; 2048]].concat(),
        ),
    ];
    println!("case | stomp-parser 0.8.0 | iridium-stomp 0.6.0 (max=1024)");
    for (name, wire) in &fixtures {
        let parser_result = parser(wire);
        let parser_result = if parser_result.len() > 1000 {
            format!(
                "{} ... ({} result chars)",
                &parser_result[..60],
                parser_result.len()
            )
        } else {
            parser_result
        };
        println!("{name} | {} | {}", parser_result, iridium(wire, 1024));
    }
    // Every split, including an empty first/last chunk; independent literal fixture.
    let wire = b"SEND\ndestination:a\ncontent-length:3\n\n\xff\0\xfe\0SEND\ndestination:b\n\ny\0";
    let mut passing_splits = 0;
    for split in 0..=wire.len() {
        let mut codec = StompCodec::new();
        let mut buffer = BytesMut::new();
        let mut bodies = Vec::new();
        for chunk in [&wire[..split], &wire[split..]] {
            buffer.extend_from_slice(chunk);
            while let Some(item) = codec.decode(&mut buffer).unwrap() {
                if let StompItem::Frame(f) = item {
                    bodies.push(f.body);
                }
            }
        }
        assert_eq!(bodies, [vec![255, 0, 254], vec![b'y']]);
        assert!(buffer.is_empty());
        passing_splits += 1;
    }
    println!("iridium arbitrary two-chunk splits: {passing_splits} passed");
    let frame = iridium_stomp::frame::Frame {
        command: "CONNECTED".into(),
        headers: vec![("server".into(), "example:1".into())],
        body: vec![],
    };
    let mut output = BytesMut::new();
    StompCodec::new()
        .encode(StompItem::Frame(frame), &mut output)
        .unwrap();
    println!(
        "iridium CONNECTED encoding (colon must stay literal): {:?}",
        String::from_utf8(output.to_vec()).unwrap()
    );
    let frame = stomp_parser::client::SendFrameBuilder::new("a:b".into())
        .body(vec![255, 0, 254])
        .build();
    let output: Vec<u8> = frame.into();
    println!("stomp-parser SEND encoding (colon escape and length required): {output:?}");
}
