//! macOS host hardware/bundle metadata (`HostInfo`) and ~5.5 Hz background Mac state
//! poller (`MacPoller`: output volume within < 0.3 s, mute, output transport kind,
//! thermal state, low power mode, power source, screen refresh rate, and 10 s memory).
//!
//! Every `unsafe` block in the logbook lives in this file and is paired with a
//! `SAFETY:` comment. Only public Apple interfaces are used.

use std::fmt::Write as _;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::time::{Duration, Instant};

/// Sentinel stored in `AtomicU64` timestamps when no event has occurred yet.
pub const NO_TIMESTAMP_MS: u64 = u64::MAX;

/// Static description of the Mac and app bundle read once at session startup.
#[derive(Clone, Debug, Default)]
pub struct HostInfo {
    pub bundle_version: String,
    pub bundle_commit: String,
    pub game_mode_plist: bool,
    pub os_version: String,
    pub model: String,
    pub chip: String,
    pub gpu_cores: Option<u32>,
    pub ram_mb: u64,
}

/// Dynamic Mac state polled ~5.5 times per second (every 180 ms, < 0.3 s volume latency).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MacState {
    pub volume_milli: Option<u32>,
    pub muted: Option<bool>,
    pub audio_out: &'static str,
    pub thermal: &'static str,
    pub low_power: bool,
    pub power: &'static str,
    pub refresh_deci_hz: u32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MacMemory {
    pub game_mb: u64,
    pub free_mb: u64,
}

impl MacState {
    pub fn format_initial(&self, ms: u64) -> String {
        let mut line = String::with_capacity(160);
        let _ = write!(line, "{ms} mac_state");
        if let Some(v) = self.volume_milli {
            let _ = write!(line, " volume={:.2}", f64::from(v) / 1000.0);
        }
        if let Some(m) = self.muted {
            let _ = write!(line, " muted={m}");
        }
        let _ = write!(
            line,
            " audio_out={} thermal={} low_power={} power={}",
            self.audio_out, self.thermal, self.low_power, self.power
        );
        if self.refresh_deci_hz > 0 {
            let _ = write!(
                line,
                " refresh_hz={:.1}",
                f64::from(self.refresh_deci_hz) / 10.0
            );
        }
        line.push('\n');
        line
    }

    /// Pure diff between two consecutive Mac readings; emits lines only for changed fields,
    /// returning `(lines, volume_or_mute_changed)`. Tags `near_hitch_ms=<dt>` if a frame
    /// hitch or slow stretch occurred within 2 s before this volume change was polled.
    pub fn diff_lines(
        &self,
        next: &Self,
        ms: u64,
        last_anomaly_ms: Option<u64>,
    ) -> (Vec<String>, bool) {
        let mut out = Vec::new();
        let vol_changed = match (self.volume_milli, next.volume_milli) {
            (Some(a), Some(b)) => a.abs_diff(b) >= 5,
            (a, b) => a != b,
        };
        let vol_or_mute = vol_changed || self.muted != next.muted;
        if vol_or_mute {
            let fmt_v = |v: Option<u32>| {
                v.map_or_else(
                    || "none".into(),
                    |x| format!("{:.2}", f64::from(x) / 1000.0),
                )
            };
            let fmt_m = |m: Option<bool>| m.map_or_else(|| "none".into(), |b| b.to_string());
            let mut line = format!(
                "{ms} volume level={} prev={} muted={} prev_muted={} audio_out={}",
                fmt_v(next.volume_milli),
                fmt_v(self.volume_milli),
                fmt_m(next.muted),
                fmt_m(self.muted),
                next.audio_out
            );
            if let Some(anom_ms) = last_anomaly_ms {
                let delta = ms.abs_diff(anom_ms);
                if delta <= 2000 {
                    let _ = write!(line, " near_hitch_ms={delta}");
                }
            }
            line.push('\n');
            out.push(line);
        }
        if self.audio_out != next.audio_out {
            out.push(format!(
                "{ms} audio_out kind={} prev={}\n",
                next.audio_out, self.audio_out
            ));
        }
        if self.thermal != next.thermal {
            out.push(format!(
                "{ms} mac_state key=thermal value={} prev={}\n",
                next.thermal, self.thermal
            ));
        }
        if self.low_power != next.low_power {
            out.push(format!(
                "{ms} mac_state key=low_power value={} prev={}\n",
                next.low_power, self.low_power
            ));
        }
        if self.power != next.power {
            out.push(format!(
                "{ms} mac_state key=power value={} prev={}\n",
                next.power, self.power
            ));
        }
        if self.refresh_deci_hz != next.refresh_deci_hz && next.refresh_deci_hz > 0 {
            out.push(format!(
                "{ms} mac_state key=refresh_hz value={:.1} prev={:.1}\n",
                f64::from(next.refresh_deci_hz) / 10.0,
                f64::from(self.refresh_deci_hz) / 10.0
            ));
        }
        (out, vol_or_mute)
    }
}

