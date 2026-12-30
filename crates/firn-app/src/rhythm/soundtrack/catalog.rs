//! Only these two objects can enter the soundtrack through the network.
//! A cache miss, disk error or failed request never disables a local slot.
#![forbid(unsafe_code)]
mod cache;
mod request;

use super::{Cancel, Choice, Shared, decode};
use cache::Cache;
use std::{
    fmt::Write,
    sync::{Arc, atomic::Ordering},
    thread,
};
use tokio_rustls::rustls::crypto::aws_lc_rs::cipher_suite::TLS13_AES_128_GCM_SHA256;

struct Recording {
    number: usize,
    title: &'static str,
    size: usize,
    sha256: &'static str,
}

const TRACKS: [Recording; 2] = [
    Recording {
        number: 1,
        title: "Firn Soundtrack 1a",
        size: 9_999_360,
        sha256: "cf83920d777052c9de44ed8eb21c55ca68158541b64e9655b77ff7de1a324ef5",
    },
    Recording {
        number: 2,
        title: "Mesabi",
        size: 6_959_616,
        sha256: "4e1a551de0d4623add19025a6350266c62e84d96be0fab838f7fc6025c808ff6",
    },
];

impl Recording {
    fn valid(&self, bytes: &[u8]) -> bool {
        if bytes.len() != self.size {
            return false;
        }
        // Reuse rustls's AWS-LC SHA-256 implementation. This fixed provider
        // is independent of the cipher negotiated on any individual request.
        let Some(suite) = TLS13_AES_128_GCM_SHA256.tls13() else {
            return false;
        };
        let mut hash = String::with_capacity(64);
        for byte in suite.common.hash_provider.hash(bytes).as_ref() {
            let _ = write!(hash, "{byte:02x}");
        }
        hash == self.sha256
    }

    // A crash during an exclusive create can leave a partial entry. Allow
    // one recovery name without replacing, following or removing anything.
    fn names(&self) -> [String; 2] {
        [
            format!("{}.mp3", self.sha256),
            format!("{}.1.mp3", self.sha256),
        ]
    }

    fn cached(&self, cache: &Cache, cancel: &Cancel) -> Option<Vec<u8>> {
        self.names().iter().find_map(|name| {
            cache
                .load(name, self.size, cancel)
                .filter(|bytes| self.valid(bytes))
        })
    }

    fn fetch(
        &self,
        cache: impl FnOnce() -> Option<Cache>,
        cancel: &Cancel,
        get: impl FnOnce(&Recording, &Cancel) -> Option<Vec<u8>>,
    ) -> Option<Vec<u8>> {
        cancel.check().ok()?;
        let bytes = get(self, cancel)?;
        if cancel.stopped() || !self.valid(&bytes) {
            return None;
        }
        if let Some(cache) = cache() {
            self.names()
                .iter()
                .find_map(|name| cache.save(name, &bytes));
        }
        Some(bytes)
    }

    fn choice(&self, bytes: Vec<u8>) -> Choice {
        Choice::recording(
            (self.number, self.title.into(), "Seafarer".into()),
            Arc::new(bytes),
        )
    }
}

// A slow second download must not hold up Play or unmute on a ready slot.
pub(super) fn fill(state: &Arc<Shared>) {
    if state.cancel.stopped() || state.tracks.iter().all(|slot| slot.get().is_some()) {
        return;
    }
    let player = thread::current();
    let worker = state.clone();
    state.loading.store(true, Ordering::Release);
    let loader = thread::Builder::new()
        .name("firn-recordings".into())
        .spawn(move || {
            load_missing(&worker, &TRACKS, Cache::platform, request::download, || {
                player.unpark()
            });
            worker.loading.store(false, Ordering::Release);
            player.unpark();
        });
    if loader.is_err() {
        state.loading.store(false, Ordering::Release);
    }
}

fn load_missing(
    state: &Shared,
    tracks: &[Recording; 2],
    cache: impl Fn() -> Option<Cache>,
    mut get: impl FnMut(&Recording, &Cancel) -> Option<Vec<u8>>,
    ready: impl Fn(),
) {
    // Prefer both cached files before touching the network. Hold directory
    // handles only during a read or write, never across a download.
    for cached in [true, false] {
        for entry in tracks {
            if state.cancel.stopped() {
                return;
            }
            if state.tracks[entry.number - 1].get().is_some() {
                continue;
            }
            let bytes = if cached {
                cache().and_then(|cache| entry.cached(&cache, &state.cancel))
            } else {
                entry.fetch(&cache, &state.cancel, &mut get)
            };
            if let Some(bytes) = bytes
                && let Ok(song) = decode::mp3(&bytes, &state.cancel)
            {
                state.publish(entry.choice(bytes), song);
                ready();
            }
        }
    }
}

#[cfg(test)]
mod tests;
