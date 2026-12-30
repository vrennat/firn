//! One explicitly paired private tunnel. Numeric addresses only. The OS route
//! lookup sends no packets. The platform pins both sockets to that interface.
use std::net::{Ipv4Addr, SocketAddrV4, TcpStream};

use super::{ANSWER, Failure, PORT, Tcp, call, from_here_to};
use crate::net::{Role, tailscale_address};

#[cfg(target_os = "macos")]
mod macos;
#[cfg(target_os = "macos")]
use macos as platform;
#[cfg(target_os = "windows")]
mod windows;
#[cfg(target_os = "windows")]
use windows as platform;

#[cfg(not(any(target_os = "macos", target_os = "windows")))]
mod platform {
    use super::*;
    pub(super) fn interface(_: Ipv4Addr) -> Option<u32> {
        None
    }
    pub(super) fn listen(_: Route, _: u16) -> std::io::Result<std::net::TcpListener> {
        Err(std::io::ErrorKind::Unsupported.into())
    }
    pub(super) fn connect(_: Route, _: u16, _: std::time::Duration) -> std::io::Result<TcpStream> {
        Err(std::io::ErrorKind::Unsupported.into())
    }
}

pub(super) const LOST: &str = "Tailscale route changed. Disconnect and try again.";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Route {
    local: Ipv4Addr,
    peer: Ipv4Addr,
    interface: u32,
}

#[cfg(test)]
thread_local! {
    // A single failed probe on this worker. The next one would succeed.
    static FLAP: std::cell::Cell<Option<usize>> = const { std::cell::Cell::new(None) };
}

impl Route {
    #[cfg(test)]
    pub(super) fn loopback() -> Self {
        Self {
            local: Ipv4Addr::LOCALHOST,
            peer: Ipv4Addr::LOCALHOST,
            interface: 0,
        }
    }

    #[cfg(test)]
    pub(super) fn fail_once(after: usize) {
        FLAP.set(Some(after));
    }

    fn find(peer: Ipv4Addr) -> Option<Self> {
        Self::resolve(peer, from_here_to, platform::interface)
    }

    fn resolve(
        peer: Ipv4Addr,
        source: impl FnOnce(SocketAddrV4) -> Option<Ipv4Addr>,
        interface: impl FnOnce(Ipv4Addr) -> Option<u32>,
    ) -> Option<Self> {
        if !tailscale_address(peer) {
            return None;
        }
        let local = source(SocketAddrV4::new(peer, PORT))?;
        if local == peer || !tailscale_address(local) {
            return None;
        }
        let interface = interface(local).filter(|index| *index != 0)?;
        Some(Self {
            local,
            peer,
            interface,
        })
    }

    pub(super) fn current(self) -> bool {
        #[cfg(test)]
        if self == Self::loopback()
            && let Some(left) = FLAP.get()
        {
            FLAP.set(Some(left.wrapping_sub(1)));
            return left != 0;
        }
        Self::find(self.peer) == Some(self)
    }

    pub(super) fn permits(self, local: Ipv4Addr, from: Ipv4Addr) -> bool {
        local == self.local && from == self.peer
    }

    pub(super) fn matches(self, stream: &TcpStream) -> std::io::Result<bool> {
        Ok(stream.local_addr()?.ip() == self.local && stream.peer_addr()?.ip() == self.peer)
    }

    pub(super) fn dial(
        self,
        connect: impl FnOnce() -> std::io::Result<TcpStream>,
    ) -> Result<TcpStream, Failure> {
        if !self.current() {
            return Err(Failure::RouteLost);
        }
        // A failed dial can itself be the first sign of a route change.
        // The peer can also hang up before peer_addr succeeds. Check that
        // error against the actual route like any other setup failure.
        let checked = connect().and_then(|stream| {
            let matched = self.matches(&stream)?;
            Ok((stream, matched))
        });
        match checked {
            Ok((stream, true)) if self.current() => Ok(stream),
            Ok(_) => Err(Failure::RouteLost),
            Err(e) if self.binding_lost(&e) => Err(Failure::RouteLost),
            Err(_) => Err(Failure::Retry(
                "Waiting for the Tailscale host. Check the address and permissions.",
            )),
        }
    }

