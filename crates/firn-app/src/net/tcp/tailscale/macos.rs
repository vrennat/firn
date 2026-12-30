//! Identify the tunnel by its live interface addresses. A CGNAT source
//! alone could just be the ISP. Tailscale's IPv6 assignment must be on
//! the very same point-to-point utun. We never invoke the Tailscale app.
use std::{
    ffi::CStr,
    io,
    mem::size_of,
    net::{IpAddr, Ipv4Addr, Ipv6Addr, TcpListener, TcpStream},
    os::fd::{AsRawFd, FromRawFd, OwnedFd},
    time::Duration,
};

use super::Route;

struct Address {
    index: u32,
    tunnel: bool,
    ip: IpAddr,
}

fn select(local: Ipv4Addr, entries: &[Address]) -> Option<u32> {
    let mut owners = entries.iter().filter(|a| a.ip == local);
    let own = owners.next()?;
    if !own.tunnel || own.index == 0 || owners.next().is_some() {
        return None;
    }
    let paired = entries.iter().any(|a| {
        a.index == own.index
            && a.tunnel
            && matches!(a.ip, IpAddr::V6(ip) if ip.segments()[..3] == [0xfd7a, 0x115c, 0xa1e0])
    });
    paired.then_some(own.index)
}

/// # Safety
/// `addr` must point to a readable Darwin sockaddr header and its advertised
/// payload, as returned by getifaddrs. No additional alignment is required.
unsafe fn interface_ip(addr: *const libc::sockaddr) -> Option<IpAddr> {
    use std::ptr::addr_of;

    // SAFETY: only the two header bytes and the matching family's address
    // bytes are read. The OS can pack these records on byte boundaries.
    // Never form an aligned reference or copy unspecified padding.
    unsafe {
        let len = usize::from(addr_of!((*addr).sa_len).read_unaligned());
        if len < 2 {
            return None;
        }
        match i32::from(addr_of!((*addr).sa_family).read_unaligned()) {
            libc::AF_INET if len >= size_of::<libc::sockaddr_in>() => {
                let v4 = addr.cast::<libc::sockaddr_in>();
                let raw = addr_of!((*v4).sin_addr.s_addr).read_unaligned();
                Some(IpAddr::V4(Ipv4Addr::from(raw.to_ne_bytes())))
            }
            libc::AF_INET6 if len >= size_of::<libc::sockaddr_in6>() => {
                let v6 = addr.cast::<libc::sockaddr_in6>();
                let raw = addr_of!((*v6).sin6_addr.s6_addr).read_unaligned();
                Some(IpAddr::V6(Ipv6Addr::from(raw)))
            }
            _ => None,
        }
    }
}

pub(super) fn interface(local: Ipv4Addr) -> Option<u32> {
    let mut list = std::ptr::null_mut();
    let mut entries = Vec::new();
    // SAFETY: getifaddrs owns the linked list until the matching free.
    // Inspect only an address of the advertised family and length. Names
    // are NUL-terminated by the OS. Only copied values leave this block.
    unsafe {
        if libc::getifaddrs(&mut list) != 0 {
            return None;
        }
        let mut next = list;
        while !next.is_null() {
            let item = &*next;
            next = item.ifa_next;
            if item.ifa_addr.is_null() || item.ifa_name.is_null() {
                continue;
            }
            let Some(ip) = interface_ip(item.ifa_addr) else {
                continue;
            };
            let name = CStr::from_ptr(item.ifa_name).to_bytes();
            let flags = (libc::IFF_UP | libc::IFF_RUNNING | libc::IFF_POINTOPOINT) as u32;
            let tunnel = item.ifa_flags & flags == flags
                && name
                    .strip_prefix(b"utun")
                    .is_some_and(|id| !id.is_empty() && id.iter().all(u8::is_ascii_digit));
            entries.push(Address {
                index: libc::if_nametoindex(item.ifa_name),
                tunnel,
                ip,
            });
        }
        libc::freeifaddrs(list);
    }
    select(local, &entries)
}

