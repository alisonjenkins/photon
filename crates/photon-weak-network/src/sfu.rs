//! The media server: a real `LiveKit`, and a door before its signalling port that can be slammed.

use std::io;
use std::net::{IpAddr, TcpStream};
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, PoisonError};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use jsonwebtoken::{Algorithm, EncodingKey, Header, encode};
use photon_matrixrtc::sfu_grant::{GrantRequest, Jwt, SfuGrant, SfuGrantError, SfuGrantProvider};
use photon_platform::call_media::ParticipantId;
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio::net::TcpListener;
use tokio::sync::broadcast;

use crate::client::Diary;
use crate::wire::{Clock, SERVER};

const SIGNALLING: u16 = 7880;
/// Where the clients connect to for signalling.
const DOOR: u16 = 7890;
const KEY: &str = "weaknetwork";
const SECRET: &str = "only-for-the-weak-network-test-on-this-computer";
const ROOM: &str = "weak-network";
const STARTS_WITHIN: Duration = Duration::from_secs(15);

/// A running server.
#[derive(Debug)]
pub struct Sfu {
    child: Child,
    slams: broadcast::Sender<IpAddr>,
}

impl Drop for Sfu {
    fn drop(&mut self) {
        // It may have ended already, and there is nobody left to tell.
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Sfu {
    /// Starts `program` in this thread's network, writing to `dir`.
    pub fn start(program: &str, dir: &Path, runtime: &tokio::runtime::Runtime) -> io::Result<Self> {
        let config = dir.join("livekit.yaml");
        std::fs::write(
            &config,
            format!(
                "port: {SIGNALLING}\nbind_addresses: ['0.0.0.0']\n\
                 rtc:\n  tcp_port: 7881\n  udp_port: 7882\n  use_external_ip: false\n  \
                 node_ip: {SERVER}\n  interfaces:\n    includes: [eth0]\n\
                 keys:\n  {KEY}: {SECRET}\nlogging:\n  level: debug\n  json: false\n"
            ),
        )?;
        let log = std::fs::File::create(dir.join("livekit.log"))?;
        let child = Command::new(program)
            .arg("--config")
            .arg(&config)
            .stdout(Stdio::from(log.try_clone()?))
            .stderr(Stdio::from(log))
            .spawn()
            .map_err(|error| io::Error::other(format!("cannot start {program}: {error}")))?;
        let (slams, _) = broadcast::channel(4);
        let sfu = Self { child, slams };
        let began = std::time::Instant::now();
        while TcpStream::connect((SERVER, SIGNALLING)).is_err() {
            if began.elapsed() > STARTS_WITHIN {
                return Err(io::Error::other("LiveKit did not start; see livekit.log"));
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        let door = runtime.block_on(TcpListener::bind((SERVER, DOOR)))?;
        runtime.spawn(keep_door(door, sfu.slams.clone()));
        Ok(sfu)
    }

    /// Ends every signalling connection from `address`. Media goes on.
    pub fn slam(&self, address: IpAddr) {
        // Nobody listens when nobody is connected.
        let _ = self.slams.send(address);
    }
}

async fn keep_door(door: TcpListener, slams: broadcast::Sender<IpAddr>) {
    loop {
        let Ok((mut client, from)) = door.accept().await else {
            return;
        };
        let mut slams = slams.subscribe();
        tokio::spawn(async move {
            let Ok(mut server) = tokio::net::TcpStream::connect((SERVER, SIGNALLING)).await else {
                return;
            };
            // Small messages are not held back to be sent together, as LiveKit does not either.
            let _ = (client.set_nodelay(true), server.set_nodelay(true));
            let slammed = async {
                while let Ok(address) = slams.recv().await {
                    if address == from.ip() {
                        return;
                    }
                }
                std::future::pending::<()>().await;
            };
            tokio::select! {
                _ = tokio::io::copy_bidirectional(&mut client, &mut server) => {}
                () = slammed => tracing::info!(%from, "signalling connection cut"),
            }
        });
    }
}

#[derive(serde::Serialize)]
struct Claims {
    iss: &'static str,
    sub: String,
    exp: u64,
    nbf: u64,
    video: serde_json::Value,
}

/// Grants access to the server as the homeserver's service would.
#[derive(Debug)]
pub struct Grants {
    pub own: ParticipantId,
    pub clock: Clock,
    pub diary: Arc<Diary>,
}

impl Grants {
    fn token(&self) -> Result<String, String> {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_err(|error| error.to_string())?
            .as_secs();
        let claims = Claims {
            iss: KEY,
            sub: format!("{}:{}", self.own.user_id, self.own.device_id),
            exp: now + 3600,
            nbf: now.saturating_sub(5),
            video: serde_json::json!({
                "room": ROOM,
                "roomJoin": true,
                "canPublish": true,
                "canSubscribe": true,
                "canPublishData": true,
            }),
        };
        let key = EncodingKey::from_secret(SECRET.as_bytes()).map_err(|error| error.to_string())?;
        encode(&Header::new(Algorithm::HS256), &claims, &key).map_err(|error| error.to_string())
    }
}

/// A request and its answer over the network the caller is in.
async fn ask() -> io::Result<()> {
    let mut stream = tokio::net::TcpStream::connect((SERVER, DOOR)).await?;
    stream
        .write_all(b"GET / HTTP/1.1\r\nHost: sfu\r\nConnection: close\r\n\r\n")
        .await?;
    let mut answer = Vec::new();
    stream.read_to_end(&mut answer).await?;
    if answer.is_empty() {
        return Err(io::ErrorKind::UnexpectedEof.into());
    }
    Ok(())
}

impl SfuGrantProvider for Grants {
    /// Makes the two requests a real grant takes, to the homeserver and to its service, so that
    /// a grant takes as long on the weak link as it would.
    async fn grant(&self, _request: &GrantRequest) -> Result<SfuGrant, SfuGrantError> {
        /// What the app's HTTP client allows.
        const PATIENCE: Duration = Duration::from_secs(30);
        let failed = |reason: String| SfuGrantError::ServiceRequest {
            host: SERVER.to_owned(),
            status: None,
            reason,
        };
        self.diary
            .asks
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(self.clock.now());
        for _ in 0..2 {
            tokio::time::timeout(PATIENCE, ask())
                .await
                .map_err(|_| failed("timed out".to_owned()))?
                .map_err(|error| failed(error.to_string()))?;
        }
        Ok(SfuGrant {
            url: format!("ws://{SERVER}:{DOOR}"),
            jwt: Jwt::new(self.token().map_err(failed)?),
        })
    }
}
