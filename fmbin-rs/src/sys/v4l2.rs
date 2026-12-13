//! Safe abstraction over Linux V4L2 character device syscalls.
//!
//! All `unsafe` `ioctl`/`open`/`close`/`read`/`fcntl`/`poll` calls are localized here
//! so every V4L2 backend (`v4l2_qcom`, `v4l2_rtc6226`, `v4l2_exynos`) stays 100% safe Rust.

use std::ffi::CString;
use std::io;

use crate::sys::v4l2_abi;
pub use crate::sys::v4l2_abi::{
    V4L2_BUF_TYPE_PRIVATE, V4L2_CID_AUDIO_MUTE, V4L2_CID_AUDIO_VOLUME, V4L2_CID_TUNE_POWER_LEVEL,
    V4L2_DEEMPHASIS_50_US, V4L2_DEEMPHASIS_75_US, V4L2_MEMORY_USERPTR, V4L2_TUNER_MODE_MONO,
    V4L2_TUNER_MODE_STEREO, V4L2_TUNER_RADIO, V4L2_TUNER_SUB_STEREO, V4l2Capability, V4l2Control,
    V4l2Frequency, V4l2HwFreqSeek, V4l2Tuner,
};

/// Valid FIFO selectors for the Richwave RTC6226 driver's `read(fd, buf, selector)` ABI.
///
/// The driver overloads POSIX `read()`'s `count` argument as a FIFO index (`1..=5`, `11`, `12`).
/// Restricting `read_rtc6226_fifo` to this closed enum guarantees safe callers cannot pass an
/// arbitrary `usize > 256` that would overflow the 256-byte staging buffer on a regular fd.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(usize)]
pub enum Rtc6226Fifo {
    Events = 1,
    RtRds = 2,
    PsRds = 3,
    RawRds = 4,
    AfList = 5,
    RtPlus = 11,
    Ert = 12,
}

impl Rtc6226Fifo {
    pub const fn from_index(index: usize) -> Option<Self> {
        match index {
            1 => Some(Self::Events),
            2 => Some(Self::RtRds),
            3 => Some(Self::PsRds),
            4 => Some(Self::RawRds),
            5 => Some(Self::AfList),
            11 => Some(Self::RtPlus),
            12 => Some(Self::Ert),
            _ => None,
        }
    }

    pub const fn as_selector(self) -> usize {
        self as usize
    }
}

/// Safe abstraction over Linux V4L2 character device operations.
/// Implemented by `RealV4l2Device` for production syscalls and by mock devices in host tests.
pub trait V4l2Device: Send + Sync {
    fn open(&self, path: &str) -> io::Result<i32>;
    fn close(&self, fd: i32);
    fn querycap(&self, fd: i32) -> io::Result<V4l2Capability>;
    fn get_ctrl(&self, fd: i32, id: u32) -> io::Result<i32>;
    fn set_ctrl(&self, fd: i32, id: u32, value: i32) -> io::Result<()>;
    fn get_tuner(&self, fd: i32, tuner: &mut V4l2Tuner) -> io::Result<()>;
    fn set_tuner(&self, fd: i32, tuner: &V4l2Tuner) -> io::Result<()>;
    fn get_frequency(&self, fd: i32, freq: &mut V4l2Frequency) -> io::Result<()>;
    fn set_frequency(&self, fd: i32, freq: &V4l2Frequency) -> io::Result<()>;
    fn hw_freq_seek(&self, fd: i32, seek: &V4l2HwFreqSeek) -> io::Result<()>;
    fn dqbuf(&self, fd: i32, buf_type: u32, index: u32, dst: &mut [u8]) -> io::Result<usize>;
    fn read_bytes(&self, fd: i32, dst: &mut [u8]) -> io::Result<usize>;

    /// Reads one RTC6226 FIFO using the driver's count-as-selector `read(fd, buf, fifo)` ABI.
    /// The closed [`Rtc6226Fifo`] selector and fixed 256-byte buffer guarantee memory safety.
    fn read_rtc6226_fifo(
        &self,
        fd: i32,
        fifo: Rtc6226Fifo,
        dst: &mut [u8; 256],
    ) -> io::Result<usize>;

    fn get_fd_flags(&self, fd: i32) -> io::Result<i32>;
    fn set_fd_flags(&self, fd: i32, flags: i32) -> io::Result<()>;
    fn poll_readable(&self, fd: i32, timeout_ms: i32) -> io::Result<bool>;
}

#[derive(Clone, Copy, Debug, Default)]
pub struct RealV4l2Device;

unsafe fn raw_ioctl<T>(fd: i32, request: u32, arg: *mut T) -> io::Result<()> {
    // SAFETY: Caller guarantees `arg` points to a valid struct matching `request`.
    let ret = unsafe { libc::ioctl(fd, request as libc::Ioctl, arg) };

    if ret < 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(())
    }
}

