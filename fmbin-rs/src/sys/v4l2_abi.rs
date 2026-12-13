//! Linux V4L2 UAPI structs, ioctl numbers, and constants mirrored from the Android NDK header:
//!   `$ANDROID_NDK_HOME/toolchains/llvm/prebuilt/linux-x86_64/sysroot/usr/include/linux/videodev2.h`
//! (NDK r29 / `29.0.14033849`, platform `android-21`).
//!
//! Rust's `libc` crate does not expose `<linux/videodev2.h>`, so the subset used by `fmbin`
//! is kept in this dedicated ABI file and verified at compile time for both 32-bit (`armv7a`)
//! and 64-bit (`aarch64` / `x86_64`) targets.

use std::mem::{offset_of, size_of};

/// Tuner type for FM/AM radio devices (`enum v4l2_tuner_type::V4L2_TUNER_RADIO`).
pub const V4L2_TUNER_RADIO: u32 = 1;

/// Tuner audio mode: force mono reception (`V4L2_TUNER_MODE_MONO`).
pub const V4L2_TUNER_MODE_MONO: u32 = 0;

/// Tuner audio mode: allow stereo reception (`V4L2_TUNER_MODE_STEREO`).
pub const V4L2_TUNER_MODE_STEREO: u32 = 1;

/// Tuner capability/reception flag indicating stereo pilot presence (`V4L2_TUNER_SUB_STEREO`).
pub const V4L2_TUNER_SUB_STEREO: u32 = 0x0002;

/// Driver-private buffer type used by Qualcomm Tavarua/Iris `VIDIOC_DQBUF` (`V4L2_BUF_TYPE_PRIVATE`).
pub const V4L2_BUF_TYPE_PRIVATE: u32 = 0x80;

/// User-pointer memory mode for `v4l2_buffer::memory` (`V4L2_MEMORY_USERPTR`).
pub const V4L2_MEMORY_USERPTR: u32 = 2;

/// Standard V4L2 user-class audio volume control (`V4L2_CID_AUDIO_VOLUME`).
pub const V4L2_CID_AUDIO_VOLUME: u32 = 0x0098_0905;

/// Standard V4L2 user-class audio mute control (`V4L2_CID_AUDIO_MUTE`).
pub const V4L2_CID_AUDIO_MUTE: u32 = 0x0098_0909;

/// Standard V4L2 FM TX/RX tune power level control (`V4L2_CID_TUNE_POWER_LEVEL`).
pub const V4L2_CID_TUNE_POWER_LEVEL: u32 = 0x009b_0971;

/// Standard V4L2 de-emphasis time constant: 50 microseconds (EU/JP, `V4L2_DEEMPHASIS_50_uS`).
pub const V4L2_DEEMPHASIS_50_US: i32 = 1;

/// Standard V4L2 de-emphasis time constant: 75 microseconds (US, `V4L2_DEEMPHASIS_75_uS`).
pub const V4L2_DEEMPHASIS_75_US: i32 = 2;

// Linux generic ioctl encoding macros (`<asm-generic/ioctl.h>`): `_IOR`, `_IOW`, `_IOWR`.
const IOC_WRITE: u32 = 1;
const IOC_READ: u32 = 2;

const fn ioc(dir: u32, ty: u8, nr: u8, size: usize) -> u32 {
    (dir << 30) | ((size as u32) << 16) | ((ty as u32) << 8) | (nr as u32)
}

const fn ior(ty: u8, nr: u8, size: usize) -> u32 {
    ioc(IOC_READ, ty, nr, size)
}

const fn iow(ty: u8, nr: u8, size: usize) -> u32 {
    ioc(IOC_WRITE, ty, nr, size)
}

const fn iowr(ty: u8, nr: u8, size: usize) -> u32 {
    ioc(IOC_READ | IOC_WRITE, ty, nr, size)
}

/// Device capabilities returned by `VIDIOC_QUERYCAP` (`struct v4l2_capability`).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct V4l2Capability {
    pub driver: [u8; 16],
    pub card: [u8; 32],
    pub bus_info: [u8; 32],
    pub version: u32,
    pub capabilities: u32,
    pub device_caps: u32,
    pub reserved: [u32; 3],
}

impl Default for V4l2Capability {
    fn default() -> Self {
        // SAFETY: All-zero representation is valid for this C POD struct.
        unsafe { std::mem::zeroed() }
    }
}

impl V4l2Capability {
    pub fn driver_str(&self) -> &str {
        c_bytes_to_str(&self.driver)
    }

    pub fn card_str(&self) -> &str {
        c_bytes_to_str(&self.card)
    }
}

fn c_bytes_to_str(buf: &[u8]) -> &str {
    let end = buf.iter().position(|&b| b == 0).unwrap_or(buf.len());
    std::str::from_utf8(&buf[..end]).unwrap_or("")
}

/// Control ID + 32-bit signed value pair for `VIDIOC_G_CTRL` / `VIDIOC_S_CTRL` (`struct v4l2_control`).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct V4l2Control {
    pub id: u32,
    pub value: i32,
}

