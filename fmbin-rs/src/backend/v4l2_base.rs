use std::sync::Arc;
use std::sync::atomic::{AtomicI32, Ordering};

use crate::log::Logger;
use crate::log_msg;
use crate::sys::v4l2::V4l2Device;

/// V4L2 tuner frequency multiplier (1 MHz / 62.5 Hz = 16000).
pub const V4L2_TUNE_MULTIPLIER: u32 = 16_000;

pub const fn freq_to_khz(freq: u32) -> u32 {
    ((freq as u64) * 1000 / (V4L2_TUNE_MULTIPLIER as u64)) as u32
}

pub const fn khz_to_freq(khz: u32) -> u32 {
    ((khz as u64) * (V4L2_TUNE_MULTIPLIER as u64) / 1000) as u32
}

/// Shared atomic V4L2 file-descriptor handle and control helpers.
pub struct V4l2Handle {
    pub log: Logger,
    pub dev: Arc<dyn V4l2Device>,
    fd_radio: AtomicI32,
}

impl V4l2Handle {
    pub fn new(log: Logger, dev: Arc<dyn V4l2Device>) -> Self {
        Self {
            log,
            dev,
            fd_radio: AtomicI32::new(-1),
        }
    }

    pub fn fd(&self) -> Option<i32> {
        let fd = self.fd_radio.load(Ordering::Acquire);
        (fd >= 0).then_some(fd)
    }

    pub fn open_device(&self, path: &str) -> bool {
        if self.fd_radio.load(Ordering::Acquire) >= 0 {
            return true;
        }

        match self.dev.open(path) {
            Ok(fd) => {
                let cas =
                    self.fd_radio
                        .compare_exchange(-1, fd, Ordering::AcqRel, Ordering::Acquire);

                if cas.is_err() {
                    self.dev.close(fd);
                    return true;
                }

                log_msg!(self.log, "open", "path={path} fd={fd}");
                true
            }
            Err(err) => {
                log_msg!(
                    self.log,
                    "open",
                    "path={path} failed, errno={:?} ({err})",
                    err.raw_os_error()
                );
                false
            }
        }
    }

    pub fn close_device(&self) {
        let fd = self.fd_radio.swap(-1, Ordering::AcqRel);

        if fd >= 0 {
            self.dev.close(fd);
        }
    }

    pub fn set_ctrl(&self, id: u32, value: i32) -> bool {
        let Some(fd) = self.fd() else {
            return false;
        };

        match self.dev.set_ctrl(fd, id, value) {
            Ok(()) => true,
            Err(err) => {
                log_msg!(
                    self.log,
                    "v4l2",
                    "set id=0x{id:x} value={value} failed, errno={:?} ({err})",
                    err.raw_os_error()
                );
                false
            }
        }
    }

    pub fn get_ctrl(&self, id: u32) -> Option<i32> {
        let fd = self.fd()?;

        match self.dev.get_ctrl(fd, id) {
            Ok(val) => Some(val),
            Err(err) => {
                log_msg!(
                    self.log,
                    "v4l2",
                    "get id=0x{id:x} failed, errno={:?} ({err})",
                    err.raw_os_error()
                );
                None
            }
        }
    }
}

impl Drop for V4l2Handle {
    fn drop(&mut self) {
        self.close_device();
    }
}
