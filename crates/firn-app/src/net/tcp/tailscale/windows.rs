//! Restrict TCP to the Tailscale adapter. IP_UNICAST_IF selects the outgoing
//! interface. The exact address bind also restricts reception on Windows'
//! strong host model. Refuse connected adapters that would defeat that check.

use std::{
    io::{self, Error, ErrorKind},
    net::{Ipv4Addr, TcpListener, TcpStream},
    os::windows::io::{AsRawSocket, FromRawSocket, OwnedSocket},
    ptr,
    sync::OnceLock,
    time::Duration,
};
use windows_sys::Win32::{
    NetworkManagement::{
        IpHelper::{
            FreeMibTable, GetIfEntry2, GetIpInterfaceTable, GetUnicastIpAddressTable,
            IF_TYPE_PROP_VIRTUAL, IF_TYPE_SOFTWARE_LOOPBACK, MIB_IF_ROW2, MIB_IPINTERFACE_ROW,
            MIB_UNICASTIPADDRESS_ROW,
        },
        Ndis::IfOperStatusUp,
    },
    Networking::WinSock as ws,
};

use super::{Route, tailscale_address};

fn address(ip: Ipv4Addr, port: u16) -> ws::SOCKADDR_IN {
    let mut addr = ws::SOCKADDR_IN {
        sin_family: ws::AF_INET,
        sin_port: port.to_be(),
        ..Default::default()
    };
    addr.sin_addr.S_un.S_addr = u32::from_ne_bytes(ip.octets());
    addr
}

fn owner(rows: &[MIB_UNICASTIPADDRESS_ROW], local: Ipv4Addr) -> Option<u32> {
    let mut matches = rows.iter().filter(|row| {
        // SAFETY: the table is requested for IPv4 only. S_addr is the
        // four bytes of the IPv4 union viewed as a native integer.
        unsafe {
            row.Address.si_family == ws::AF_INET
                && row.Address.Ipv4.sin_addr.S_un.S_addr.to_ne_bytes() == local.octets()
        }
    });
    let row = matches.next()?;
    (matches.next().is_none()
        && row.InterfaceIndex != 0
        && !row.SkipAsSource
        && row.DadState == ws::IpDadStatePreferred)
        .then_some(row.InterfaceIndex)
}

fn tailscale(adapter: &MIB_IF_ROW2) -> bool {
    let named = |field: &[u16], name: &str| {
        field
            .iter()
            .copied()
            .take_while(|&c| c != 0)
            .eq(name.encode_utf16())
    };
    adapter.OperStatus == IfOperStatusUp
        && adapter.Type == IF_TYPE_PROP_VIRTUAL
        && named(&adapter.Alias, "Tailscale")
        && named(&adapter.Description, "Tailscale Tunnel")
}

fn adapter(index: u32) -> Option<MIB_IF_ROW2> {
    let mut row = MIB_IF_ROW2 {
        InterfaceIndex: index,
        ..Default::default()
    };
    // SAFETY: the zero LUID selects lookup by index and the output is sized by the SDK.
    (unsafe { GetIfEntry2(&mut row) } == 0).then_some(row)
}

fn strong_receive(
    rows: &[MIB_IPINTERFACE_ROW],
    index: u32,
    loopback: impl Fn(u32) -> bool,
) -> bool {
    rows.iter()
        .any(|row| row.InterfaceIndex == index && row.Connected)
        && rows.iter().all(|row| {
            // A different connected interface with weak-host reception could
            // accept packets addressed to our tunnel. Local loopback cannot
            // receive traffic from outside this machine.
            row.InterfaceIndex == index
                || !row.Connected
                || !row.WeakHostReceive
                || loopback(row.InterfaceIndex)
        })
}

pub(super) fn interface(local: Ipv4Addr) -> Option<u32> {
    if !tailscale_address(local) {
        return None;
    }
    // SAFETY: both IP Helper calls return a contiguous variable-sized table
    // owned by Windows. Use the SDK field offset (there can be padding),
    // borrow exactly NumEntries initialized rows, and free each table once.
    // No references into either table survive its respective call.
    unsafe {
        let mut ips = ptr::null_mut();
        if GetUnicastIpAddressTable(ws::AF_INET, &mut ips) != 0 || ips.is_null() {
            return None;
        }
        let rows = ptr::addr_of!((*ips).Table).cast();
        let index = owner(
            std::slice::from_raw_parts(rows, (*ips).NumEntries as usize),
            local,
        );
        FreeMibTable(ips.cast());
        let index = index?;
        if !tailscale(&adapter(index)?) {
            return None;
        }
        let mut interfaces = ptr::null_mut();
        if GetIpInterfaceTable(ws::AF_INET, &mut interfaces) != 0 || interfaces.is_null() {
            return None;
        }
        let rows = ptr::addr_of!((*interfaces).Table).cast();
        let rows = std::slice::from_raw_parts(rows, (*interfaces).NumEntries as usize);
        let ok = strong_receive(rows, index, |other| {
            adapter(other).is_some_and(|a| a.Type == IF_TYPE_SOFTWARE_LOOPBACK)
        });
        FreeMibTable(interfaces.cast());
        ok.then_some(index)
    }
}

