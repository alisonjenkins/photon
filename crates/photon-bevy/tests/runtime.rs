//! The bridge the runtime plugin registers serves lines on its executor.
#![cfg(not(target_arch = "wasm32"))]
#![allow(clippy::unwrap_used)]

use bevy::prelude::*;
use photon_bevy::runtime::{AsyncBridge, RuntimePlugin};

fn app() -> App {
    let mut app = App::new();
    app.add_plugins((MinimalPlugins, RuntimePlugin));
    app
}

#[test]
fn line_server_answers_each_line_on_its_own_connection() {
    use std::io::{BufRead, BufReader, Write};
    use std::net::TcpStream;
    use std::sync::Arc;
    use std::time::Duration;

    let app = app();
    let handler: photon_bevy::platform::LineHandler =
        Arc::new(|line| Box::pin(async move { format!("echo:{line}") }));
    let addr = app
        .world()
        .resource::<AsyncBridge>()
        .serve_lines("127.0.0.1:0".parse().unwrap(), handler)
        .unwrap();

    let mut stream = TcpStream::connect(addr).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    let mut reader = BufReader::new(stream.try_clone().unwrap());
    for word in ["one", "two"] {
        writeln!(stream, "{word}").unwrap();
        let mut reply = String::new();
        reader.read_line(&mut reply).unwrap();
        assert_eq!(reply, format!("echo:{word}\n"));
    }
}
