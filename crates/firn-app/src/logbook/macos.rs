//! Public macOS queries. Never ask for the computer, user or audio device name.
use super::{Changes, Msg, Sink};
use std::{
    sync::{Arc, mpsc},
    time::Duration,
};
pub struct Poll(mpsc::Sender<()>, Option<std::thread::JoinHandle<()>>);
impl Poll {
    pub fn start(sink: Arc<Sink>) -> Self {
        let (stop, rx) = mpsc::channel();
        let handle = std::thread::spawn(move || {
            let mut changes = Changes::default();
            let mut memory = 0;
            loop {
                for (key, val) in sample() {
                    changes.set(sink.ms(), key, format_args!("{val}"));
                }
                changes.send(&sink);
                let ms = sink.ms();
                if ms >= memory {
                    memory = ms + 10000;
                    if let Some((game, free)) = read_mac_memory() {
                        sink.send(Msg::Line(format!(
                            "{ms} memory game_mb={game} free_mb={free}\n"
                        )));
                    }
                }
                if !matches!(
                    rx.recv_timeout(Duration::from_millis(180)),
                    Err(mpsc::RecvTimeoutError::Timeout)
                ) {
                    break;
                }
            }
        });
        Self(stop, Some(handle))
    }
}
impl Drop for Poll {
    fn drop(&mut self) {
        let _ = self.0.send(());
        if let Some(h) = self.1.take() {
            let _ = h.join();
        }
    }
}
use core::ffi::{CStr, c_void};
use core::ptr::NonNull;

use objc2::rc::autoreleasepool;
use objc2_audio_toolbox::kAudioHardwareServiceDeviceProperty_VirtualMainVolume;
use objc2_core_audio::*;
use objc2_core_foundation::{CFRetained, CFString, CFType};
use objc2_foundation::{NSBundle, NSProcessInfo, NSProcessInfoThermalState, NSString};

// SAFETY: IOKit power source calls use CoreFoundation objects.
#[link(name = "IOKit", kind = "framework")]
unsafe extern "C" {
    fn IOPSCopyPowerSourcesInfo() -> *const CFType;
    fn IOPSGetProvidingPowerSourceType(blob: *const CFType) -> *const CFString;
}

// SAFETY: Public CoreGraphics display-mode functions with opaque mode references.
#[link(name = "CoreGraphics", kind = "framework")]
unsafe extern "C" {
    fn CGMainDisplayID() -> u32;
    fn CGDisplayCopyDisplayMode(display: u32) -> *mut c_void;
    fn CGDisplayModeGetRefreshRate(mode: *mut c_void) -> f64;
    fn CGDisplayModeRelease(mode: *mut c_void);
}

// SAFETY: Darwin task and host port declarations from mach_init and mach_port.
unsafe extern "C" {
    static mach_task_self_: libc::mach_port_t;
    fn mach_host_self() -> libc::mach_port_t;
    fn mach_port_deallocate(
        task: libc::mach_port_t,
        name: libc::mach_port_t,
    ) -> libc::kern_return_t;
}

fn hardware(key: &CStr) -> String {
    let mut buf = [0u8; 128];
    let mut n = buf.len();
    // SAFETY: key is terminated, the kernel writes at most n bytes into buf.
    let status = unsafe {
        libc::sysctlbyname(
            key.as_ptr(),
            buf.as_mut_ptr().cast(),
            &mut n,
            core::ptr::null_mut(),
            0,
        )
    };
    if status != 0 {
        return "unknown".into();
    }
    String::from_utf8_lossy(&buf[..n])
        .trim_end_matches('\0')
        .replace(' ', "_")
}

