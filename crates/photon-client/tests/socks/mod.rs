//! A tiny SOCKS5 proxy that says what it was asked for.

#![allow(clippy::expect_used)]

use std::net::SocketAddr;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::PoisonError;

use tokio::io::AsyncReadExt;
use tokio::io::AsyncWriteExt;
use tokio::net::TcpListener;
use tokio::net::TcpStream;

const VERSION: u8 = 5;
const NO_LOGIN: u8 = 0;
const PASSWORD_LOGIN: u8 = 2;
const IPV4: u8 = 1;
const NAME: u8 = 3;

/// One connection asked of the proxy.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Asked {
    /// A host name when the client left the lookup to the proxy, else an IP address.
    pub host: String,
    pub is_name: bool,
    pub login: Option<(String, String)>,
}

pub struct Socks {
    pub address: SocketAddr,
    asked: Arc<Mutex<Vec<Asked>>>,
}

impl Socks {
    /// Start a proxy that connects everything to `upstream`, whatever was asked for.
    pub async fn start(upstream: SocketAddr) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
        let address = listener.local_addr().expect("address");
        let asked = Arc::<Mutex<Vec<Asked>>>::default();
        let seen = Arc::clone(&asked);
        tokio::spawn(async move {
            while let Ok((stream, _)) = listener.accept().await {
                tokio::spawn(serve(stream, upstream, Arc::clone(&seen)));
            }
        });
        Self { address, asked }
    }

    pub fn asked(&self) -> Vec<Asked> {
        self.asked
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }
}

async fn serve(mut client: TcpStream, upstream: SocketAddr, seen: Arc<Mutex<Vec<Asked>>>) {
    assert_eq!(client.read_u8().await.expect("version"), VERSION);
    let methods = counted(&mut client).await;
    let login = if methods.contains(&PASSWORD_LOGIN) {
        client
            .write_all(&[VERSION, PASSWORD_LOGIN])
            .await
            .expect("method");
        client.read_u8().await.expect("login version");
        let login = (text(&mut client).await, text(&mut client).await);
        client.write_all(&[1, 0]).await.expect("login accepted");
        Some(login)
    } else {
        client
            .write_all(&[VERSION, NO_LOGIN])
            .await
            .expect("method");
        None
    };
    let mut head = [0_u8; 4];
    client.read_exact(&mut head).await.expect("request");
    let [_, _, _, kind] = head;
    let host = match kind {
        IPV4 => {
            let mut address = [0_u8; 4];
            client.read_exact(&mut address).await.expect("address");
            std::net::Ipv4Addr::from(address).to_string()
        }
        NAME => text(&mut client).await,
        other => panic!("address kind {other}"),
    };
    client.read_u16().await.expect("port");
    seen.lock()
        .unwrap_or_else(PoisonError::into_inner)
        .push(Asked {
            host,
            is_name: kind == NAME,
            login,
        });
    client
        .write_all(&[VERSION, 0, 0, IPV4, 0, 0, 0, 0, 0, 0])
        .await
        .expect("reply");
    let mut server = TcpStream::connect(upstream).await.expect("upstream");
    let _ = tokio::io::copy_bidirectional(&mut client, &mut server).await;
}

/// Bytes sent after a one-byte length.
async fn counted(stream: &mut TcpStream) -> Vec<u8> {
    let length = stream.read_u8().await.expect("length");
    let mut bytes = vec![0; usize::from(length)];
    stream.read_exact(&mut bytes).await.expect("bytes");
    bytes
}

async fn text(stream: &mut TcpStream) -> String {
    String::from_utf8(counted(stream).await).expect("text")
}