pub struct MacPoller {
    stop: Arc<AtomicBool>,
    refresh_deci_hz: Arc<AtomicU32>,
    handle: Option<std::thread::JoinHandle<()>>,
}

impl MacPoller {
    pub fn spawn(
        initial_refresh_hz: f64,
        last_volume_ms: Arc<AtomicU64>,
        last_anomaly_ms: Arc<AtomicU64>,
        mut emit: impl FnMut(u64, String) + Send + 'static,
        clock_ms: impl Fn() -> u64 + Send + 'static,
    ) -> Self {
        let stop = Arc::new(AtomicBool::new(false));
        let deci = if initial_refresh_hz > 0.0 {
            (initial_refresh_hz * 10.0).round() as u32
        } else {
            0
        };
        let refresh_deci_hz = Arc::new(AtomicU32::new(deci));
        let stop_thread = Arc::clone(&stop);
        let refresh_thread = Arc::clone(&refresh_deci_hz);

        let handle = std::thread::Builder::new()
            .name("firn-mac-state".into())
            .spawn(move || {
                let mut prev = imp::read_mac_state(refresh_thread.load(Ordering::Relaxed));
                let ms0 = clock_ms();
                emit(ms0, prev.format_initial(ms0));
                if let Some(mem) = imp::read_mac_memory() {
                    emit(
                        ms0,
                        format!(
                            "{ms0} memory game_mb={} free_mb={}\n",
                            mem.game_mb, mem.free_mb
                        ),
                    );
                }
                let mut last_mem = Instant::now();
                while !stop_thread.load(Ordering::Relaxed) {
                    std::thread::park_timeout(Duration::from_millis(180));
                    if stop_thread.load(Ordering::Relaxed) {
                        break;
                    }
                    let ms = clock_ms();
                    let next = imp::read_mac_state(refresh_thread.load(Ordering::Relaxed));
                    if next != prev {
                        let raw_anom = last_anomaly_ms.load(Ordering::Relaxed);
                        let anom_opt = (raw_anom != NO_TIMESTAMP_MS).then_some(raw_anom);
                        let (lines, vol_changed) = prev.diff_lines(&next, ms, anom_opt);
                        if vol_changed {
                            last_volume_ms.store(ms, Ordering::Relaxed);
                        }
                        for line in lines {
                            emit(ms, line);
                        }
                        prev = next;
                    }
                    if last_mem.elapsed() >= Duration::from_secs(10) {
                        last_mem = Instant::now();
                        if let Some(mem) = imp::read_mac_memory() {
                            emit(
                                ms,
                                format!(
                                    "{ms} memory game_mb={} free_mb={}\n",
                                    mem.game_mb, mem.free_mb
                                ),
                            );
                        }
                    }
                }
            })
            .ok();

        Self {
            stop,
            refresh_deci_hz,
            handle,
        }
    }

