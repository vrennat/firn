//! macOS hardware/bundle metadata (`HostInfo`) and ~5.5 Hz background Mac state poller
//! (`MacPoller`: output volume within < 0.3 s, mute, output kind, thermal state, low
//! power mode, power source, screen refresh rate, and 10 s memory).
//!
//! Every `unsafe` block in the logbook lives here — one small helper per macOS C
//! interface, each paired with a `SAFETY:` note. Only public Apple interfaces are used.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use super::format::Watched;

#[derive(Clone, Debug, Default)]
pub struct HostInfo {
    pub bundle_version: String,
    pub bundle_commit: String,
    pub os_version: String,
    pub model: String,
    pub chip: String,
    pub ram_mb: u64,
}

impl HostInfo {
    pub fn read() -> Self {
        imp::read_host_info()
    }
}

pub struct MacPoller {
    stop: Arc<AtomicBool>,
    handle: Option<std::thread::JoinHandle<()>>,
}

impl MacPoller {
    pub fn spawn(
        mut emit: impl FnMut(u64, String) + Send + 'static,
        clock_ms: impl Fn() -> u64 + Send + 'static,
    ) -> Self {
        let stop = Arc::new(AtomicBool::new(false));
        let stop_t = Arc::clone(&stop);

        let handle = std::thread::Builder::new()
            .name("firn-mac-state".into())
            .spawn(move || {
                let mut watched = Watched::new(imp::read_mac_sample());
                let ms0 = clock_ms();
                let mut head = format!("{ms0} mac_state");
                watched.write_kind("volume", &mut head);
                watched.write_kind("mac_state", &mut head);
                head.push('\n');
                emit(ms0, head);

                if let Some((game_mb, free_mb)) = imp::read_mac_memory() {
                    emit(ms0, format!("{ms0} memory game_mb={game_mb} free_mb={free_mb}\n"));
                }
                let mut last_mem = Instant::now();

                while !stop_t.load(Ordering::Relaxed) {
                    std::thread::park_timeout(Duration::from_millis(180));
                    if stop_t.load(Ordering::Relaxed) {
                        break;
                    }
                    let ms = clock_ms();
                    let mut out = String::new();
                    watched.diff(ms, imp::read_mac_sample(), &mut out);
                    if !out.is_empty() {
                        emit(ms, out);
                    }
                    if last_mem.elapsed() >= Duration::from_secs(10) {
                        last_mem = Instant::now();
                        if let Some((game_mb, free_mb)) = imp::read_mac_memory() {
                            emit(ms, format!("{ms} memory game_mb={game_mb} free_mb={free_mb}\n"));
                        }
                    }
                }
            })
            .ok();

        Self { stop, handle }
    }

    pub fn stop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(h) = self.handle.take() {
            h.thread().unpark();
            let _ = h.join();
        }
    }
}

impl Drop for MacPoller {
    fn drop(&mut self) {
        self.stop();
    }
}

#[cfg(target_os = "macos")]
mod imp {
    use core::ffi::{CStr, c_void};
    use core::ptr::NonNull;

    use super::HostInfo;
    use objc2::rc::autoreleasepool;
    use objc2_audio_toolbox::kAudioHardwareServiceDeviceProperty_VirtualMainVolume;
    use objc2_core_audio::*;
    use objc2_core_foundation::{CFRetained, CFString, CFType};
    use objc2_foundation::{NSBundle, NSProcessInfo, NSProcessInfoThermalState, NSString};

    // SAFETY: Public C symbols in Apple's `IOKit.framework`, `CoreGraphics.framework`, and
    // Darwin `libSystem` (`mach/mach_traps.h`, `mach/mach_init.h`, `mach/mach_port.h`).
    #[link(name = "IOKit", kind = "framework")]
    #[link(name = "CoreGraphics", kind = "framework")]
    unsafe extern "C" {
        fn IOPSCopyPowerSourcesInfo() -> *const CFType;
        fn IOPSGetProvidingPowerSourceType(blob: *const CFType) -> *const CFString;
        fn CGMainDisplayID() -> u32;
        fn CGDisplayCopyDisplayMode(display: u32) -> *mut c_void;
        fn CGDisplayModeGetRefreshRate(mode: *mut c_void) -> f64;
        fn CGDisplayModeRelease(mode: *mut c_void);
        static mach_task_self_: libc::mach_port_t;
        fn mach_host_self() -> libc::mach_port_t;
        fn mach_port_deallocate(
            task: libc::mach_port_t,
            name: libc::mach_port_t,
        ) -> libc::kern_return_t;
    }