fn address(ip: Ipv4Addr, port: u16) -> libc::sockaddr_in {
    libc::sockaddr_in {
        sin_len: size_of::<libc::sockaddr_in>() as u8,
        sin_family: libc::AF_INET as u8,
        sin_port: port.to_be(),
        sin_addr: libc::in_addr {
            s_addr: u32::from_ne_bytes(ip.octets()),
        },
        sin_zero: [0; 8],
    }
}

fn check(rc: libc::c_int) -> io::Result<libc::c_int> {
    if rc < 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(rc)
    }
}

// std's connect_timeout cannot bind the source first. Pin the interface
// before bind on both paths so a changed route cannot move a connection.
fn bound(route: Route, port: u16) -> io::Result<OwnedFd> {
    let local = address(route.local, port);
    // SAFETY: socket returns a fresh descriptor, owned exactly once.
    // The integers and IPv4 sockaddr outlive their calls and all sizes
    // match the corresponding C types. Errors drop the descriptor.
    unsafe {
        let raw = check(libc::socket(libc::AF_INET, libc::SOCK_STREAM, 0))?;
        let fd = OwnedFd::from_raw_fd(raw);
        check(libc::fcntl(raw, libc::F_SETFD, libc::FD_CLOEXEC))?;
        for (level, option, value) in [
            (libc::IPPROTO_IP, libc::IP_BOUND_IF, route.interface),
            (libc::SOL_SOCKET, libc::SO_NOSIGPIPE, 1),
        ] {
            check(libc::setsockopt(
                raw,
                level,
                option,
                std::ptr::from_ref(&value).cast(),
                size_of::<u32>() as libc::socklen_t,
            ))?;
        }
        check(libc::bind(
            raw,
            std::ptr::from_ref(&local).cast(),
            local.sin_len.into(),
        ))?;
        Ok(fd)
    }
}

pub(super) fn listen(route: Route, port: u16) -> io::Result<TcpListener> {
    let fd = bound(route, port)?;
    // SAFETY: fd is still owned and bound to a single local IPv4 address.
    check(unsafe { libc::listen(fd.as_raw_fd(), 8) })?;
    Ok(fd.into())
}