pub fn host() -> String {
    let info = NSProcessInfo::processInfo();
    let v = info.operatingSystemVersion();
    let commit = NSBundle::mainBundle()
        .objectForInfoDictionaryKey(&NSString::from_str("FirnCommit"))
        .and_then(|s| s.downcast::<NSString>().ok())
        .map(|s| s.to_string())
        .filter(|s| s.len() <= 40 && s.bytes().all(|b| b.is_ascii_hexdigit()))
        .unwrap_or_else(|| "unbundled".into());
    format!(
        " commit={commit} os=macOS-{}.{}.{} ram_mb={} model={} chip={}",
        v.majorVersion,
        v.minorVersion,
        v.patchVersion,
        info.physicalMemory() >> 20,
        hardware(c"hw.model"),
        hardware(c"machdep.cpu.brand_string")
    )
}
fn audio_prop(
    obj: AudioObjectID,
    selector: AudioObjectPropertySelector,
    scope: AudioObjectPropertyScope,
) -> Option<u32> {
    let mut addr = AudioObjectPropertyAddress {
        mSelector: selector,
        mScope: scope,
        mElement: kAudioObjectPropertyElementMain,
    };
    let mut size = size_of::<u32>() as u32;
    let mut val = 0u32;
    // SAFETY: `addr`, `size`, and `val` match `size_of::<u32>()`; `AudioObjectGetPropertyData`
    // initializes `val` when returning `0` (`noErr`) with full byte size.
    unsafe {
        let status = AudioObjectGetPropertyData(
            obj,
            NonNull::from(&mut addr),
            0,
            core::ptr::null(),
            NonNull::from(&mut size),
            NonNull::from(&mut val).cast(),
        );
        (status == 0 && size as usize == size_of::<u32>()).then_some(val)
    }
}

fn read_audio_output() -> (Option<u32>, Option<bool>, &'static str) {
    let Some(dev) = audio_prop(
        kAudioObjectSystemObject as AudioObjectID,
        kAudioHardwarePropertyDefaultOutputDevice,
        kAudioObjectPropertyScopeGlobal,
    )
    .filter(|&id| id != kAudioObjectUnknown) else {
        return (None, None, "none");
    };
    let tr = audio_prop(
        dev,
        kAudioDevicePropertyTransportType,
        kAudioObjectPropertyScopeGlobal,
    )
    .unwrap_or(0);
    // Transport category only — never device or Bluetooth name.
    let kind = if tr == kAudioDeviceTransportTypeBuiltIn {
        "builtin"
    } else if tr == kAudioDeviceTransportTypeBluetooth || tr == kAudioDeviceTransportTypeBluetoothLE
    {
        "bluetooth"
    } else if tr == kAudioDeviceTransportTypeUSB {
        "usb"
    } else if tr == kAudioDeviceTransportTypeHDMI {
        "hdmi"
    } else if tr == kAudioDeviceTransportTypeDisplayPort {
        "displayport"
    } else if tr == kAudioDeviceTransportTypeAirPlay {
        "airplay"
    } else if tr == kAudioDeviceTransportTypeThunderbolt {
        "thunderbolt"
    } else if tr == kAudioDeviceTransportTypeVirtual || tr == kAudioDeviceTransportTypeAggregate {
        "virtual"
    } else {
        "other"
    };
    let out = kAudioObjectPropertyScopeOutput;
    let vol_pct = audio_prop(
        dev,
        kAudioHardwareServiceDeviceProperty_VirtualMainVolume,
        out,
    )
    .or_else(|| audio_prop(dev, kAudioDevicePropertyVolumeScalar, out))
    .map(f32::from_bits)
    .filter(|v| v.is_finite())
    .map(|v| (v.clamp(0.0, 1.0) * 100.0).round() as u32);
    let muted = audio_prop(dev, kAudioDevicePropertyMute, out).map(|m| m != 0);
    (vol_pct, muted, kind)
}

