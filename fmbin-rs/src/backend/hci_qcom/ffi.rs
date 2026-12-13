//! FFI boundary for Qualcomm's `libfm-hci.so` C ABI across Android 10..15.
//!
//! `libfm-hci.so` wraps HIDL `vendor.qti.hardware.fm@1.0::IFmHci` and AIDL `IFmHci`
//! transparently behind three exported C symbols: `fm_hci_init`, `fm_hci_transmit`,
//! and `fm_hci_close`.
//!
//! This is the ONLY file in `backend/hci_qcom/` containing `unsafe`. All raw vendor
//! pointers and C heap packet allocations are validated and isolated here.

use std::ffi::{CStr, c_int, c_uchar, c_void};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::ptr;
use std::sync::{Arc, Mutex, Weak};

use crate::backend::hci_qcom::protocol;
use crate::log::Logger;
use crate::log_msg;

const HCI_FFI_LOG: Logger = Logger::new("hci");

const FM_HCI_LOAD_PATHS: &[&CStr] = &[
    c"/system_ext/lib64/libfm-hci.so",
    c"/vendor/lib64/libfm-hci.so",
    c"/system/vendor/lib64/libfm-hci.so",
    c"/odm/lib64/libfm-hci.so",
    c"/system/lib64/libfm-hci.so",
    c"/system_ext/lib/libfm-hci.so",
    c"/vendor/lib/libfm-hci.so",
    c"/system/vendor/lib/libfm-hci.so",
    c"/odm/lib/libfm-hci.so",
    c"/system/lib/libfm-hci.so",
    c"libfm-hci.so",
];

/// Binary-compatible `fm_hci_callbacks_t` table passed to `fm_hci_init()`.
#[repr(C)]
struct FmHciCallbacks {
    process_event: extern "C" fn(*mut c_uchar) -> c_int,
    fm_hci_close_done: extern "C" fn() -> c_int,
}

/// Binary-compatible `fm_hci_hal_t` handle owned across `fm_hci_init()`..`fm_hci_close()`.
#[repr(C)]
struct FmHciHal {
    hci: *mut c_void,
    hal: *mut c_void,
    cb: *const FmHciCallbacks,
}

type FnFmHciInit = unsafe extern "C" fn(*mut FmHciHal) -> c_int;
type FnFmHciTransmit = unsafe extern "C" fn(*mut c_void, *mut c_void) -> c_int;
type FnFmHciClose = unsafe extern "C" fn(*mut c_void);

/// Safe callback receiver invoked by the `extern "C"` trampolines below.
pub trait HciEventHandler: Send + Sync {
    fn on_hci_event(&self, evt_code: u8, params: &[u8]);
    fn on_close_done(&self);
}

/// Safe abstraction over `libfm-hci.so` (implemented by `RealFmHciTransport` and test mocks).
pub trait FmHciTransport: Send + Sync {
    fn init(&self, handler: Arc<dyn HciEventHandler>) -> Result<(), &'static str>;
    fn transmit(&self, opcode: u16, payload: &[u8]) -> Result<(), i32>;
    fn close(&self);
}

static ACTIVE_HANDLER: Mutex<Option<Weak<dyn HciEventHandler>>> = Mutex::new(None);

fn with_active_handler(f: impl FnOnce(&dyn HciEventHandler)) {
    let handler = ACTIVE_HANDLER
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .as_ref()
        .and_then(Weak::upgrade);

    if let Some(h) = handler {
        f(h.as_ref());
    }
}

extern "C" fn process_event_cb(buf: *mut c_uchar) -> c_int {
    if buf.is_null() {
        return 0;
    }

    let _ = catch_unwind(AssertUnwindSafe(|| {
        let (evt_code, params) = unsafe {
            let ptr = buf as *const u8;
            let code = *ptr;
            let len = *ptr.add(1) as usize;
            let slice = std::slice::from_raw_parts(ptr.add(2), len);
            (code, slice)
        };

        with_active_handler(|h| h.on_hci_event(evt_code, params));
    }));
    0
}

extern "C" fn close_done_cb() -> c_int {
    let _ = catch_unwind(AssertUnwindSafe(|| {
        with_active_handler(|h| h.on_close_done());
        *ACTIVE_HANDLER.lock().unwrap_or_else(|e| e.into_inner()) = None;
    }));
    0
}

static HCI_CALLBACKS: FmHciCallbacks = FmHciCallbacks {
    process_event: process_event_cb,
    fm_hci_close_done: close_done_cb,
};

struct LoadedHci {
    _lib_handle: *mut c_void,
    hal: Box<FmHciHal>,
    transmit: FnFmHciTransmit,
    close: FnFmHciClose,
}

unsafe impl Send for LoadedHci {}

pub struct RealFmHciTransport {
    loaded: Mutex<Option<LoadedHci>>,
}

impl Default for RealFmHciTransport {
    fn default() -> Self {
        Self::new()
    }
}

impl RealFmHciTransport {
    pub fn new() -> Self {
        Self {
            loaded: Mutex::new(None),
        }
    }

    fn dlerror_str() -> String {
        unsafe {
            let p = libc::dlerror();

            if p.is_null() {
                "(unknown)".to_owned()
            } else {
                CStr::from_ptr(p).to_string_lossy().into_owned()
            }
        }
    }
}

