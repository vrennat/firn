//! WinHTTP owns the TLS handshake, certificate checks and WebSocket framing.
//! The room worker writes. One reader waits for messages, so an idle invite
//! never holds up the worker's send loop or cancellation checks.
use super::Packet;
use std::{
    ffi::c_void,
    ptr::{null, null_mut},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver, TryRecvError},
    },
    thread,
};
use windows_sys::{Win32::Networking::WinHttp::*, core::w};

const LIMIT: usize = 512;

struct Handle(*mut c_void);

impl Handle {
    fn own(raw: *mut c_void) -> Result<Self, ()> {
        (!raw.is_null()).then(|| Self(raw)).ok_or(())
    }

    fn set(&self, option: u32, value: u32) -> Result<(), ()> {
        // SAFETY: all callers pass DWORD options on live WinHTTP handles.
        check(unsafe {
            WinHttpSetOption(
                self.0,
                option,
                (&raw const value).cast(),
                size_of::<u32>() as u32,
            )
        })
    }
}

impl Drop for Handle {
    fn drop(&mut self) {
        // SAFETY: own() takes a newly created handle, closed exactly once.
        unsafe { WinHttpCloseHandle(self.0) };
    }
}

fn check(ok: i32) -> Result<(), ()> {
    (ok != 0).then_some(()).ok_or(())
}

// Fields drop in order, keeping both parents live through the last read.
struct Connection {
    socket: Handle,
    _server: Handle,
    _session: Handle,
    stopping: AtomicBool,
}

// SAFETY: WinHTTP handles have no thread affinity. Only the upgraded socket
// is shared. WinHTTP allows one pending receive alongside one send. The
// worker exclusively sends/closes, the reader exclusively receives, and
// neither can free a handle while the other still holds an Arc.
unsafe impl Send for Connection {}
unsafe impl Sync for Connection {}

fn endpoint(hostname: &str, code: Option<&str>) -> Result<(*const u16, Vec<u16>), ()> {
    // The caller supplies the fixed service name. Never interpret an
    // invite as a host, path, query, or additional HTTP field.
    if hostname.len() > 253
        || hostname.split('.').any(|label| {
            label.is_empty()
                || label.len() > 63
                || label.starts_with('-')
                || label.ends_with('-')
                || !label
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'-')
        })
    {
        return Err(());
    }
    let Some(code) = code else {
        return Ok((w!("/host"), Vec::new()));
    };
    if code.len() != 32
        || !code
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    {
        return Err(());
    }
    let header = "Authorization: Bearer "
        .encode_utf16()
        .chain(code.encode_utf16())
        .chain("\r\n\0".encode_utf16())
        .collect();
    Ok((w!("/join"), header))
}

impl Connection {
    fn upgrade(hostname: &str, code: Option<&str>) -> Result<Self, ()> {
        let (path, header) = endpoint(hostname, code)?;
        let host: Vec<_> = hostname.encode_utf16().chain([0]).collect();
        // SAFETY: synchronous session. All wide strings are NUL terminated,
        // their storage outlives the calls, and all parents outlive children.
        unsafe {
            let session = Handle::own(WinHttpOpen(
                w!("Firn"),
                WINHTTP_ACCESS_TYPE_NO_PROXY,
                null(),
                null(),
                0,
            ))?;
            // Keep enough idle time for the host's two-minute invitation.
            check(WinHttpSetTimeouts(session.0, 5000, 5000, 2000, 125_000))?;
            let tls12 = WINHTTP_FLAG_SECURE_PROTOCOL_TLS1_2;
            session
                .set(
                    WINHTTP_OPTION_SECURE_PROTOCOLS,
                    tls12 | WINHTTP_FLAG_SECURE_PROTOCOL_TLS1_3,
                )
                .or_else(|_| session.set(WINHTTP_OPTION_SECURE_PROTOCOLS, tls12))?;
            let server = Handle::own(WinHttpConnect(session.0, host.as_ptr(), 443, 0))?;
            let request = Handle::own(WinHttpOpenRequest(
                server.0,
                w!("GET"),
                path,
                null(),
                null(),
                null(),
                WINHTTP_FLAG_SECURE,
            ))?;
            request.set(
                WINHTTP_OPTION_DISABLE_FEATURE,
                WINHTTP_DISABLE_REDIRECTS
                    | WINHTTP_DISABLE_COOKIES
                    | WINHTTP_DISABLE_AUTHENTICATION,
            )?;
            request.set(WINHTTP_OPTION_RECEIVE_RESPONSE_TIMEOUT, 5000)?;
            check(WinHttpSetOption(
                request.0,
                WINHTTP_OPTION_UPGRADE_TO_WEB_SOCKET,
                null(),
                0,
            ))?;
            let headers = if header.is_empty() {
                null()
            } else {
                header.as_ptr()
            };
            check(WinHttpSendRequest(
                request.0,
                headers,
                header.len().saturating_sub(1) as u32,
                null(),
                0,
                0,
                0,
            ))?;
            check(WinHttpReceiveResponse(request.0, null_mut()))?;
            let mut status = 0_u32;
            let mut size = size_of::<u32>() as u32;
            check(WinHttpQueryHeaders(
                request.0,
                WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
                null(),
                (&raw mut status).cast(),
                &mut size,
                null_mut(),
            ))?;
            if status != 101 {
                return Err(());
            }
            let socket = Handle::own(WinHttpWebSocketCompleteUpgrade(request.0, 0))?;
            drop(request);
            socket.set(WINHTTP_OPTION_WEB_SOCKET_CLOSE_TIMEOUT, 250)?;
            Ok(Self {
                socket,
                _server: server,
                _session: session,
                stopping: AtomicBool::new(false),
            })
        }
    }

