//! Output only. Keep all synchronous HID calls (including discovery and retries)
//! off the render thread. Match the controller selected by gilrs before writing.

use std::ffi::{OsStr, OsString};
use std::fs::{File, OpenOptions};
use std::io::Write;
use std::os::windows::{ffi::OsStringExt, fs::OpenOptionsExt, io::AsRawHandle};
use std::sync::{Arc, Mutex, mpsc};
use std::thread;
use std::time::{Duration, Instant};

use super::{HapticFrame, Mailbox, Output, product};
use windows_sys::Win32::Devices::DeviceAndDriverInstallation::{
    CM_GET_DEVICE_INTERFACE_LIST_PRESENT, CM_Get_Device_Interface_List_SizeW,
    CM_Get_Device_Interface_ListW, CR_SUCCESS,
};
use windows_sys::Win32::Devices::HumanInterfaceDevice::{
    HIDD_ATTRIBUTES, HIDP_CAPS, HIDP_STATUS_SUCCESS, HidD_FreePreparsedData, HidD_GetAttributes,
    HidD_GetHidGuid, HidD_GetPreparsedData, HidP_GetCaps,
};

type Shared = Arc<Mutex<Mailbox>>;

pub(in crate::haptics) struct Pad {
    slot: Shared,
    worker: thread::Thread,
    done: mpsc::Receiver<()>,
}

impl Pad {
    pub(in crate::haptics) fn spawn(model: u16) -> Option<Self> {
        let slot = Shared::default();
        let reader = slot.clone();
        let (tx, done) = mpsc::channel();
        let handle = thread::Builder::new()
            .name("firn-pad".into())
            .spawn(move || {
                run(reader, model);
                let _ = tx.send(());
            })
            .ok()?;
        Some(Self {
            slot,
            worker: handle.thread().clone(),
            done,
        })
    }

    pub(in crate::haptics) fn set(&self, frame: HapticFrame) {
        let next = Output::from_frame(frame);
        let mut slot = self.slot.lock().unwrap_or_else(|e| e.into_inner());
        let now = Instant::now();
        let wake = (slot.current(now) == Output::QUIET) != (next == Output::QUIET);
        slot.submit(now, next);
        drop(slot);
        if wake {
            self.worker.unpark();
        }
    }
}

impl Drop for Pad {
    fn drop(&mut self) {
        self.slot.lock().unwrap_or_else(|e| e.into_inner()).closing = true;
        self.worker.unpark();
        // Give an outstanding release a chance to finish before process exit.
        // A stalled driver must never block shutdown indefinitely.
        let _ = self.done.recv_timeout(Duration::from_millis(40));
    }
}

fn run(slot: Shared, model: u16) {
    let mut device = None;
    let mut retry_at = Instant::now();
    let mut last = Output::QUIET;
    loop {
        let (value, closing) = {
            let mailbox = slot.lock().unwrap_or_else(|e| e.into_inner());
            (mailbox.current(Instant::now()), mailbox.closing)
        };
        if let Some(ref mut pad) = device {
            if value != last {
                if Device::send(pad, value) {
                    last = value;
                } else {
                    // A failed write can leave a trigger engaged.
                    let _ = pad.send(Output::QUIET);
                    device = None;
                    last = Output::QUIET;
                    retry_at = Instant::now() + Duration::from_secs(1);
                }
            }
        } else if value != Output::QUIET && Instant::now() >= retry_at {
            device = Device::find(model);
            retry_at = Instant::now() + Duration::from_secs(2);
            // Discovery can take longer than the effect itself.
            continue;
        }
        if closing {
            return;
        }
        if value == Output::QUIET {
            thread::park();
        } else {
            thread::park_timeout(Duration::from_millis(8));
        }
    }
}

struct Device {
    file: File,
    len: usize,
    sequence: u8,
}

impl Device {
    fn find(model: u16) -> Option<Self> {
        let mut match_path = None;
        let list = interfaces()?;
        for name in list.split(|&v| v == 0).take_while(|name| !name.is_empty()) {
            let path = OsString::from_wide(name);
            if Self::open(&path, model, false).is_some() {
                // WGI gives us a product id, not the HID path. Never guess
                // which of two identical connected controllers is in use.
                if match_path.is_some() {
                    return None;
                }
                match_path = Some(path);
            }
        }
        // Recheck the attributes on the handle we actually write to.
        Self::open(&match_path?, model, true)
    }

    fn open(path: &OsStr, model: u16, output: bool) -> Option<Self> {
        let mut options = OpenOptions::new();
        if output {
            options.write(true);
        } else {
            options.read(true).access_mode(0);
        }
        // Share read and write access with Windows.Gaming.Input.
        let file = options.share_mode(3).open(path).ok()?;
        let raw = file.as_raw_handle();
        let mut attrs = HIDD_ATTRIBUTES {
            Size: size_of::<HIDD_ATTRIBUTES>() as u32,
            ..Default::default()
        };
        // SAFETY: file owns a live device handle; attrs is writable and sized.
        if !unsafe { HidD_GetAttributes(raw, &mut attrs) }
            || product(Some(attrs.VendorID), Some(attrs.ProductID)) != Some(model)
        {
            return None;
        }
        let mut data = 0;
        // SAFETY: raw is still alive and data is an output slot for one HID descriptor.
        if !unsafe { HidD_GetPreparsedData(raw, &mut data) } {
            return None;
        }
        let mut caps = HIDP_CAPS::default();
        // SAFETY: a successful call above returned data. Read its capabilities
        // into a local value and release the descriptor exactly once, even on error.
        let status = unsafe {
            let result = HidP_GetCaps(data, &mut caps);
            HidD_FreePreparsedData(data);
            result
        };
        let len = usize::from(caps.OutputReportByteLength);
        if status != HIDP_STATUS_SUCCESS
            || caps.UsagePage != 1
            || caps.Usage != 5
            || !matches!(len, 48 | 63 | 64 | 78 | 547)
        {
            return None;
        }
        Some(Self {
            file,
            len,
            sequence: 0,
        })
    }
    fn send(&mut self, value: Output) -> bool {
        let mut bytes = [0; 547];
        let report = &mut bytes[..self.len];
        if !value.write(report, self.sequence) {
            return false;
        }
        self.sequence = self.sequence.wrapping_add(1);
        // One interrupt report. A partial write must never become two reports.
        matches!(self.file.write(report),Ok(n) if n==report.len())
    }
}

fn interfaces() -> Option<Vec<u16>> {
    let mut class = windows_sys::core::GUID::default();
    let mut len = 0;
    let flags = CM_GET_DEVICE_INTERFACE_LIST_PRESENT;
    // SAFETY: valid GUID and length output pointers. Null selects all present
    // interfaces of this class, with no device id string.
    let status = unsafe {
        HidD_GetHidGuid(&mut class);
        CM_Get_Device_Interface_List_SizeW(&mut len, &class, std::ptr::null(), flags)
    };
    if status != CR_SUCCESS || !(2..=1_048_576).contains(&len) {
        return None;
    }
    let mut names = vec![0u16; len as usize];
    // SAFETY: names owns exactly len writable WCHARs. A hotplug race returns
    // an error, in which case the next poll starts with a fresh length.
    let status = unsafe {
        CM_Get_Device_Interface_ListW(&class, std::ptr::null(), names.as_mut_ptr(), len, flags)
    };
    (status == CR_SUCCESS).then_some(names)
}
