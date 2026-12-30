use super::{Cancel, INVALID, Loaded, Pcm};
use std::{ffi::c_void, ptr::NonNull};

// AudioToolbox bridge in audio.m. One handle per synchronous import.
unsafe extern "C" {
    fn firn_aac_open(
        bytes: *const u8,
        len: usize,
        rate: *mut u32,
        channels: *mut u32,
    ) -> *mut c_void;
    fn firn_aac_read(file: *mut c_void, block: *mut i16, capacity: u32) -> i32;
    fn firn_aac_close(file: *mut c_void);
}

struct File(NonNull<c_void>);

impl Drop for File {
    fn drop(&mut self) {
        // SAFETY: this is the only owner and the borrowed bytes are still live.
        unsafe { firn_aac_close(self.0.as_ptr()) }
    }
}

pub(super) fn decode(bytes: &[u8], cancel: &Cancel) -> Loaded {
    let (mut rate, mut channels) = (0, 0);
    // SAFETY: both outputs are writable. The handle stays local and closes
    // before the immutable input goes out of scope, including on cancellation.
    let raw = unsafe { firn_aac_open(bytes.as_ptr(), bytes.len(), &mut rate, &mut channels) };
    let file = File(NonNull::new(raw).ok_or(INVALID)?);
    let mut pcm = Pcm::new(rate, channels)?;
    let mut block = [0i16; 8192];
    loop {
        cancel.check()?;
        // SAFETY: a live handle, exclusive access to capacity bytes of
        // aligned storage. The bridge does not retain the buffer.
        let n = unsafe {
            firn_aac_read(
                file.0.as_ptr(),
                block.as_mut_ptr(),
                size_of_val(&block) as u32,
            )
        };
        let n = usize::try_from(n).map_err(|_| INVALID)?;
        if n == 0 {
            return pcm.finish();
        }
        let bytes: &[u8] = bytemuck::cast_slice(&block);
        pcm.push(bytes.get(..n).ok_or(INVALID)?)?;
    }
}
