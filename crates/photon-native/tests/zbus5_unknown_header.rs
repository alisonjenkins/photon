//! zbus 5 is vendored (vendor/zbus) so that a message with a header field or a
//! flag it doesn't know is read, not taken as a broken connection
//! (RUSTSEC-2026-0724). `accesskit_unix`, atspi and mundy still reach the session
//! bus through zbus 5. This test fails if the `[patch.crates-io]` entry stops
//! applying.
#![cfg(target_os = "linux")]
#![allow(clippy::expect_used)]

use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::sync::mpsc;
use std::time::Duration;

use zbus5::AuthMechanism;
use zbus5::Guid;
use zbus5::blocking::MessageIterator;
use zbus5::blocking::connection::Builder;

/// A header field code no D-Bus version defines.
const UNKNOWN_FIELD: u8 = 200;
/// A primary-header flag no D-Bus version defines.
const UNKNOWN_FLAG: u8 = 0x80;

fn pad(buf: &mut Vec<u8>, to: usize) {
    while !buf.len().is_multiple_of(to) {
        buf.push(0);
    }
}

fn string_field(buf: &mut Vec<u8>, code: u8, sig: u8, text: &str) {
    pad(buf, 8);
    buf.extend([code, 1, sig, 0]);
    let len = u32::try_from(text.len()).expect("a short string");
    buf.extend(len.to_le_bytes());
    buf.extend(text.as_bytes());
    buf.push(0);
}

/// A little-endian `org.freedesktop.DBus.Peer.Ping` call with no body, with
/// `extra_field` (a `u` value under `UNKNOWN_FIELD`) and `flags` as asked.
fn ping(serial: u32, flags: u8, extra_field: bool) -> Vec<u8> {
    let mut fields = Vec::new();
    string_field(&mut fields, 1, b'o', "/");
    string_field(&mut fields, 2, b's', "org.freedesktop.DBus.Peer");
    string_field(&mut fields, 3, b's', "Ping");
    if extra_field {
        pad(&mut fields, 8);
        fields.extend([UNKNOWN_FIELD, 1, b'u', 0]);
        fields.extend(7u32.to_le_bytes());
    }
    let mut msg = vec![b'l', 1, flags, 1];
    msg.extend(0u32.to_le_bytes());
    msg.extend(serial.to_le_bytes());
    msg.extend(
        u32::try_from(fields.len())
            .expect("short header fields")
            .to_le_bytes(),
    );
    msg.extend(fields);
    pad(&mut msg, 8);
    msg
}

#[test]
fn a_message_with_an_unknown_header_field_or_flag_is_read() {
    let (client, server) = UnixStream::pair().expect("a socket pair");
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let conn = Builder::async_io_unix_stream(server)
            .server(Guid::generate())
            .expect("a server guid")
            .p2p()
            .auth_mechanism(AuthMechanism::Anonymous)
            .build()
            .expect("the handshake");
        for msg in MessageIterator::from(&conn).take(3) {
            let member = msg.map(|m| m.header().member().map(ToString::to_string));
            if tx.send(member).is_err() {
                return;
            }
        }
    });

    let mut client_w = client.try_clone().expect("a second handle");
    client_w
        .write_all(b"\0AUTH ANONYMOUS 70686f746f6e\r\n")
        .expect("AUTH sent");
    let mut reply = String::new();
    BufReader::new(&client)
        .read_line(&mut reply)
        .expect("the AUTH reply");
    assert!(reply.starts_with("OK "), "{reply:?}");
    client_w.write_all(b"BEGIN\r\n").expect("BEGIN sent");

    client_w.write_all(&ping(1, 0, true)).expect("ping 1 sent");
    client_w
        .write_all(&ping(2, UNKNOWN_FLAG, false))
        .expect("ping 2 sent");
    client_w.write_all(&ping(3, 0, false)).expect("ping 3 sent");

    for n in 1..=3 {
        let got = rx.recv_timeout(Duration::from_secs(10));
        assert!(got.is_ok(), "message {n} never came");
        let got = got.expect("checked above");
        let member = got.as_ref().map_err(ToString::to_string);
        assert!(
            member.is_ok(),
            "message {n} broke the connection: {member:?}"
        );
        assert_eq!(
            member.expect("checked above").as_deref(),
            Some("Ping"),
            "message {n}"
        );
    }
}