    fn receive(&self) -> Result<Packet, ()> {
        let mut message = Message::default();
        let mut buf = [0_u8; LIMIT];
        while !self.stopping.load(Ordering::Acquire) {
            let mut read = 0;
            let mut kind = 0;
            // SAFETY: one synchronous receive at a time, into a writable
            // stack buffer. The reader's Arc keeps the socket live.
            let error = unsafe {
                WinHttpWebSocketReceive(
                    self.socket.0,
                    buf.as_mut_ptr().cast(),
                    buf.len() as u32,
                    &mut read,
                    &mut kind,
                )
            };
            if error != 0 {
                return Err(());
            }
            let bytes = buf.get(..read as usize).ok_or(())?;
            if let Some(packet) = message.push(kind, bytes)? {
                return Ok(packet);
            }
        }
        Err(())
    }
}

#[derive(Default)]
struct Message {
    text: Option<bool>,
    bytes: Vec<u8>,
}

impl Message {
    fn push(
        &mut self,
        kind: WINHTTP_WEB_SOCKET_BUFFER_TYPE,
        bytes: &[u8],
    ) -> Result<Option<Packet>, ()> {
        let (text, complete) = match kind {
            WINHTTP_WEB_SOCKET_BINARY_FRAGMENT_BUFFER_TYPE => (false, false),
            WINHTTP_WEB_SOCKET_BINARY_MESSAGE_BUFFER_TYPE => (false, true),
            WINHTTP_WEB_SOCKET_UTF8_FRAGMENT_BUFFER_TYPE => (true, false),
            WINHTTP_WEB_SOCKET_UTF8_MESSAGE_BUFFER_TYPE => (true, true),
            _ => return Err(()), // close or unknown
        };
        if self.text.is_some_and(|old| old != text)
            || bytes.len() > LIMIT - self.bytes.len()
            || (!complete && bytes.is_empty())
        {
            return Err(());
        }
        self.text = Some(text);
        self.bytes.extend_from_slice(bytes);
        if !complete {
            return Ok(None);
        }
        if self.bytes.is_empty() {
            return Err(());
        }
        let bytes = std::mem::take(&mut self.bytes);
        Ok(Some(if text {
            Packet::Text(String::from_utf8(bytes).map_err(|_| ())?)
        } else {
            Packet::Binary(bytes)
        }))
    }
}

pub(super) struct Socket {
    connection: Arc<Connection>,
    incoming: Receiver<Packet>,
}

impl Socket {
    pub(super) fn connect(hostname: &str, code: Option<&str>) -> Result<Self, ()> {
        let connection = Arc::new(Connection::upgrade(hostname, code)?);
        // One relay delivery window plus the two host control messages.
        let (tx, incoming) = mpsc::sync_channel(64 + 2);
        let socket = Self {
            connection,
            incoming,
        };
        let reader = Arc::clone(&socket.connection);
        thread::Builder::new()
            .name("firn-room-read".into())
            .spawn(move || {
                while let Ok(packet) = reader.receive() {
                    if tx.try_send(packet).is_err() {
                        break;
                    }
                }
            })
            .map_err(|_| ())?;
        Ok(socket)
    }

