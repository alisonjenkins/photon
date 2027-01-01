//! The two ends of the simulated link, each in a network of its own.
//!
//! This process starts in a network namespace with nothing in it, which holds the media server and
//! the client on the good connection. The client on the weak one gets a second namespace. Each has
//! one TUN device, and this is the only thing that carries packets from one to the other, so
//! everything the client does goes over the simulated link: media, signalling, UDP, TCP, and
//! whatever it does next.
//!
//! A socket belongs to the namespace of the thread that opens it, and a thread to that of the
//! thread that started it. So a client is in a namespace if its runtime was built there.

use std::io;
use std::process::Command;
use std::sync::mpsc;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use tun_rs::{DeviceBuilder, SyncDevice};

use crate::link::{Fate, Link, Shape, Tally};

pub const SERVER: &str = "10.77.0.1";
pub const WEAK: &str = "10.77.0.2";
/// Where the weak client is after it changed networks.
pub const WEAK_MOVED: &str = "10.77.0.3";
const WEAK_DEVICE: &str = "wlan0";
const LARGEST_PACKET: usize = 65_536;

/// The time since the run began, which every measurement counts in.
#[derive(Debug, Clone, Copy)]
pub struct Clock(Instant);

impl Clock {
    pub fn start() -> Self {
        Self(Instant::now())
    }

    pub fn now(self) -> Duration {
        self.0.elapsed()
    }

    pub fn at(self, moment: Instant) -> Duration {
        moment.saturating_duration_since(self.0)
    }

    pub fn sleep_until(self, at: Duration) {
        std::thread::sleep(at.saturating_sub(self.now()));
    }
}

fn ip(line: &str) -> io::Result<()> {
    let done = Command::new("ip").args(line.split(' ')).output()?;
    if done.status.success() {
        return Ok(());
    }
    Err(io::Error::other(format!(
        "`ip {line}` failed: {}",
        String::from_utf8_lossy(&done.stderr).trim()
    )))
}

/// A device in this thread's namespace, with everything that is not local sent to it.
fn device(name: &str, address: &str) -> io::Result<Arc<SyncDevice>> {
    ip("link set lo up")?;
    let device = DeviceBuilder::new().name(name).build_sync()?;
    ip(&format!("address add {address}/24 dev {name}"))?;
    ip(&format!("link set {name} up mtu 1500"))?;
    ip(&format!("route add default dev {name}"))?;
    Ok(Arc::new(device))
}

/// The simulated link. `up` is what the weak client sends.
#[derive(Debug, Clone)]
pub struct Wire {
    up: Arc<Mutex<Link>>,
    down: Arc<Mutex<Link>>,
}

impl Wire {
    pub fn set(&self, up: Shape, down: Shape) {
        lock(&self.up).set(up);
        lock(&self.down).set(down);
    }

    /// What went up and down since the last time.
    pub fn take_tallies(&self) -> (Tally, Tally) {
        (lock(&self.up).take_tally(), lock(&self.down).take_tally())
    }
}

fn lock(link: &Mutex<Link>) -> std::sync::MutexGuard<'_, Link> {
    link.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The thread the weak client is started from.
#[derive(Debug)]
pub struct WeakSide {
    orders: mpsc::Sender<Order>,
}

type Order = Box<dyn FnOnce() + Send>;

impl WeakSide {
    /// Runs `order` in the weak client's network and waits for its answer.
    pub fn run<T: Send + 'static>(
        &self,
        order: impl FnOnce() -> T + Send + 'static,
    ) -> io::Result<T> {
        let gone = || io::Error::other("the weak client's thread ended");
        let (answer, answered) = mpsc::channel();
        self.orders
            .send(Box::new(move || {
                // Whoever asked waits for it.
                let _ = answer.send(order());
            }))
            .map_err(|_| gone())?;
        answered.recv().map_err(|_| gone())
    }

    /// Changes networks: the old address goes and there is none for `gap`, then a new one comes.
    pub fn move_network(&self, gap: Duration) -> io::Result<()> {
        self.run(move || {
            ip(&format!("address del {WEAK}/24 dev {WEAK_DEVICE}"))?;
            std::thread::sleep(gap);
            ip(&format!("address add {WEAK_MOVED}/24 dev {WEAK_DEVICE}"))?;
            ip(&format!("route replace default dev {WEAK_DEVICE}"))
        })?
    }
}

/// Lays the link: the server's end in this thread's namespace, the other in a new one.
pub fn lay(clock: Clock, up: Shape, down: Shape) -> io::Result<(Wire, WeakSide)> {
    let server = device("eth0", SERVER)?;
    let (orders, ordered) = mpsc::channel::<Order>();
    let (ready, made) = mpsc::channel();
    std::thread::Builder::new()
        .name("weak-side".to_owned())
        .spawn(move || {
            let weak = nix::sched::unshare(nix::sched::CloneFlags::CLONE_NEWNET)
                .map_err(io::Error::from)
                .and_then(|()| device(WEAK_DEVICE, WEAK));
            // `lay` waits for it.
            let _ = ready.send(weak);
            for order in ordered {
                order();
            }
        })?;
    let weak = made
        .recv()
        .map_err(|_| io::Error::other("the weak client's thread ended"))??;
    let wire = Wire {
        up: Arc::new(Mutex::new(Link::new(up, 11))),
        down: Arc::new(Mutex::new(Link::new(down, 23))),
    };
    carry(clock, &wire.up, Arc::clone(&weak), Arc::clone(&server))?;
    carry(clock, &wire.down, server, weak)?;
    Ok((wire, WeakSide { orders }))
}

/// Carries packets from one device to the other as `link` says.
fn carry(
    clock: Clock,
    link: &Arc<Mutex<Link>>,
    from: Arc<SyncDevice>,
    to: Arc<SyncDevice>,
) -> io::Result<()> {
    let link = Arc::clone(link);
    // The link keeps packets in order, so the first to arrive is always the first sent.
    let (sent, arriving) = mpsc::channel::<(Duration, Vec<u8>)>();
    std::thread::Builder::new()
        .name("wire-in".to_owned())
        .spawn(move || {
            let mut packet = vec![0; LARGEST_PACKET];
            loop {
                let Ok(len) = from.recv(&mut packet) else {
                    tracing::error!("a device of the simulated link failed");
                    return;
                };
                let packet = &packet[..len];
                let fate = lock(&link).offer(clock.now(), packet);
                if let Fate::Arrives { at, .. } = fate
                    && sent.send((at, packet.to_vec())).is_err()
                {
                    return;
                }
            }
        })?;
    std::thread::Builder::new()
        .name("wire-out".to_owned())
        .spawn(move || {
            for (at, packet) in arriving {
                clock.sleep_until(at);
                // Refused while the device has no address, as a network would.
                if let Err(error) = to.send(&packet) {
                    tracing::debug!(%error, "a packet was refused");
                }
            }
        })?;
    Ok(())
}