    fn sysctl_bytes(name: &CStr) -> Option<Vec<u8>> {
        let mut len: libc::size_t = 0;
        // SAFETY: `name` is NUL-terminated; first call queries byte length, second writes at most `len` bytes into `buf`.
        unsafe {
            if libc::sysctlbyname(name.as_ptr(), core::ptr::null_mut(), &mut len, core::ptr::null_mut(), 0) != 0
                || len == 0
                || len > 256
            {
                return None;
            }
            let mut buf = vec![0u8; len];
            if libc::sysctlbyname(name.as_ptr(), buf.as_mut_ptr().cast(), &mut len, core::ptr::null_mut(), 0) != 0 {
                return None;
            }
            buf.truncate(len);
            Some(buf)
        }
    }

    fn sysctl_string(name: &CStr) -> Option<String> {
        let mut buf = sysctl_bytes(name)?;
        while buf.last() == Some(&0) {
            buf.pop();
        }
        String::from_utf8(buf).ok().map(|s| s.trim().to_owned()).filter(|s| !s.is_empty())
    }

    fn bundle_string(bundle: &NSBundle, key: &str) -> Option<String> {
        let obj = bundle.objectForInfoDictionaryKey(&NSString::from_str(key))?;
        let s = obj.downcast::<NSString>().ok()?.to_string();
        (!s.trim().is_empty()).then_some(s)
    }

    pub fn read_host_info() -> HostInfo {
        autoreleasepool(|_| {
            let info = NSProcessInfo::processInfo();
            let ver = info.operatingSystemVersion();
            let ram_bytes = sysctl_bytes(c"hw.memsize")
                .and_then(|b| <[u8; 8]>::try_from(b.as_slice()).ok())
                .map_or_else(|| info.physicalMemory(), u64::from_ne_bytes);
            let bundle = NSBundle::mainBundle();
            let bundle_version = match (
                bundle_string(&bundle, "CFBundleShortVersionString"),
                bundle_string(&bundle, "CFBundleVersion"),
            ) {
                (Some(s), Some(b)) if s != b => format!("{s} ({b})"),
                (Some(s), _) => s,
                (None, Some(b)) => b,
                (None, None) => "unbundled".into(),
            };
            HostInfo {
                bundle_version,
                bundle_commit: bundle_string(&bundle, "FirnCommit").unwrap_or_else(|| "unbundled".into()),
                os_version: format!("macOS {}.{}.{}", ver.majorVersion, ver.minorVersion, ver.patchVersion),
                model: sysctl_string(c"hw.model").unwrap_or_else(|| "unknown".into()),
                chip: sysctl_string(c"machdep.cpu.brand_string").unwrap_or_else(|| "unknown".into()),
                ram_mb: ram_bytes / (1024 * 1024),
            }
        })
    }

    fn audio_prop<T: Copy>(
        obj: AudioObjectID,
        selector: AudioObjectPropertySelector,
        scope: AudioObjectPropertyScope,
    ) -> Option<T> {
        let mut addr = AudioObjectPropertyAddress {
            mSelector: selector,
            mScope: scope,
            mElement: kAudioObjectPropertyElementMain,
        };
        let mut size = core::mem::size_of::<T>() as u32;
        let mut val = core::mem::MaybeUninit::<T>::zeroed();
        // SAFETY: `addr`, `size`, and `val` match `size_of::<T>()`; `AudioObjectGetPropertyData`
        // initializes `val` when returning `0` (`noErr`) with full byte size.
        unsafe {
            let status = AudioObjectGetPropertyData(
                obj,
                NonNull::from(&mut addr),
                0,
                core::ptr::null(),
                NonNull::from(&mut size),
                NonNull::new(val.as_mut_ptr().cast::<c_void>()).unwrap(),
            );
            (status == 0 && size as usize == core::mem::size_of::<T>()).then(|| val.assume_init())
        }
    }