fn read_power_source() -> &'static str {
    // SAFETY: `IOPSCopyPowerSourcesInfo` follows CoreFoundation's Copy Rule (+1 retained),
    // while `IOPSGetProvidingPowerSourceType` borrows an unowned `CFString` valid while `blob` lives.
    let kind_str = unsafe {
        let Some(ptr) = NonNull::new(IOPSCopyPowerSourcesInfo().cast_mut()) else {
            return "unknown";
        };
        let blob = CFRetained::from_raw(ptr);
        let raw = IOPSGetProvidingPowerSourceType(&*blob);
        (!raw.is_null()).then(|| (&*raw).to_string())
    };
    match kind_str.as_deref() {
        Some("AC Power") => "mains",
        Some("Battery Power") => "battery",
        Some("UPS Power") => "ups",
        _ => "unknown",
    }
}

fn read_main_display_deci_hz() -> u32 {
    // SAFETY: `CGMainDisplayID` and `CGDisplayCopyDisplayMode` are thread-safe CoreGraphics
    // queries; any non-null mode pointer is released immediately via `CGDisplayModeRelease`.
    unsafe {
        let mode = CGDisplayCopyDisplayMode(CGMainDisplayID());
        if mode.is_null() {
            return 0;
        }
        let hz = CGDisplayModeGetRefreshRate(mode);
        CGDisplayModeRelease(mode);
        if hz.is_finite() && hz > 1.0 {
            (hz * 10.0).round() as u32
        } else {
            0
        }
    }
}

fn sample() -> [(&'static str, String); 7] {
    autoreleasepool(|_| {
        let (level, mute, kind) = read_audio_output();
        let info = NSProcessInfo::processInfo();
        let thermal = match info.thermalState() {
            NSProcessInfoThermalState::Nominal => "nominal",
            NSProcessInfoThermalState::Fair => "fair",
            NSProcessInfoThermalState::Serious => "serious",
            NSProcessInfoThermalState::Critical => "critical",
            _ => "unknown",
        };
        [
            (
                "level",
                level.map_or_else(
                    || "unknown".into(),
                    |v| format!("{:.2}", f64::from(v) / 100.),
                ),
            ),
            (
                "muted",
                mute.map_or_else(|| "unknown".into(), |m| m.to_string()),
            ),
            ("audio_out", kind.into()),
            ("thermal", thermal.into()),
            ("low_power", info.isLowPowerModeEnabled().to_string()),
            ("power", read_power_source().into()),
            (
                "main_hz",
                format!("{:.1}", f64::from(read_main_display_deci_hz()) / 10.),
            ),
        ]
    })
}
fn read_mac_memory() -> Option<(u64, u64)> {
    // SAFETY: `mach_task_basic_info` and `vm_statistics64` are plain integer POD structs;
    // `mach_task_self_` names the current task port, and the host send right from `mach_host_self()`
    // is immediately released via `mach_port_deallocate`.
    unsafe {
        let task = mach_task_self_;
        let mut basic: libc::mach_task_basic_info = core::mem::zeroed();
        let mut count = (core::mem::size_of::<libc::mach_task_basic_info>()
            / core::mem::size_of::<libc::natural_t>())
            as libc::mach_msg_type_number_t;
        if libc::task_info(
            task,
            libc::MACH_TASK_BASIC_INFO,
            core::ptr::from_mut(&mut basic).cast(),
            &mut count,
        ) != libc::KERN_SUCCESS
        {
            return None;
        }
        let mut vm: libc::vm_statistics64 = core::mem::zeroed();
        let mut vm_count = (core::mem::size_of::<libc::vm_statistics64>()
            / core::mem::size_of::<libc::integer_t>())
            as libc::mach_msg_type_number_t;
        let host = mach_host_self();
        let kr = libc::host_statistics64(
            host,
            libc::HOST_VM_INFO64,
            core::ptr::from_mut(&mut vm).cast(),
            &mut vm_count,
        );
        let _ = mach_port_deallocate(task, host);
        (kr == libc::KERN_SUCCESS).then(|| {
            let free_pages = u64::from(vm.free_count);
            (
                basic.resident_size / (1024 * 1024),
                (free_pages * libc::vm_page_size as u64) / (1024 * 1024),
            )
        })
    }
}