/// Tuner range, audio mode, signal strength, and subchannel flags (`struct v4l2_tuner`).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct V4l2Tuner {
    pub index: u32,
    pub name: [u8; 32],
    pub tuner_type: u32,
    pub capability: u32,
    pub rangelow: u32,
    pub rangehigh: u32,
    pub rxsubchans: u32,
    pub audmode: u32,
    pub signal: i32,
    pub afc: i32,
    pub reserved: [u32; 4],
}

/// Tuner frequency request/response (`struct v4l2_frequency`).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct V4l2Frequency {
    pub tuner: u32,
    pub freq_type: u32,
    pub frequency: u32,
    pub reserved: [u32; 8],
}

/// Hardware frequency seek request (`struct v4l2_hw_freq_seek`).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct V4l2HwFreqSeek {
    pub tuner: u32,
    pub seek_type: u32,
    pub seek_upward: u32,
    pub wrap_around: u32,
    pub spacing: u32,
    pub rangelow: u32,
    pub rangehigh: u32,
    pub reserved: [u32; 5],
}

/// Timecode payload embedded inside `struct v4l2_buffer` (`struct v4l2_timecode`).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct V4l2Timecode {
    pub tc_type: u32,
    pub flags: u32,
    pub frames: u8,
    pub seconds: u8,
    pub minutes: u8,
    pub hours: u8,
    pub userbits: [u8; 4],
}

/// Buffer descriptor for `VIDIOC_DQBUF` (`struct v4l2_buffer`).
/// Layout differs between 32-bit (68 bytes) and 64-bit (88 bytes) because of `timeval` and `m.userptr`.
#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct V4l2Buffer {
    pub index: u32,
    pub buf_type: u32,
    pub bytesused: u32,
    pub flags: u32,
    pub field: u32,
    pub timestamp: libc::timeval,
    pub timecode: V4l2Timecode,
    pub sequence: u32,
    pub memory: u32,
    pub m_userptr: usize,
    pub length: u32,
    pub reserved2: u32,
    pub reserved: u32,
}

pub(crate) const VIDIOC_QUERYCAP: u32 = ior(b'V', 0, size_of::<V4l2Capability>());
pub(crate) const VIDIOC_G_CTRL: u32 = iowr(b'V', 27, size_of::<V4l2Control>());
pub(crate) const VIDIOC_S_CTRL: u32 = iowr(b'V', 28, size_of::<V4l2Control>());
pub(crate) const VIDIOC_G_TUNER: u32 = iowr(b'V', 29, size_of::<V4l2Tuner>());
pub(crate) const VIDIOC_S_TUNER: u32 = iow(b'V', 30, size_of::<V4l2Tuner>());
pub(crate) const VIDIOC_G_FREQUENCY: u32 = iowr(b'V', 56, size_of::<V4l2Frequency>());
pub(crate) const VIDIOC_S_FREQUENCY: u32 = iow(b'V', 57, size_of::<V4l2Frequency>());
pub(crate) const VIDIOC_S_HW_FREQ_SEEK: u32 = iow(b'V', 82, size_of::<V4l2HwFreqSeek>());
pub(crate) const VIDIOC_DQBUF: u32 = iowr(b'V', 17, size_of::<V4l2Buffer>());

// Compile-time ABI checks verified against NDK r29 clang for both ARM64 and ARMv7a.
const _: () = {
    assert!(size_of::<V4l2Capability>() == 104);
    assert!(size_of::<V4l2Control>() == 8);
    assert!(size_of::<V4l2Tuner>() == 84);
    assert!(size_of::<V4l2Frequency>() == 44);
    assert!(size_of::<V4l2HwFreqSeek>() == 48);
    assert!(VIDIOC_QUERYCAP == 0x8068_5600);
    assert!(VIDIOC_G_CTRL == 0xc008_561b);
    assert!(VIDIOC_S_CTRL == 0xc008_561c);
    assert!(VIDIOC_G_TUNER == 0xc054_561d);
    assert!(VIDIOC_S_TUNER == 0x4054_561e);
    assert!(VIDIOC_G_FREQUENCY == 0xc02c_5638);
    assert!(VIDIOC_S_FREQUENCY == 0x402c_5639);
    assert!(VIDIOC_S_HW_FREQ_SEEK == 0x4030_5652);
    #[cfg(target_pointer_width = "64")]
    {
        assert!(size_of::<V4l2Buffer>() == 88);
        assert!(offset_of!(V4l2Buffer, m_userptr) == 64);
        assert!(offset_of!(V4l2Buffer, length) == 72);
        assert!(offset_of!(V4l2Buffer, reserved) == 80);
        assert!(VIDIOC_DQBUF == 0xc058_5611);
    }
    #[cfg(target_pointer_width = "32")]
    {
        assert!(size_of::<V4l2Buffer>() == 68);
        assert!(offset_of!(V4l2Buffer, m_userptr) == 52);
        assert!(offset_of!(V4l2Buffer, length) == 56);
        assert!(offset_of!(V4l2Buffer, reserved) == 64);
        assert!(VIDIOC_DQBUF == 0xc044_5611);
    }
};