    fn read_audio_output() -> (Option<u32>, Option<bool>, &'static str) {
        let Some(dev) = audio_prop::<AudioObjectID>(
            kAudioObjectSystemObject as AudioObjectID,
            kAudioHardwarePropertyDefaultOutputDevice,
            kAudioObjectPropertyScopeGlobal,
        )
        .filter(|&id| id != kAudioObjectUnknown) else {
            return (None, None, "none");
        };
        let tr = audio_prop::<u32>(dev, kAudioDevicePropertyTransportType, kAudioObjectPropertyScopeGlobal).unwrap_or(0);
        // Transport category only — never device or Bluetooth name.
        let kind = if tr == kAudioDeviceTransportTypeBuiltIn {
            "builtin"
        } else if tr == kAudioDeviceTransportTypeBluetooth || tr == kAudioDeviceTransportTypeBluetoothLE {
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
        let vol_pct = audio_prop::<f32>(dev, kAudioHardwareServiceDeviceProperty_VirtualMainVolume, out)
            .or_else(|| audio_prop::<f32>(dev, kAudioDevicePropertyVolumeScalar, out))
            .filter(|v| v.is_finite())
            .map(|v| (v.clamp(0.0, 1.0) * 100.0).round() as u32);
        let muted = audio_prop::<u32>(dev, kAudioDevicePropertyMute, out).map(|m| m != 0);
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
            if hz.is_finite() && hz > 1.0 { (hz * 10.0).round() as u32 } else { 0 }
        }
    }

    pub fn read_mac_sample() -> Vec<(&'static str, &'static str, String)> {
        autoreleasepool(|_| {
            let (vol_pct, muted, audio_out) = read_audio_output();
            let info = NSProcessInfo::processInfo();
            let thermal = match info.thermalState() {
                NSProcessInfoThermalState::Nominal => "nominal",
                NSProcessInfoThermalState::Fair => "fair",
                NSProcessInfoThermalState::Serious => "serious",
                NSProcessInfoThermalState::Critical => "critical",
                _ => "unknown",
            };
            let mut pairs = Vec::with_capacity(8);
            if let Some(v) = vol_pct {
                pairs.push(("volume", "level", format!("{:.2}", f64::from(v) / 100.0)));
            }
            if let Some(m) = muted {
                pairs.push(("volume", "muted", m.to_string()));
            }
            pairs.push(("mac_state", "audio_out", audio_out.into()));
            pairs.push(("mac_state", "thermal", thermal.into()));
            pairs.push(("mac_state", "low_power", info.isLowPowerModeEnabled().to_string()));
            pairs.push(("mac_state", "power", read_power_source().into()));
            let hz = read_main_display_deci_hz();
            if hz > 0 {
                pairs.push(("mac_state", "refresh_hz", format!("{:.1}", f64::from(hz) / 10.0)));
            }
            pairs
        })
    }

    pub fn read_mac_memory() -> Option<(u64, u64)> {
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
                let free_pages = u64::from(vm.free_count) + u64::from(vm.inactive_count);
                (
                    basic.resident_size / (1024 * 1024),
                    (free_pages * libc::vm_page_size as u64) / (1024 * 1024),
                )
            })
        }
    }
}

#[cfg(not(target_os = "macos"))]
mod imp {
    use super::HostInfo;

    pub fn read_host_info() -> HostInfo {
        HostInfo::default()
    }

    pub fn read_mac_sample() -> Vec<(&'static str, &'static str, String)> {
        vec![("mac_state", "audio_out", "none".into())]
    }

    pub fn read_mac_memory() -> Option<(u64, u64)> {
        None
    }
}
