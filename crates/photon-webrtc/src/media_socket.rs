//! The UDP socket a connection to an SFU is made from, over whichever IP versions there are.
//!
//! Some phone networks carry only IPv6, so a socket that knows only IPv4 reaches nothing there.
//! Where the machine has a route over IPv6, one socket serves both: the I/O loop waits on one
//! either way. Everywhere else it is an IPv4 socket, as it would be without this.

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, SocketAddrV6, UdpSocket};

use socket2::{Domain, Protocol, Socket, Type};

use crate::error::{SocketRole, SocketSetupError, SocketSetupStep};
use crate::peer_connection::get_local_ip;

/// A socket for one connection, and where the SFU may reach it.
#[derive(Debug)]
pub struct MediaSocket {
    pub socket: UdpSocket,
    /// The address ICE offers for IPv4. Only missing if the socket has no IPv4.
    pub ipv4: Option<SocketAddr>,
    /// The address ICE offers for IPv6, if the socket has it.
    pub ipv6: Option<SocketAddr>,
}

impl MediaSocket {
    /// Bind a socket for every IP version this machine has a route for.
    ///
    /// # Errors
    ///
    /// Returns an error if no socket can be bound, or its address cannot be read.
    pub fn bind(role: SocketRole) -> Result<Self, SocketSetupError> {
        Self::bind_for(role, get_local_ip(), local_ipv6())
    }

    /// [`Self::bind`] on a machine whose routes start at `ipv4` and `ipv6`.
    fn bind_for(
        role: SocketRole,
        ipv4: Option<IpAddr>,
        ipv6: Option<IpAddr>,
    ) -> Result<Self, SocketSetupError> {
        let failed = |step| move |source| SocketSetupError { role, step, source };
        let (socket, ipv4, ipv6) = match (bind_both(), ipv4, ipv6) {
            (Ok(socket), ipv4, Some(_)) => (socket, ipv4, ipv6),
            // OpenBSD has no socket for both.
            (Err(error), None, Some(_)) => {
                tracing::debug!(%error, "no socket for both IP versions; using IPv6");
                let socket = UdpSocket::bind((Ipv6Addr::UNSPECIFIED, 0));
                (socket.map_err(failed(SocketSetupStep::Bind))?, None, ipv6)
            }
            (_, ipv4, _) => {
                let socket = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0));
                // With no route at all there is still this machine itself.
                let ipv4 = ipv4.unwrap_or(IpAddr::V4(Ipv4Addr::LOCALHOST));
                (socket.map_err(failed(SocketSetupStep::Bind))?, Some(ipv4), None)
            }
        };
        let port = socket
            .local_addr()
            .map_err(failed(SocketSetupStep::LocalAddr))?
            .port();
        let at = |ip| SocketAddr::new(ip, port);
        Ok(Self {
            socket,
            ipv4: ipv4.map(at),
            ipv6: ipv6.map(at),
        })
    }
}

/// A socket that sends and receives over both IP versions.
fn bind_both() -> std::io::Result<UdpSocket> {
    let socket = Socket::new(Domain::IPV6, Type::DGRAM, Some(Protocol::UDP))?;
    socket.set_only_v6(false)?;
    socket.bind(&SocketAddr::from((Ipv6Addr::UNSPECIFIED, 0)).into())?;
    Ok(socket.into())
}

/// The IPv6 address this machine reaches the internet from, if it does.
pub(crate) fn local_ipv6() -> Option<IpAddr> {
    let socket = UdpSocket::bind((Ipv6Addr::UNSPECIFIED, 0)).ok()?;
    // Only looks the route up; nothing is sent.
    socket.connect("[2001:4860:4860::8888]:80").ok()?;
    socket.local_addr().ok().map(|address| address.ip())
}

/// The address this machine reaches the internet from, which tells one network from another.
/// IPv4 where there is some: an IPv6 address may change on the same network, for privacy.
pub(crate) fn route_address() -> Option<IpAddr> {
    get_local_ip().or_else(local_ipv6)
}

