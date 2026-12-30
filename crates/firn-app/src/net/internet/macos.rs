//! A single native WebSocket on the room worker. The session never calls
//! into Rust. Its delegate and pending messages belong to this handle alone.
use super::Packet;
use std::{
    ffi::{CString, c_char, c_void},
    ptr::{self, NonNull},
};

unsafe extern "C" {
    fn firn_room_open(host: *const c_char, code: *const c_char) -> *mut c_void;
    fn firn_room_read(room: *mut c_void, out: *mut u8, size: usize, text: *mut bool) -> i32;
    fn firn_room_send(room: *mut c_void, data: *const u8, size: usize, text: bool) -> bool;
    fn firn_room_close(room: *mut c_void);
}

pub(super) struct Socket(NonNull<c_void>);

// The caller selects the fixed service. Accept DNS names only, never an
// authority, path, query, user info, port or address supplied by an invite.
fn valid(host: &str, code: Option<&str>) -> bool {
    host.len() <= 253
        && host
            .rsplit_once('.')
            .is_some_and(|(_, tld)| tld.starts_with(|c: char| c.is_ascii_alphabetic()))
        && host.split('.').all(|part| {
            (1..=63).contains(&part.len())
                && !part.starts_with('-')
                && !part.ends_with('-')
                && part.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
        })
        && code.is_none_or(|s| {
            s.len() == 32 && s.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
        })
}

impl Socket {
    // Handshake completion and failure are observed through read().
    pub(super) fn connect(hostname: &str, code: Option<&str>) -> Result<Self, ()> {
        if !valid(hostname, code) {
            return Err(());
        }
        let host = CString::new(hostname).map_err(|_| ())?;
        let code = code.map(CString::new).transpose().map_err(|_| ())?;
        let bearer = code.as_ref().map_or(ptr::null(), |s| s.as_ptr());
        // SAFETY: both C strings live through the call. The bridge copies
        // them and returns one retained reference, consumed only by Drop.
        let room = unsafe { firn_room_open(host.as_ptr(), bearer) };
        NonNull::new(room).map(Self).ok_or(())
    }

    pub(super) fn read(&mut self) -> Result<Option<Packet>, ()> {
        let mut bytes = [0; 512];
        let mut text = false;
        // SAFETY: the handle is live. Neither output pointer escapes, and
        // the bridge checks the buffer size before copying a whole message.
        let n =
            unsafe { firn_room_read(self.0.as_ptr(), bytes.as_mut_ptr(), bytes.len(), &mut text) };
        if n == 0 {
            return Ok(None);
        }
        let len = usize::try_from(n).map_err(|_| ())?;
        let data = bytes.get(..len).ok_or(())?.to_vec();
        Ok(Some(if text {
            Packet::Text(String::from_utf8(data).map_err(|_| ())?)
        } else {
            Packet::Binary(data)
        }))
    }

    pub(super) fn send(&mut self, packet: Packet) -> Result<(), ()> {
        let (bytes, text) = match packet {
            Packet::Text(s) => (s.into_bytes(), true),
            Packet::Binary(b) => (b, false),
        };
        // SAFETY: the handle is live. The bridge copies these bytes into
        // an owned Foundation message before starting the asynchronous send.
        let ok = unsafe { firn_room_send(self.0.as_ptr(), bytes.as_ptr(), bytes.len(), text) };
        ok.then_some(()).ok_or(())
    }
}

impl Drop for Socket {
    fn drop(&mut self) {
        // SAFETY: the sole Rust reference is consumed here. Outstanding
        // callbacks keep only their own native session state alive.
        unsafe { firn_room_close(self.0.as_ptr()) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_invite_cannot_change_the_service_or_add_headers() {
        let host = "ski.example.test";
        let code = "0123456789abcdef".repeat(2);
        assert!(valid(host, None));
        assert!(valid(host, Some(&code)));
        for bad in [
            "",
            "127.0.0.1",
            "a..b",
            "a.b/c",
            "a.b:443",
            "a@b.c",
            "a.b?q",
            "a.b#f",
            "a.b\0",
        ] {
            assert!(!valid(bad, Some(&code)));
        }
        for bad in [
            "",
            &code[..31],
            &code.to_uppercase(),
            &format!("{}\r\n", &code[..30]),
        ] {
            assert!(!valid(host, Some(bad)));
        }
    }
}
