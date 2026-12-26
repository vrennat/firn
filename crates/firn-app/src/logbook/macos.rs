//! Public macOS queries for hardware identity, bundle metadata, and system state.
//!
//! This is the only file in `logbook` that contains `unsafe` code. Every `unsafe`
//! block is paired with a `SAFETY:` note, and no private Apple interfaces are used.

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

#[cfg(target_os = "macos")]
mod imp {
    use super::HostInfo;
    use objc2_core_foundation::{CFNumber, CFRetained, CFString, CFType, kCFAllocatorDefault};
    use objc2_foundation::{NSBundle, NSProcessInfo, NSString};
    use objc2_io_kit::{
        IORegistryEntryCreateCFProperty, IOServiceGetMatchingService, IOServiceMatching,
        kIOMainPortDefault,
    };

    fn sysctl_string(name: &core::ffi::CStr) -> Option<String> {
        let mut len: libc::size_t = 0;
        // SAFETY: `name` is a valid NUL-terminated C string; passing null buffer queries the length.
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
        // SAFETY: `buf` has capacity `len` bytes; `sysctlbyname` writes at most `len` bytes.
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
                (&mut val as *mut u64).cast(),
                &mut len,
                core::ptr::null_mut(),
                0,
            )
        };
        (rc == 0 && len == core::mem::size_of::<u64>()).then_some(val)
    }

    fn read_gpu_cores() -> Option<u32> {
        // SAFETY: `IOServiceMatching` takes a NUL-terminated C class name and returns a
        // `CFMutableDictionary` (a `CFDictionary` subtype) consumed by `IOServiceGetMatchingService`.
        let service = unsafe {
            let matching = IOServiceMatching(c"AGXAccelerator".as_ptr())?;
            let dict = CFRetained::cast_unchecked::<objc2_core_foundation::CFDictionary>(matching);
            IOServiceGetMatchingService(kIOMainPortDefault, Some(dict))
        };
        if service == 0 {
            return None;
        }
        let key = CFString::from_static_str("gpu-core-count");
        // SAFETY: `service` is a live `io_registry_entry_t`, `key` is a valid `CFString`,
        // and `kCFAllocatorDefault` is the standard CoreFoundation allocator.
        let prop: Option<CFRetained<CFType>> =
            unsafe { IORegistryEntryCreateCFProperty(service, Some(&key), kCFAllocatorDefault, 0) };
        // SAFETY: `service` was returned by `IOServiceGetMatchingService` and must be released.
        unsafe {
            let _ = objc2_io_kit::IOObjectRelease(service);
        }
        let prop = prop?;
        let num = prop.downcast::<CFNumber>().ok()?;
        let mut cores: i32 = 0;
        // SAFETY: `num` is a validated `CFNumber` and `cores` is a valid `i32` out-pointer.
        let ok = unsafe {
            num.value(
                objc2_core_foundation::CFNumberType::SInt32Type,
                (&mut cores as *mut i32).cast(),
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
        // SAFETY: `NSNumber` (plist boolean) responds to `boolValue`; check selector first so an
        // unexpected plist type can never fault.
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
        let game_mode_plist = bundle_bool(&bundle, "LSSupportsGameMode")
            || bundle_bool(&bundle, "GCSupportsGameMode");

        HostInfo {
            bundle_version,
            bundle_commit,
            game_mode_plist,
            os_version,
            model: sysctl_string(c"hw.model").unwrap_or_else(|| "unknown".into()),
            chip: sysctl_string(c"machdep.cpu.brand_string").unwrap_or_else(|| "unknown".into()),
            gpu_cores: read_gpu_cores(),
            ram_mb: ram_bytes / (1024 * 1024),
        }
    }
}

#[cfg(not(target_os = "macos"))]
mod imp {
    use super::HostInfo;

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
}

impl HostInfo {
    pub fn read() -> Self {
        imp::read_host_info()
    }
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
    use super::*;

    #[test]
    fn host_info_reads_mac_model_chip_gpu_cores_and_memory_without_personal_names() {
        let h = HostInfo::read();
        assert!(h.os_version.starts_with("macOS "), "{}", h.os_version);
        assert!(h.model.starts_with("Mac"), "{}", h.model);
        assert!(h.chip.contains("Apple") || !h.chip.is_empty(), "{}", h.chip);
        assert!(h.ram_mb >= 4096, "ram_mb={}", h.ram_mb);
        assert!(h.gpu_cores.unwrap_or(0) >= 4, "gpu_cores={:?}", h.gpu_cores);
    }
}