    pub(super) fn binding_lost(self, error: &std::io::Error) -> bool {
        // Windows also checks the interface inside bind. Honor that failure
        // even if a fresh route lookup would already succeed again.
        error.kind() == std::io::ErrorKind::AddrNotAvailable || !self.current()
    }
}

impl Tcp {
    pub(crate) fn tailscale(role: Role, peer: Ipv4Addr) -> Result<Self, String> {
        let route = Route::find(peer)
            .ok_or("Check Tailscale is on and use your friend’s Tailscale IPv4.")?;
        match role {
            Role::Host => {
                let listener = platform::listen(route, PORT).map_err(|e| {
                    if route.binding_lost(&e) {
                        LOST
                    } else {
                        "Can’t host on Tailscale. Check for another game."
                    }
                })?;
                if listener.local_addr().ok() != Some(SocketAddrV4::new(route.local, PORT).into())
                    || !route.current()
                {
                    return Err(LOST.into());
                }
                Self::serve(listener, route.local, Some(route)).map(|(tcp, _)| tcp)
            }
            Role::Join => Self::start(Some(route), move |shared| {
                call(
                    || route.dial(|| platform::connect(route, PORT, ANSWER)),
                    shared,
                )
            }),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::net::Way;

    #[test]
    fn only_a_single_numeric_tailscale_peer_can_be_requested() {
        for address in [
            "",
            "host.name",
            "127.0.0.1",
            "10.0.0.1",
            "172.16.0.2",
            "192.168.1.2",
            "0.0.0.0",
            "8.8.8.8",
            "100.63.255.255",
            "100.128.0.1",
            "100.64.0.0",
            "100.127.255.255",
            "100.100.100.100",
            "100.78.1.2:47811",
            "::ffff:100.78.1.2",
        ] {
            assert!(Way::tailscale(Role::Host, address).is_err(), "{address}");
            assert!(Way::tailscale(Role::Join, address).is_err(), "{address}");
        }
        for address in ["100.64.0.1", "100.127.255.254"] {
            assert!(!Way::tailscale(Role::Host, address).unwrap().guest());
            assert!(Way::tailscale(Role::Join, address).unwrap().guest());
        }
    }

    #[test]
    fn source_interface_and_both_endpoints_must_match() {
        let local = Ipv4Addr::new(100, 77, 2, 3);
        let peer = Ipv4Addr::new(100, 102, 3, 4);
        let other = Ipv4Addr::new(100, 102, 3, 5);
        let source = |at| {
            assert_eq!(at, SocketAddrV4::new(peer, PORT));
            Some(local)
        };
        let route = Route::resolve(peer, source, |ip| (ip == local).then_some(12)).unwrap();
        assert!(route.permits(local, peer));
        assert!(!route.permits(local, other));
        assert!(!route.permits(other, peer));
        assert_ne!(Some(route), Route::resolve(peer, source, |_| Some(13)));
        assert_ne!(
            Some(route),
            Route::resolve(peer, |_| Some(other), |_| Some(12))
        );
        assert!(Route::resolve(peer, source, |_| None).is_none());
        assert!(Route::resolve(peer, source, |_| Some(0)).is_none());
        for rejected in [
            None,
            Some(peer),
            Some(Ipv4Addr::LOCALHOST),
            Some(Ipv4Addr::new(192, 168, 1, 3)),
        ] {
            assert!(Route::resolve(peer, |_| rejected, |_| unreachable!()).is_none());
        }
        assert!(
            Route::resolve(
                Ipv4Addr::UNSPECIFIED,
                |_| unreachable!(),
                |_| unreachable!()
            )
            .is_none()
        );
    }
}