impl FmHciTransport for RealFmHciTransport {
    fn init(&self, handler: Arc<dyn HciEventHandler>) -> Result<(), &'static str> {
        let mut guard = self.loaded.lock().unwrap();

        if guard.is_some() {
            return Ok(());
        }

        let mut handle: *mut c_void = ptr::null_mut();
        let mut loaded_path: &CStr = c"";

        for &c_path in FM_HCI_LOAD_PATHS {
            let h = unsafe { libc::dlopen(c_path.as_ptr(), libc::RTLD_NOW) };

            if !h.is_null() {
                handle = h;
                loaded_path = c_path;
                break;
            }
        }

        if handle.is_null() {
            let err = Self::dlerror_str();
            log_msg!(HCI_FFI_LOG, "open", "dlopen failed for libfm-hci.so: {err}");
            return Err("failed to load libfm-hci.so");
        }

        let init_sym = unsafe { libc::dlsym(handle, c"fm_hci_init".as_ptr()) };
        let tx_sym = unsafe { libc::dlsym(handle, c"fm_hci_transmit".as_ptr()) };
        let close_sym = unsafe { libc::dlsym(handle, c"fm_hci_close".as_ptr()) };

        if init_sym.is_null() || tx_sym.is_null() || close_sym.is_null() {
            log_msg!(HCI_FFI_LOG, "open", "missing libfm-hci.so symbols");
            unsafe { libc::dlclose(handle) };
            return Err("libfm-hci.so missing required symbols");
        }

        let init_fn: FnFmHciInit = unsafe { std::mem::transmute(init_sym) };
        let transmit_fn: FnFmHciTransmit = unsafe { std::mem::transmute(tx_sym) };
        let close_fn: FnFmHciClose = unsafe { std::mem::transmute(close_sym) };

        // `libfm-hci.so`'s `fm_hci_init()` explicitly rejects `!hci_hal->hal` with
        // `FM_HC_STATUS_NULL_POINTER` (6); it never dereferences `hal`, only stores it.
        let mut hal = Box::new(FmHciHal {
            hci: ptr::null_mut(),
            hal: (self as *const Self) as *mut c_void,
            cb: &HCI_CALLBACKS,
        });

        *ACTIVE_HANDLER.lock().unwrap() = Some(Arc::downgrade(&handler));
        log_msg!(
            HCI_FFI_LOG,
            "open",
            "calling fm_hci_init via {}",
            loaded_path.to_string_lossy()
        );

        let ret = unsafe { init_fn(&mut *hal) };

        if ret != protocol::FM_HC_STATUS_SUCCESS as c_int || hal.hci.is_null() {
            log_msg!(
                HCI_FFI_LOG,
                "open",
                "fm_hci_init failed ret={ret} hci={:?}",
                hal.hci
            );
            *ACTIVE_HANDLER.lock().unwrap() = None;
            unsafe { libc::dlclose(handle) };
            return Err("fm_hci_init failed");
        }

        *guard = Some(LoadedHci {
            _lib_handle: handle,
            hal,
            transmit: transmit_fn,
            close: close_fn,
        });
        log_msg!(HCI_FFI_LOG, "open", "fm_hci_init ok");
        Ok(())
    }

    fn transmit(&self, opcode: u16, payload: &[u8]) -> Result<(), i32> {
        let len = u8::try_from(payload.len()).map_err(|_| -1)?;

        let (hci, transmit_fn) = {
            let guard = self.loaded.lock().unwrap();
            let Some(loaded) = guard.as_ref() else {
                return Err(-1);
            };
            (loaded.hal.hci, loaded.transmit)
        };

        if hci.is_null() {
            return Err(-1);
        }

        // Packed `fm_command_header_t`: 2-byte LE opcode + 1-byte len + `len` payload bytes.
        // Must be allocated via C `calloc` because `libfm-hci.so` calls C `free()` after enqueue.
        let total = 3usize + (len as usize);
        let raw = unsafe { libc::calloc(1, total) } as *mut u8;

        if raw.is_null() {
            return Err(-1);
        }

        unsafe {
            let op_bytes = opcode.to_le_bytes();
            *raw = op_bytes[0];
            *raw.add(1) = op_bytes[1];
            *raw.add(2) = len;

            if !payload.is_empty() {
                ptr::copy_nonoverlapping(payload.as_ptr(), raw.add(3), payload.len());
            }
        }

        let ret = unsafe { transmit_fn(hci, raw.cast()) };

        if ret != protocol::FM_HC_STATUS_SUCCESS as c_int {
            // `libfm-hci.so` frees the packet only after successful enqueue.
            unsafe { libc::free(raw.cast()) };
            return Err(ret);
        }

        Ok(())
    }

    fn close(&self) {
        let closed = {
            let mut guard = self.loaded.lock().unwrap();
            guard.take()
        };

        if let Some(loaded) = closed {
            if !loaded.hal.hci.is_null() {
                unsafe { (loaded.close)(loaded.hal.hci) };
            }
            // Keep `_lib_handle` loaded so vendor threads/destructors do not race with `dlclose`.
            let _ = loaded._lib_handle;
        }
    }
}