fn last_error() -> Error {
    // SAFETY: called immediately after a failed Winsock operation on the same thread.
    Error::from_raw_os_error(unsafe { ws::WSAGetLastError() })
}

fn checked(result: i32) -> io::Result<()> {
    if result == ws::SOCKET_ERROR {
        Err(last_error())
    } else {
        Ok(())
    }
}

fn bound(route: Route, port: u16) -> io::Result<OwnedSocket> {
    if route.peer == route.local
        || !tailscale_address(route.peer)
        || interface(route.local) != Some(route.interface)
    {
        return Err(ErrorKind::AddrNotAvailable.into());
    }
    // Keep one Winsock reference alive for the lifetime of this process.
    static START: OnceLock<i32> = OnceLock::new();
    // SAFETY: WSADATA has space for the complete Winsock 2.2 response.
    let status =
        *START.get_or_init(|| unsafe { ws::WSAStartup(0x0202, &mut ws::WSADATA::default()) });
    if status != 0 {
        return Err(Error::from_raw_os_error(status));
    }
    let local = address(route.local, port);
    // SAFETY: create a non-inheritable IPv4 TCP socket with no custom
    // provider. Transfer ownership once. All later errors drop the socket.
    let raw = unsafe {
        ws::WSASocketW(
            ws::AF_INET.into(),
            ws::SOCK_STREAM,
            ws::IPPROTO_TCP,
            ptr::null(),
            0,
            ws::WSA_FLAG_OVERLAPPED | ws::WSA_FLAG_NO_HANDLE_INHERIT,
        )
    };
    if raw == ws::INVALID_SOCKET {
        return Err(last_error());
    }
    // SAFETY: raw is valid and has no other owner. Both Winsock options take
    // a 32-bit value. Only the IPv4 interface index uses network byte order.
    // All pointers are read synchronously while their values are alive.
    unsafe {
        let socket = OwnedSocket::from_raw_socket(raw as _);
        for (level, key, value) in [
            (ws::SOL_SOCKET, ws::SO_EXCLUSIVEADDRUSE, 1u32),
            (ws::IPPROTO_IP, ws::IP_UNICAST_IF, route.interface.to_be()),
        ] {
            checked(ws::setsockopt(
                raw,
                level,
                key,
                ptr::from_ref(&value).cast(),
                size_of_val(&value) as i32,
            ))?;
        }
        checked(ws::bind(
            raw,
            ptr::from_ref(&local).cast(),
            size_of_val(&local) as i32,
        ))?;
        Ok(socket)
    }
}

pub(super) fn listen(route: Route, port: u16) -> io::Result<TcpListener> {
    let socket = bound(route, port)?;
    // SAFETY: this is a bound, live, owned TCP socket.
    checked(unsafe { ws::listen(socket.as_raw_socket() as _, 8) })?;
    Ok(socket.into())
}

pub(super) fn connect(route: Route, port: u16, timeout: Duration) -> io::Result<TcpStream> {
    if timeout.is_zero() {
        return Err(ErrorKind::TimedOut.into());
    }
    dial(bound(route, 0)?, address(route.peer, port), timeout)
}