impl V4l2Device for RealV4l2Device {
    fn open(&self, path: &str) -> io::Result<i32> {
        let c_path = CString::new(path)
            .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "interior NUL in path"))?;

        let fd = unsafe { libc::open(c_path.as_ptr(), libc::O_RDWR | libc::O_NONBLOCK) };

        if fd < 0 {
            Err(io::Error::last_os_error())
        } else {
            Ok(fd)
        }
    }

    fn close(&self, fd: i32) {
        if fd >= 0 {
            unsafe {
                libc::close(fd);
            }
        }
    }

    fn querycap(&self, fd: i32) -> io::Result<V4l2Capability> {
        let mut cap = V4l2Capability::default();
        unsafe { raw_ioctl(fd, v4l2_abi::VIDIOC_QUERYCAP, &mut cap) }?;
        Ok(cap)
    }

    fn get_ctrl(&self, fd: i32, id: u32) -> io::Result<i32> {
        let mut ctrl = V4l2Control { id, value: 0 };
        unsafe { raw_ioctl(fd, v4l2_abi::VIDIOC_G_CTRL, &mut ctrl) }?;
        Ok(ctrl.value)
    }

    fn set_ctrl(&self, fd: i32, id: u32, value: i32) -> io::Result<()> {
        let mut ctrl = V4l2Control { id, value };
        unsafe { raw_ioctl(fd, v4l2_abi::VIDIOC_S_CTRL, &mut ctrl) }
    }

    fn get_tuner(&self, fd: i32, tuner: &mut V4l2Tuner) -> io::Result<()> {
        unsafe { raw_ioctl(fd, v4l2_abi::VIDIOC_G_TUNER, tuner) }
    }

    fn set_tuner(&self, fd: i32, tuner: &V4l2Tuner) -> io::Result<()> {
        let mut copy = *tuner;
        unsafe { raw_ioctl(fd, v4l2_abi::VIDIOC_S_TUNER, &mut copy) }
    }

    fn get_frequency(&self, fd: i32, freq: &mut V4l2Frequency) -> io::Result<()> {
        unsafe { raw_ioctl(fd, v4l2_abi::VIDIOC_G_FREQUENCY, freq) }
    }

    fn set_frequency(&self, fd: i32, freq: &V4l2Frequency) -> io::Result<()> {
        let mut copy = *freq;
        unsafe { raw_ioctl(fd, v4l2_abi::VIDIOC_S_FREQUENCY, &mut copy) }
    }

    fn hw_freq_seek(&self, fd: i32, seek: &V4l2HwFreqSeek) -> io::Result<()> {
        let mut copy = *seek;
        unsafe { raw_ioctl(fd, v4l2_abi::VIDIOC_S_HW_FREQ_SEEK, &mut copy) }
    }

    fn dqbuf(&self, fd: i32, buf_type: u32, index: u32, dst: &mut [u8]) -> io::Result<usize> {
        let mut buf: v4l2_abi::V4l2Buffer = unsafe { std::mem::zeroed() };
        buf.index = index;
        buf.buf_type = buf_type;
        buf.memory = V4L2_MEMORY_USERPTR;
        buf.m_userptr = dst.as_mut_ptr() as usize;
        buf.length = dst.len() as u32;

        unsafe { raw_ioctl(fd, v4l2_abi::VIDIOC_DQBUF, &mut buf) }?;

        if (buf.bytesused as usize) > dst.len() {
            return Err(io::Error::from_raw_os_error(libc::EMSGSIZE));
        }

        Ok(buf.bytesused as usize)
    }

    fn read_bytes(&self, fd: i32, dst: &mut [u8]) -> io::Result<usize> {
        let n = unsafe { libc::read(fd, dst.as_mut_ptr().cast(), dst.len()) };

        if n < 0 {
            Err(io::Error::last_os_error())
        } else {
            Ok(n as usize)
        }
    }

    fn read_rtc6226_fifo(
        &self,
        fd: i32,
        fifo: Rtc6226Fifo,
        dst: &mut [u8; 256],
    ) -> io::Result<usize> {
        let selector = fifo.as_selector();
        debug_assert!(selector <= dst.len());
        let n = unsafe { libc::read(fd, dst.as_mut_ptr().cast(), selector) };

        if n < 0 {
            Err(io::Error::last_os_error())
        } else {
            Ok(n as usize)
        }
    }

    fn get_fd_flags(&self, fd: i32) -> io::Result<i32> {
        let flags = unsafe { libc::fcntl(fd, libc::F_GETFL, 0) };

        if flags < 0 {
            Err(io::Error::last_os_error())
        } else {
            Ok(flags)
        }
    }

    fn set_fd_flags(&self, fd: i32, flags: i32) -> io::Result<()> {
        let ret = unsafe { libc::fcntl(fd, libc::F_SETFL, flags) };

        if ret < 0 {
            Err(io::Error::last_os_error())
        } else {
            Ok(())
        }
    }

    fn poll_readable(&self, fd: i32, timeout_ms: i32) -> io::Result<bool> {
        let mut pfd = libc::pollfd {
            fd,
            events: libc::POLLIN | libc::POLLRDNORM,
            revents: 0,
        };

        let ret = unsafe { libc::poll(&mut pfd, 1, timeout_ms) };

        if ret < 0 {
            Err(io::Error::last_os_error())
        } else {
            let readable = (pfd.revents & (libc::POLLIN | libc::POLLRDNORM)) != 0;
            Ok(ret > 0 && readable)
        }
    }
}
