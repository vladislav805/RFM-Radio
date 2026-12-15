use std::ffi::CString;
use std::path::Path;

#[cfg(target_os = "android")]
use crate::log::Logger;
#[cfg(target_os = "android")]
use crate::log_msg;

#[cfg(target_os = "android")]
const AUDIO_LOG: Logger = Logger::new("audio");

#[cfg(target_os = "android")]
unsafe extern "C" {
    fn __system_property_get(name: *const libc::c_char, value: *mut libc::c_char) -> libc::c_int;
    fn __system_property_set(name: *const libc::c_char, value: *const libc::c_char) -> libc::c_int;
}

pub const SYSTEM_PROPERTY_BUFFER_SIZE: usize = 128;

pub fn read_system_property(name: &str) -> String {
    #[cfg(target_os = "android")]
    {
        let Ok(c_name) = CString::new(name) else {
            return String::new();
        };

        let mut buf = [0u8; SYSTEM_PROPERTY_BUFFER_SIZE];
        let len = unsafe { __system_property_get(c_name.as_ptr(), buf.as_mut_ptr().cast()) };

        if len <= 0 {
            return String::new();
        }

        let end = (len as usize).min(buf.len());
        let nul_pos = buf[..end].iter().position(|&b| b == 0).unwrap_or(end);
        String::from_utf8_lossy(&buf[..nul_pos]).into_owned()
    }
    #[cfg(not(target_os = "android"))]
    {
        let _ = name;
        String::new()
    }
}

pub fn write_system_property(name: &str, value: &str) -> bool {
    #[cfg(target_os = "android")]
    {
        let (Ok(c_name), Ok(c_value)) = (CString::new(name), CString::new(value)) else {
            return false;
        };

        unsafe { __system_property_set(c_name.as_ptr(), c_value.as_ptr()) == 0 }
    }
    #[cfg(not(target_os = "android"))]
    {
        let _ = (name, value);
        true
    }
}

pub fn file_exists(path: &str) -> bool {
    Path::new(path).exists()
}

pub fn is_executable_file(path: &str) -> bool {
    let Ok(c_path) = CString::new(path) else {
        return false;
    };

    unsafe { libc::access(c_path.as_ptr(), libc::X_OK) == 0 }
}

pub fn run_shell_command(command: &str) -> i32 {
    #[cfg(target_os = "android")]
    {
        let Ok(c_cmd) = CString::new(command) else {
            return -1;
        };

        unsafe { libc::system(c_cmd.as_ptr()) }
    }
    #[cfg(not(target_os = "android"))]
    {
        let _ = command;
        0
    }
}

/// Routes FM audio between headset and speaker via Android's AudioPolicyService.
///
/// On Android 11+ (including Samsung OneUI), `AudioSystem.setForceUse()` from the
/// unprivileged app fails with -1 (`MODIFY_AUDIO_ROUTING` denied). Running inside
/// `fmbin` (uid 0) calls `android::AudioSystem::setForceUse` directly via `dlopen`.
pub fn set_audio_force_use(usage: i32, config: i32) -> Result<(), &'static str> {
    #[cfg(target_os = "android")]
    {
        use std::ffi::CStr;
        use std::sync::Mutex;

        type FnSetForceUse = unsafe extern "C" fn(libc::c_int, libc::c_int) -> libc::c_int;

        const SYMBOL: &[u8] =
            b"_ZN7android11AudioSystem11setForceUseE24audio_policy_force_use_t25audio_policy_forced_cfg_t\0";
        const AUDIO_LIBS: &[&CStr] = &[c"libaudioclient.so", c"libmedia.so"];

        // Cache the resolved function pointer (keeping the owning dlopen handle resident
        // for the process lifetime) so repeated headset/speaker toggles do not leak dlopen refs.
        static CACHED_FN: Mutex<Option<FnSetForceUse>> = Mutex::new(None);

        let set_force_use = {
            let mut guard = CACHED_FN.lock().unwrap_or_else(|e| e.into_inner());

            if let Some(f) = *guard {
                f
            } else {
                let mut resolved: Option<FnSetForceUse> = None;

                for &lib in AUDIO_LIBS {
                    let handle = unsafe { libc::dlopen(lib.as_ptr(), libc::RTLD_LAZY) };

                    if handle.is_null() {
                        continue;
                    }

                    let sym = unsafe { libc::dlsym(handle, SYMBOL.as_ptr().cast()) };

                    if sym.is_null() {
                        // Release failed library handle before trying the next candidate.
                        unsafe { libc::dlclose(handle) };
                        continue;
                    }

                    let func: FnSetForceUse = unsafe { std::mem::transmute(sym) };
                    resolved = Some(func);
                    break;
                }

                let Some(func) = resolved else {
                    let err = unsafe {
                        let p = libc::dlerror();

                        if p.is_null() {
                            "unknown"
                        } else {
                            CStr::from_ptr(p).to_str().unwrap_or("unknown")
                        }
                    };
                    log_msg!(
                        AUDIO_LOG,
                        "set_force_use",
                        "failed to resolve AudioSystem::setForceUse: {err}"
                    );
                    return Err("ERR_FAILED");
                };

                *guard = Some(func);
                func
            }
        };

        let ret = unsafe { set_force_use(usage, config) };
        log_msg!(
            AUDIO_LOG,
            "set_force_use",
            "usage={usage} config={config} ret={ret}"
        );

        if ret != 0 {
            return Err("ERR_FAILED");
        }

        Ok(())
    }
    #[cfg(not(target_os = "android"))]
    {
        let _ = (usage, config);
        Ok(())
    }
}