    pub(super) fn read(&mut self) -> Result<Option<Packet>, ()> {
        match self.incoming.try_recv() {
            Ok(packet) => Ok(Some(packet)),
            Err(TryRecvError::Empty) => Ok(None),
            Err(TryRecvError::Disconnected) => Err(()),
        }
    }

    pub(super) fn send(&mut self, packet: Packet) -> Result<(), ()> {
        let (kind, bytes) = match packet {
            Packet::Text(s) => (WINHTTP_WEB_SOCKET_UTF8_MESSAGE_BUFFER_TYPE, s.into_bytes()),
            Packet::Binary(b) => (WINHTTP_WEB_SOCKET_BINARY_MESSAGE_BUFFER_TYPE, b),
        };
        if bytes.is_empty() || bytes.len() > LIMIT {
            return Err(());
        }
        // SAFETY: the worker is the sole sender. The packet remains live
        // through the synchronous send, and cannot race socket destruction.
        let error = unsafe {
            WinHttpWebSocketSend(
                self.connection.socket.0,
                kind,
                bytes.as_ptr().cast(),
                bytes.len() as u32,
            )
        };
        (error == 0).then_some(()).ok_or(())
    }
}

impl Drop for Socket {
    fn drop(&mut self) {
        self.connection.stopping.store(true, Ordering::Release);
        // SAFETY: no pending send. Close ends a pending receive; its Arc
        // keeps the underlying handles alive until WinHTTP returns.
        unsafe { WinHttpWebSocketClose(self.connection.socket.0, 1000, null(), 0) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_join_can_have_a_bearer_header() {
        let host = "example.invalid";
        assert!(endpoint(host, None).unwrap().1.is_empty());
        let code = "a".repeat(32);
        let (_, header) = endpoint(host, Some(&code)).unwrap();
        assert!(
            header
                .iter()
                .copied()
                .eq(format!("Authorization: Bearer {code}\r\n\0").encode_utf16())
        );
        for invalid in [
            "",
            &code[1..],
            &"A".repeat(32),
            &format!("{}\r\n", &code[..30]),
        ] {
            assert!(endpoint(host, Some(invalid)).is_err());
        }
        for invalid in [
            "",
            "a.invalid\0b",
            "a.invalid:443",
            "a.invalid/join",
            "a.invalid?x",
        ] {
            assert!(endpoint(invalid, None).is_err());
        }
    }

    #[test]
    fn fragments_share_one_limit_and_one_message_type() {
        const MORE: i32 = WINHTTP_WEB_SOCKET_BINARY_FRAGMENT_BUFFER_TYPE;
        const END: i32 = WINHTTP_WEB_SOCKET_BINARY_MESSAGE_BUFFER_TYPE;
        let mut packet = Message::default();
        assert_eq!(packet.push(MORE, &[1; 256]), Ok(None));
        assert_eq!(
            packet.push(END, &[1; 256]),
            Ok(Some(Packet::Binary(vec![1; LIMIT])))
        );
        for (kind, bytes) in [
            (END, &[1, 2][..]),
            (MORE, &[1, 2]),
            (WINHTTP_WEB_SOCKET_UTF8_MESSAGE_BUFFER_TYPE, b"x"),
            (WINHTTP_WEB_SOCKET_CLOSE_BUFFER_TYPE, &[]),
        ] {
            let mut packet = Message::default();
            assert_eq!(packet.push(MORE, &[1; LIMIT - 1]), Ok(None));
            assert!(packet.push(kind, bytes).is_err());
        }
        assert!(Message::default().push(END, &[]).is_err());
    }

    #[test]
    fn check_utf8_only_after_the_final_fragment() {
        let mut packet = Message::default();
        assert_eq!(
            packet.push(WINHTTP_WEB_SOCKET_UTF8_FRAGMENT_BUFFER_TYPE, &[0xc2]),
            Ok(None)
        );
        assert_eq!(
            packet.push(WINHTTP_WEB_SOCKET_UTF8_MESSAGE_BUFFER_TYPE, &[0xb0]),
            Ok(Some(Packet::Text("°".into())))
        );
        assert!(
            Message::default()
                .push(WINHTTP_WEB_SOCKET_UTF8_MESSAGE_BUFFER_TYPE, &[0xff])
                .is_err()
        );
    }
}