/// `to`, as a socket for both IP versions wants it named.
#[must_use]
pub const fn named_for_both(to: SocketAddr) -> SocketAddr {
    match to {
        SocketAddr::V4(to) => SocketAddr::V6(SocketAddrV6::new(
            to.ip().to_ipv6_mapped(),
            to.port(),
            0,
            0,
        )),
        SocketAddr::V6(_) => to,
    }
}

/// `from`, by its own IP version, whatever kind of socket named it.
#[must_use]
pub const fn by_its_own_version(from: SocketAddr) -> SocketAddr {
    SocketAddr::new(from.ip().to_canonical(), from.port())
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, UdpSocket};
    use std::time::Duration;

    use super::{MediaSocket, bind_both, by_its_own_version, named_for_both};
    use crate::error::SocketRole;
    use crate::socket_reader::SocketReader;

    const IPV4: IpAddr = IpAddr::V4(Ipv4Addr::new(192, 0, 2, 7));
    const IPV6: IpAddr = IpAddr::V6(Ipv6Addr::new(0x2001, 0xdb8, 0, 0, 0, 0, 0, 7));

    fn bind(ipv4: Option<IpAddr>, ipv6: Option<IpAddr>) -> MediaSocket {
        MediaSocket::bind_for(SocketRole::Publisher, ipv4, ipv6).expect("binds")
    }

    #[test]
    fn without_ipv6_it_is_the_ipv4_socket_it_always_was() {
        let bound = bind(Some(IPV4), None);
        let address = bound.socket.local_addr().expect("address");
        assert!(address.is_ipv4());
        assert_eq!(bound.ipv4, Some(SocketAddr::new(IPV4, address.port())));
        assert_eq!(bound.ipv6, None);
    }

    #[test]
    fn with_no_route_it_offers_this_machine() {
        let bound = bind(None, None);
        assert_eq!(bound.ipv4.map(|a| a.ip()), Some(Ipv4Addr::LOCALHOST.into()));
    }

    #[test]
    fn with_both_one_socket_offers_both() {
        if bind_both().is_err() {
            return; // This system has no IPv6, or no socket for both.
        }
        let bound = bind(Some(IPV4), Some(IPV6));
        let port = bound.socket.local_addr().expect("address").port();
        assert_eq!(bound.ipv4, Some(SocketAddr::new(IPV4, port)));
        assert_eq!(bound.ipv6, Some(SocketAddr::new(IPV6, port)));
        assert_eq!(bind(None, Some(IPV6)).ipv4, None);
    }

    /// ICE knows the SFU by its plain address, so that is how its datagrams must be named.
    #[test]
    fn a_socket_for_both_talks_to_either() {
        let Ok(both) = bind_both() else { return };
        let port = both.local_addr().expect("address").port();
        let mut buf = [0; 16];
        for local in [IpAddr::V4(Ipv4Addr::LOCALHOST), Ipv6Addr::LOCALHOST.into()] {
            let sfu = UdpSocket::bind((local, 0)).expect("bind");
            let timeout = Some(Duration::from_secs(5));
            sfu.set_read_timeout(timeout).expect("timeout");
            let sfu_address = sfu.local_addr().expect("address");
            both.send_to(b"hello", named_for_both(sfu_address)).expect("send");
            assert_eq!(sfu.recv(&mut buf).expect("arrives"), 5);
            sfu.send_to(b"back", (local, port)).expect("send");
            let got = SocketReader::new(&both).wait(&mut buf, Duration::from_secs(5));
            let got = got.expect("wait").expect("a datagram");
            assert_eq!(got.source, sfu_address);
        }
    }

    #[test]
    fn addresses_are_named_both_ways() {
        let plain = SocketAddr::new(IPV4, 7882);
        let mapped = named_for_both(plain);
        assert_eq!(mapped.to_string(), "[::ffff:192.0.2.7]:7882");
        assert_eq!(by_its_own_version(mapped), plain);
        let ipv6 = SocketAddr::new(IPV6, 7882);
        assert_eq!(named_for_both(ipv6), ipv6);
        assert_eq!(by_its_own_version(ipv6), ipv6);
    }
}