    pub fn set_refresh_hz(&self, hz: f64) {
        if hz > 0.0 {
            self.refresh_deci_hz
                .store((hz * 10.0).round() as u32, Ordering::Relaxed);
        }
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
    use core::ffi::c_void;
    use core::ptr::NonNull;

    use super::{HostInfo, MacMemory, MacState};
    use objc2::rc::autoreleasepool;
    use objc2_audio_toolbox::kAudioHardwareServiceDeviceProperty_VirtualMainVolume;
    use objc2_core_audio::{
        AudioObjectGetPropertyData, AudioObjectID, AudioObjectPropertyAddress,
        AudioObjectPropertyElement, AudioObjectPropertyScope, AudioObjectPropertySelector,
        kAudioDevicePropertyMute, kAudioDevicePropertyTransportType,
        kAudioDevicePropertyVolumeScalar, kAudioDeviceTransportTypeAggregate,
        kAudioDeviceTransportTypeAirPlay, kAudioDeviceTransportTypeBluetooth,
        kAudioDeviceTransportTypeBluetoothLE, kAudioDeviceTransportTypeBuiltIn,
        kAudioDeviceTransportTypeDisplayPort, kAudioDeviceTransportTypeHDMI,
        kAudioDeviceTransportTypeThunderbolt, kAudioDeviceTransportTypeUSB,
        kAudioDeviceTransportTypeVirtual, kAudioHardwarePropertyDefaultOutputDevice,
        kAudioObjectPropertyElementMain, kAudioObjectPropertyScopeGlobal,
        kAudioObjectPropertyScopeOutput, kAudioObjectSystemObject, kAudioObjectUnknown,
    };
    use objc2_core_foundation::{
        CFDictionary, CFNumber, CFRetained, CFString, CFType, kCFAllocatorDefault,
    };
    use objc2_foundation::{NSBundle, NSProcessInfo, NSProcessInfoThermalState, NSString};
    use objc2_io_kit::{
        IOPSCopyPowerSourcesInfo, IORegistryEntryCreateCFProperty, IOServiceGetMatchingService,
        IOServiceMatching, kIOMainPortDefault,
    };

    // SAFETY: Public C function in Apple's `IOKit.framework` (`IOPowerSources.h`); declared
    // directly with raw pointer return because it follows CoreFoundation's Get Rule (unowned).
    #[link(name = "IOKit", kind = "framework")]
    unsafe extern "C" {
        fn IOPSGetProvidingPowerSourceType(blob: *const CFType) -> *const CFString;
    }

    // SAFETY: Public C display-mode query functions in Apple's `CoreGraphics.framework`.
    #[link(name = "CoreGraphics", kind = "framework")]
    unsafe extern "C" {
        fn CGMainDisplayID() -> u32;
        fn CGDisplayCopyDisplayMode(display: u32) -> *mut c_void;
        fn CGDisplayModeGetRefreshRate(mode: *mut c_void) -> f64;
        fn CGDisplayModeRelease(mode: *mut c_void);
    }

    fn sysctl_string(name: &core::ffi::CStr) -> Option<String> {
        let mut len: libc::size_t = 0;
        // SAFETY: `name` is a NUL-terminated C string; null output buffer queries byte size.
        let rc = unsafe {
            libc::sysctlbyname(
                name.as_ptr(),
                core::ptr::null_mut(),
                &mut len,
                core::ptr::null_mut(),
                0,
            )
        };
        if rc != 0 || len == 0 || len > 256 {
            return None;
        }
        let mut buf = vec![0u8; len];
        // SAFETY: `buf` has capacity `len`; `sysctlbyname` writes at most `len` bytes.
        let rc = unsafe {
            libc::sysctlbyname(
                name.as_ptr(),
                buf.as_mut_ptr().cast(),
                &mut len,
                core::ptr::null_mut(),
                0,
            )
        };
        if rc != 0 {
            return None;
        }
        buf.truncate(len);
        while buf.last() == Some(&0) {
            buf.pop();
        }
        String::from_utf8(buf)
            .ok()
            .map(|s| s.trim().to_owned())
            .filter(|s| !s.is_empty())
    }

    fn sysctl_u64(name: &core::ffi::CStr) -> Option<u64> {
        let mut val: u64 = 0;
        let mut len = core::mem::size_of::<u64>();
        // SAFETY: `name` is NUL-terminated and `val` is an 8-byte `u64` buffer matching `len`.
        let rc = unsafe {
            libc::sysctlbyname(
                name.as_ptr(),
                core::ptr::from_mut(&mut val).cast(),
                &mut len,
                core::ptr::null_mut(),
                0,
            )
        };
        (rc == 0 && len == core::mem::size_of::<u64>()).then_some(val)
    }

    fn read_gpu_cores() -> Option<u32> {
        // SAFETY: `IOServiceMatching` returns a `CFMutableDictionary` (`CFDictionary` subtype)
        // whose +1 reference is consumed by `IOServiceGetMatchingService`.
        let service = unsafe {
            let matching = IOServiceMatching(c"AGXAccelerator".as_ptr())?;
            let dict = CFRetained::cast_unchecked::<CFDictionary>(matching);
            IOServiceGetMatchingService(kIOMainPortDefault, Some(dict))
        };
        if service == 0 {
            return None;
        }
        let key = CFString::from_static_str("gpu-core-count");
        // SAFETY: `service` is a valid `io_registry_entry_t` and `key` is a static `CFString`.
        let prop: Option<CFRetained<CFType>> =
            unsafe { IORegistryEntryCreateCFProperty(service, Some(&key), kCFAllocatorDefault, 0) };
        let _ = objc2_io_kit::IOObjectRelease(service);
        let prop = prop?;
        let num = prop.downcast::<CFNumber>().ok()?;
        let mut cores: i32 = 0;
        // SAFETY: `num` is a valid `CFNumber` and `cores` is a valid `i32` out-pointer.
        let ok = unsafe {
            num.value(
                objc2_core_foundation::CFNumberType::SInt32Type,
                core::ptr::from_mut(&mut cores).cast(),
            )
        };
        (ok && cores > 0).then_some(cores as u32)
    }

    fn bundle_string(bundle: &NSBundle, key: &str) -> Option<String> {
        let ns_key = NSString::from_str(key);
        let obj = bundle.objectForInfoDictionaryKey(&ns_key)?;
        let ns_str = obj.downcast::<NSString>().ok()?;
        let s = ns_str.to_string();
        (!s.trim().is_empty()).then_some(s)
    }

    fn bundle_bool(bundle: &NSBundle, key: &str) -> bool {
        let ns_key = NSString::from_str(key);
        let Some(obj) = bundle.objectForInfoDictionaryKey(&ns_key) else {
            return false;
        };
        // SAFETY: `respondsToSelector:` guards `boolValue` before messaging the plist object.
        unsafe {
            let responds: objc2::runtime::Bool =
                objc2::msg_send![&*obj, respondsToSelector: objc2::sel!(boolValue)];
            if responds.as_bool() {
                let v: objc2::runtime::Bool = objc2::msg_send![&*obj, boolValue];
                v.as_bool()
            } else {
                false
            }
        }
    }

    pub fn read_host_info() -> HostInfo {
        autoreleasepool(|_| {
            let info = NSProcessInfo::processInfo();
            let ver = info.operatingSystemVersion();
            let os_version = format!(
                "macOS {}.{}.{}",
                ver.majorVersion, ver.minorVersion, ver.patchVersion
            );
            let ram_bytes = sysctl_u64(c"hw.memsize").unwrap_or_else(|| info.physicalMemory());
            let bundle = NSBundle::mainBundle();
            let short_ver = bundle_string(&bundle, "CFBundleShortVersionString");
            let build_ver = bundle_string(&bundle, "CFBundleVersion");
            let bundle_version = match (short_ver, build_ver) {
                (Some(s), Some(b)) if s != b => format!("{s} ({b})"),
                (Some(s), _) => s,
                (None, Some(b)) => b,
                (None, None) => "unbundled".into(),
            };
            let bundle_commit =
                bundle_string(&bundle, "FirnCommit").unwrap_or_else(|| "unbundled".into());
            // Note: macOS provides no public runtime query for whether Game Mode is currently
            // active; we record whether the app bundle plist declares Game Mode support.
            let game_mode_plist = bundle_bool(&bundle, "LSSupportsGameMode")
                || bundle_bool(&bundle, "GCSupportsGameMode");

            HostInfo {
                bundle_version,
                bundle_commit,
                game_mode_plist,
                os_version,
                model: sysctl_string(c"hw.model").unwrap_or_else(|| "unknown".into()),
                chip: sysctl_string(c"machdep.cpu.brand_string")
                    .unwrap_or_else(|| "unknown".into()),
                gpu_cores: read_gpu_cores(),
                ram_mb: ram_bytes / (1024 * 1024),
            }
        })
    }

    fn audio_prop<T: Copy>(
        obj: AudioObjectID,
        selector: AudioObjectPropertySelector,
        scope: AudioObjectPropertyScope,
        element: AudioObjectPropertyElement,
    ) -> Option<T> {
        let mut addr = AudioObjectPropertyAddress {
            mSelector: selector,
            mScope: scope,
            mElement: element,
        };
        let mut size = core::mem::size_of::<T>() as u32;
        let mut val = core::mem::MaybeUninit::<T>::zeroed();
        // SAFETY: `addr`, `size`, and `val` are properly aligned stack values of `size_of::<T>()`
        // bytes; `AudioObjectGetPropertyData` writes `T` and returns `0` (`noErr`) with full size.
        unsafe {
            let status = AudioObjectGetPropertyData(
                obj,
                NonNull::from(&mut addr),
                0,
                core::ptr::null(),
                NonNull::from(&mut size),
                NonNull::new(val.as_mut_ptr().cast::<c_void>()).unwrap(),
            );
            if status == 0 && size as usize == core::mem::size_of::<T>() {
                Some(val.assume_init())
            } else {
                None
            }
        }
    }

    fn read_audio_output() -> (Option<u32>, Option<bool>, &'static str) {
        let Some(dev) = audio_prop::<AudioObjectID>(
            kAudioObjectSystemObject as AudioObjectID,
            kAudioHardwarePropertyDefaultOutputDevice,
            kAudioObjectPropertyScopeGlobal,
            kAudioObjectPropertyElementMain,
        )
        .filter(|&id| id != kAudioObjectUnknown) else {
            return (None, None, "none");
        };

        let transport = audio_prop::<u32>(
            dev,
            kAudioDevicePropertyTransportType,
            kAudioObjectPropertyScopeGlobal,
            kAudioObjectPropertyElementMain,
        )
        .unwrap_or(0);
        // Report transport category only — never device or Bluetooth name.
        let kind = if transport == kAudioDeviceTransportTypeBuiltIn {
            "builtin"
        } else if transport == kAudioDeviceTransportTypeBluetooth
            || transport == kAudioDeviceTransportTypeBluetoothLE
        {
            "bluetooth"
        } else if transport == kAudioDeviceTransportTypeUSB {
            "usb"
        } else if transport == kAudioDeviceTransportTypeHDMI {
            "hdmi"
        } else if transport == kAudioDeviceTransportTypeDisplayPort {
            "displayport"
        } else if transport == kAudioDeviceTransportTypeAirPlay {
            "airplay"
        } else if transport == kAudioDeviceTransportTypeThunderbolt {
            "thunderbolt"
        } else if transport == kAudioDeviceTransportTypeVirtual
            || transport == kAudioDeviceTransportTypeAggregate
        {
            "virtual"
        } else {
            "other"
        };

        let vol = audio_prop::<f32>(
            dev,
            kAudioHardwareServiceDeviceProperty_VirtualMainVolume,
            kAudioObjectPropertyScopeOutput,
            kAudioObjectPropertyElementMain,
        )
        .or_else(|| {
            audio_prop::<f32>(
                dev,
                kAudioDevicePropertyVolumeScalar,
                kAudioObjectPropertyScopeOutput,
                kAudioObjectPropertyElementMain,
            )
        })
        .or_else(|| {
            let l = audio_prop::<f32>(
                dev,
                kAudioDevicePropertyVolumeScalar,
                kAudioObjectPropertyScopeOutput,
                1,
            );
            let r = audio_prop::<f32>(
                dev,
                kAudioDevicePropertyVolumeScalar,
                kAudioObjectPropertyScopeOutput,
                2,
            );
            match (l, r) {
                (Some(a), Some(b)) => Some(0.5 * (a + b)),
                (a, b) => a.or(b),
            }
        })
        .filter(|v| v.is_finite())
        .map(|v| (v.clamp(0.0, 1.0) * 1000.0).round() as u32);

        let muted = audio_prop::<u32>(
            dev,
            kAudioDevicePropertyMute,
            kAudioObjectPropertyScopeOutput,
            kAudioObjectPropertyElementMain,
        )
        .or_else(|| {
            audio_prop::<u32>(
                dev,
                kAudioDevicePropertyMute,
                kAudioObjectPropertyScopeOutput,
                1,
            )
        })
        .map(|m| m != 0);

        (vol, muted, kind)
    }

    fn read_power_source() -> &'static str {
        let Some(blob) = IOPSCopyPowerSourcesInfo() else {
            return "unknown";
        };
        // SAFETY: `blob` is a live `CFRetained<CFType>` from `IOPSCopyPowerSourcesInfo`; the
        // returned `CFString` pointer is borrowed from `blob` under CoreFoundation's Get Rule.
        let kind_str = unsafe {
            let raw = IOPSGetProvidingPowerSourceType(&*blob);
            if raw.is_null() {
                None
            } else {
                Some((&*raw).to_string())
            }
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

    pub fn read_mac_state(window_refresh_deci_hz: u32) -> MacState {
        autoreleasepool(|_| {
            let (volume_milli, muted, audio_out) = read_audio_output();
            let info = NSProcessInfo::processInfo();
            let thermal = match info.thermalState() {
                NSProcessInfoThermalState::Nominal => "nominal",
                NSProcessInfoThermalState::Fair => "fair",
                NSProcessInfoThermalState::Serious => "serious",
                NSProcessInfoThermalState::Critical => "critical",
                _ => "unknown",
            };
            let low_power = info.isLowPowerModeEnabled();
            let power = read_power_source();
            let refresh_deci_hz = if window_refresh_deci_hz > 0 {
                window_refresh_deci_hz
            } else {
                read_main_display_deci_hz()
            };
            MacState {
                volume_milli,
                muted,
                audio_out,
                thermal,
                low_power,
                power,
                refresh_deci_hz,
            }
        })
    }

    pub fn read_mac_memory() -> Option<MacMemory> {
        // SAFETY: `mach_task_basic_info` is a plain C integer POD struct; `mach_task_self()`
        // names the current task port and `count` matches `MACH_TASK_BASIC_INFO`.
        let (kr_task, resident) = unsafe {
            let mut basic: libc::mach_task_basic_info = core::mem::zeroed();
            let mut count = (core::mem::size_of::<libc::mach_task_basic_info>()
                / core::mem::size_of::<libc::natural_t>())
                as libc::mach_msg_type_number_t;
            let kr = libc::task_info(
                mach2::traps::mach_task_self(),
                libc::MACH_TASK_BASIC_INFO,
                core::ptr::from_mut(&mut basic).cast(),
                &mut count,
            );
            (kr, basic.resident_size)
        };
        if kr_task != libc::KERN_SUCCESS {
            return None;
        }

        // SAFETY: `vm_statistics64` is a plain C integer POD struct; `mach_host_self()` returns a
        // host port send right released via `mach_port_deallocate` right after `host_statistics64`.
        let (kr_host, free_pages, page_bytes) = unsafe {
            let mut vm: libc::vm_statistics64 = core::mem::zeroed();
            let mut vm_count = (core::mem::size_of::<libc::vm_statistics64>()
                / core::mem::size_of::<libc::integer_t>())
                as libc::mach_msg_type_number_t;
            let host = mach2::mach_init::mach_host_self();
            let kr = libc::host_statistics64(
                host,
                libc::HOST_VM_INFO64,
                core::ptr::from_mut(&mut vm).cast(),
                &mut vm_count,
            );
            let _ = mach2::mach_port::mach_port_deallocate(mach2::traps::mach_task_self(), host);
            let pages = u64::from(vm.free_count) + u64::from(vm.inactive_count);
            (kr, pages, libc::vm_page_size as u64)
        };
        if kr_host != libc::KERN_SUCCESS {
            return None;
        }
        Some(MacMemory {
            game_mb: resident / (1024 * 1024),
            free_mb: (free_pages * page_bytes) / (1024 * 1024),
        })
    }
}

#[cfg(not(target_os = "macos"))]
mod imp {
    use super::{HostInfo, MacMemory, MacState};

    pub fn read_host_info() -> HostInfo {
        HostInfo {
            bundle_version: "unbundled".into(),
            bundle_commit: "unbundled".into(),
            game_mode_plist: false,
            os_version: std::env::consts::OS.into(),
            model: std::env::consts::ARCH.into(),
            chip: "unknown".into(),
            gpu_cores: None,
            ram_mb: 0,
        }
    }

    pub fn read_mac_state(window_refresh_deci_hz: u32) -> MacState {
        MacState {
            volume_milli: None,
            muted: None,
            audio_out: "none",
            thermal: "unknown",
            low_power: false,
            power: "unknown",
            refresh_deci_hz: window_refresh_deci_hz,
        }
    }

    pub fn read_mac_memory() -> Option<MacMemory> {
        None
    }
}

impl HostInfo {
    pub fn read() -> Self {
        imp::read_host_info()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mac_state_diff_emits_only_changes_and_tags_nearby_hitches() {
        let a = MacState {
            volume_milli: Some(500),
            muted: Some(false),
            audio_out: "builtin",
            thermal: "nominal",
            low_power: false,
            power: "battery",
            refresh_deci_hz: 1200,
        };
        assert!(a.diff_lines(&a, 1000, None).0.is_empty());

        let mut b = a.clone();
        b.volume_milli = Some(562);
        b.thermal = "fair";
        let (lines, vol_changed) = a.diff_lines(&b, 4190, Some(4080));
        assert!(vol_changed);
        assert_eq!(
            lines,
            vec![
                "4190 volume level=0.56 prev=0.50 muted=false prev_muted=false audio_out=builtin near_hitch_ms=110\n",
                "4190 mac_state key=thermal value=fair prev=nominal\n",
            ]
        );

        #[cfg(target_os = "macos")]
        {
            let host = HostInfo::read();
            assert!(host.os_version.starts_with("macOS ") && host.ram_mb > 1024);
            let st = imp::read_mac_state(1200);
            assert!(matches!(
                st.audio_out,
                "builtin"
                    | "bluetooth"
                    | "usb"
                    | "hdmi"
                    | "displayport"
                    | "airplay"
                    | "thunderbolt"
                    | "virtual"
                    | "other"
                    | "none"
            ));
            let mem = imp::read_mac_memory().expect("Mach memory stats");
            assert!(mem.game_mb > 0 && mem.free_mb > 0);
        }
    }
}