pub(super) fn connect(route: Route, port: u16, timeout: Duration) -> io::Result<TcpStream> {
    let stream = TcpStream::from(bound(route, 0)?);
    stream.set_nonblocking(true)?;
    let remote = address(route.peer, port);
    let fd = stream.as_raw_fd();
    // SAFETY: stream owns fd and remote is an initialized IPv4 sockaddr.
    let status = check(unsafe {
        libc::connect(
            fd,
            std::ptr::from_ref(&remote).cast(),
            remote.sin_len.into(),
        )
    });
    if let Err(e) = status {
        if e.raw_os_error() != Some(libc::EINPROGRESS) {
            return Err(e);
        }
        let mut ready = libc::pollfd {
            fd,
            events: libc::POLLOUT,
            revents: 0,
        };
        let millis = timeout.as_millis().min(i32::MAX as u128) as i32;
        // SAFETY: poll receives one writable entry for the live socket.
        if check(unsafe { libc::poll(&mut ready, 1, millis) })? == 0 {
            return Err(io::ErrorKind::TimedOut.into());
        }
        if let Some(e) = stream.take_error()? {
            return Err(e);
        }
    }
    Ok(stream)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn packed_interface_addresses_need_no_alignment_and_reject_short_records() {
        use std::mem::offset_of;
        #[repr(align(4))]
        struct Bytes([u8; 1 + size_of::<libc::sockaddr_in6>()]);
        let mut storage = Bytes([0; 1 + size_of::<libc::sockaddr_in6>()]);
        let bytes = &mut storage.0[1..];
        assert!(!bytes.as_ptr().cast::<libc::sockaddr_in>().is_aligned());
        assert!(!bytes.as_ptr().cast::<libc::sockaddr_in6>().is_aligned());
        let v4 = Ipv4Addr::new(100, 73, 1, 2);
        let v6: Ipv6Addr = "fd7a:115c:a1e0::123".parse().unwrap();
        let mut check = |family: i32, size: usize, offset: usize, raw: &[u8], ip| {
            bytes[1] = family as u8;
            bytes[offset..offset + raw.len()].copy_from_slice(raw);
            for len in [0, 1, size - 1, size] {
                bytes[0] = len as u8;
                // SAFETY: initialized storage covers both families and the full header.
                let parsed = unsafe { interface_ip(bytes.as_ptr().cast()) };
                assert_eq!(parsed, (len == size).then_some(ip));
            }
        };
        check(
            libc::AF_INET,
            size_of::<libc::sockaddr_in>(),
            offset_of!(libc::sockaddr_in, sin_addr),
            &v4.octets(),
            IpAddr::V4(v4),
        );
        check(
            libc::AF_INET6,
            size_of::<libc::sockaddr_in6>(),
            offset_of!(libc::sockaddr_in6, sin6_addr),
            &v6.octets(),
            IpAddr::V6(v6),
        );
    }

    #[test]
    fn a_shared_range_address_needs_a_unique_live_tailscale_tunnel() {
        let local = Ipv4Addr::new(100, 73, 1, 2);
        let own = || Address {
            index: 5,
            tunnel: true,
            ip: local.into(),
        };
        let v6 = || Address {
            index: 5,
            tunnel: true,
            ip: "fd7a:115c:a1e0::123".parse().unwrap(),
        };
        assert_eq!(select(local, &[v6(), own()]), Some(5));
        assert_eq!(select(local, &[own()]), None);
        assert_eq!(select(local, &[own(), v6(), own()]), None);
        assert_eq!(select(local, &[own(), Address { index: 6, ..v6() }]), None);
        assert_eq!(
            select(
                local,
                &[
                    Address {
                        tunnel: false,
                        ..own()
                    },
                    v6()
                ]
            ),
            None
        );
        assert_eq!(
            select(
                local,
                &[
                    own(),
                    Address {
                        ip: "fd00::1".parse().unwrap(),
                        ..v6()
                    }
                ]
            ),
            None
        );
    }

    #[test]
    fn native_sockets_use_only_the_bound_address_and_interface() {
        // Exercise the Darwin socket calls on loopback, independently of
        // discovery. The production resolver refuses loopback and self.
        // SAFETY: the interface name is a terminated static C string.
        let interface = unsafe { libc::if_nametoindex(c"lo0".as_ptr()) };
        assert_ne!(interface, 0);
        let route = Route {
            local: Ipv4Addr::LOCALHOST,
            peer: Ipv4Addr::LOCALHOST,
            interface,
        };
        let host = listen(route, 0).unwrap();
        let at = host.local_addr().unwrap();
        assert_eq!(at.ip(), route.local);
        let client = connect(route, at.port(), Duration::from_secs(1)).unwrap();
        host.set_nonblocking(true).unwrap();
        // Darwin can complete the dial just before queuing the server end.
        let until = std::time::Instant::now() + Duration::from_secs(1);
        let server = loop {
            match host.accept() {
                Ok((server, _)) => break server,
                Err(e)
                    if e.kind() == io::ErrorKind::WouldBlock
                        && std::time::Instant::now() < until =>
                {
                    std::thread::sleep(Duration::from_millis(1));
                }
                Err(e) => panic!("loopback accept failed: {e}"),
            }
        };
        assert!(route.matches(&client).unwrap() && route.matches(&server).unwrap());
        let wrong = Route {
            peer: Ipv4Addr::new(100, 74, 1, 2),
            ..route
        };
        assert!(!wrong.matches(&server).unwrap());
        assert!(
            listen(
                Route {
                    interface: u32::MAX,
                    ..route
                },
                0
            )
            .is_err()
        );
    }
}