fn dial(socket: OwnedSocket, peer: ws::SOCKADDR_IN, timeout: Duration) -> io::Result<TcpStream> {
    let stream = TcpStream::from(socket);
    let raw = stream.as_raw_socket() as ws::SOCKET;
    stream.set_nonblocking(true)?;
    // SAFETY: peer is a complete IPv4 address and the socket is alive throughout.
    let result =
        unsafe { ws::connect(raw, ptr::from_ref(&peer).cast(), size_of_val(&peer) as i32) };
    if result == ws::SOCKET_ERROR {
        let err = last_error();
        if err.raw_os_error() != Some(ws::WSAEWOULDBLOCK) {
            return Err(err);
        }
        let mut write = ws::FD_SET {
            fd_count: 1,
            ..Default::default()
        };
        write.fd_array[0] = raw;
        let mut except = write;
        let wait = ws::TIMEVAL {
            tv_sec: timeout.as_secs().try_into().unwrap_or(i32::MAX),
            tv_usec: timeout.subsec_micros() as i32,
        };
        // SAFETY: both one-entry sets are distinct writable SDK structures.
        // Winsock ignores nfds. A failed connection signals the exception set.
        let ready = unsafe { ws::select(0, ptr::null_mut(), &mut write, &mut except, &wait) };
        checked(ready)?;
        if ready == 0 {
            return Err(ErrorKind::TimedOut.into());
        }
        if let Some(err) = stream.take_error()? {
            return Err(err);
        }
        if write.fd_count != 1 || except.fd_count != 0 {
            return Err(ErrorKind::ConnectionRefused.into());
        }
    }
    stream.set_nonblocking(false)?;
    Ok(stream)
}

#[cfg(test)]
mod tests {
    use super::*;

    const IP: Ipv4Addr = Ipv4Addr::new(100, 71, 23, 9);

    #[test]
    fn sockaddr_uses_network_bytes_and_native_family() {
        let addr = address(IP, 0x1234);
        assert_eq!(addr.sin_family, ws::AF_INET);
        assert_eq!(addr.sin_port.to_ne_bytes(), [0x12, 0x34]);
        // SAFETY: address initialized the S_addr member.
        assert_eq!(
            unsafe { addr.sin_addr.S_un.S_addr }.to_ne_bytes(),
            IP.octets()
        );
    }

    #[test]
    fn one_usable_owner_only() {
        let row = MIB_UNICASTIPADDRESS_ROW {
            Address: ws::SOCKADDR_INET {
                Ipv4: address(IP, 0),
            },
            InterfaceIndex: 7,
            DadState: ws::IpDadStatePreferred,
            ..Default::default()
        };
        assert_eq!(owner(&[row], IP), Some(7));
        assert_eq!(owner(&[row], Ipv4Addr::LOCALHOST), None);
        let duplicate = MIB_UNICASTIPADDRESS_ROW {
            InterfaceIndex: 8,
            ..row
        };
        assert_eq!(owner(&[row, duplicate], IP), None);
        for unusable in [
            MIB_UNICASTIPADDRESS_ROW {
                InterfaceIndex: 0,
                ..row
            },
            MIB_UNICASTIPADDRESS_ROW {
                SkipAsSource: true,
                ..row
            },
            MIB_UNICASTIPADDRESS_ROW {
                DadState: ws::IpDadStateTentative,
                ..row
            },
        ] {
            assert_eq!(owner(&[unusable], IP), None);
        }
    }

    #[test]
    fn adapter_must_match_all_fields() {
        let mut row = MIB_IF_ROW2 {
            Type: IF_TYPE_PROP_VIRTUAL,
            OperStatus: IfOperStatusUp,
            ..Default::default()
        };
        for (field, name) in [
            (&mut row.Alias, "Tailscale"),
            (&mut row.Description, "Tailscale Tunnel"),
        ] {
            for (unit, c) in field.iter_mut().zip(name.encode_utf16()) {
                *unit = c;
            }
        }
        assert!(tailscale(&row));
        assert!(!tailscale(&MIB_IF_ROW2 {
            OperStatus: 0,
            ..row
        }));
        assert!(!tailscale(&MIB_IF_ROW2 { Type: 0, ..row }));
        row.Description[0] = 0;
        assert!(!tailscale(&row));
        row.Description[0] = u16::from(b'T');
        row.Alias[9] = u16::from(b'2');
        assert!(!tailscale(&row));
    }

    #[test]
    fn reject_other_connected_weak_receivers_except_loopback() {
        let tunnel = MIB_IPINTERFACE_ROW {
            InterfaceIndex: 7,
            Connected: true,
            ..Default::default()
        };
        let weak = MIB_IPINTERFACE_ROW {
            InterfaceIndex: 8,
            WeakHostReceive: true,
            ..tunnel
        };
        assert!(strong_receive(&[tunnel], 7, |_| false));
        assert!(!strong_receive(&[], 7, |_| false));
        assert!(!strong_receive(&[tunnel, weak], 7, |_| false));
        assert!(strong_receive(&[tunnel, weak], 7, |i| i == 8));
        let off = MIB_IPINTERFACE_ROW {
            Connected: false,
            ..weak
        };
        assert!(strong_receive(&[tunnel, off], 7, |_| false));
    }
}
