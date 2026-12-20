//! MediaTek fm_ioctl.h. The encoded size is independent of the copy length.
//! All pointer arguments refer to live, initialized storage for the entire call.
use std::fs::{File, OpenOptions};
use std::io::{self, Read};
use std::os::fd::AsRawFd;
use std::os::unix::fs::{FileTypeExt, OpenOptionsExt};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Encoding {
    Pointer,
    Value,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub(crate) enum Op {
    PowerUp = 0,
    PowerDown = 1,
    Tune = 2,
    Mute = 6,
    Rssi = 7,
    Chip = 10,
    Rds = 18,
    RdsSupport = 19,
    Powered = 24,
    Stereo = 37,
    Probe = 63,
}

impl Op {
    pub(crate) const fn request(self, encoding: Encoding, width: u32) -> u32 {
        let size = match (self, encoding) {
            (Self::Stereo, _) => 4,
            (_, Encoding::Pointer) => width,
            (Self::PowerUp | Self::Tune, _) => 6,
            (Self::Chip | Self::Rds, _) => 2,
            (Self::Probe, _) => 12,
            _ => 4,
        };
        0xc000_f500 | size << 16 | self as u32
    }
}

#[repr(C, align(8))]
#[derive(Default, Debug)]
pub(crate) struct Tune(pub [u8; 8]);

#[repr(C)]
#[derive(Default, Debug)]
pub(crate) struct Probe {
    pub rssi: i32,
    pub freq: u16,
    pub padding: u16,
    pub valid: i32,
}

const _: () = {
    assert!(size_of::<Tune>() == 8 && align_of::<Tune>() == 8);
    assert!(size_of::<Probe>() == 12);
    assert!(std::mem::offset_of!(Probe, freq) == 4 && std::mem::offset_of!(Probe, valid) == 8);
    assert!(Op::PowerUp.request(Encoding::Pointer, 8) == 0xc008_f500);
    assert!(Op::Tune.request(Encoding::Pointer, 4) == 0xc004_f502);
    assert!(Op::Tune.request(Encoding::Value, 4) == 0xc006_f502);
};

pub(crate) enum Arg<'a> {
    Tune(&'a mut Tune),
    Probe(&'a mut Probe),
    Word(&'a mut i32),
    Scalar(bool),
}

pub(crate) trait Device: Send {
    fn call(&mut self, encoding: Encoding, op: Op, arg: Arg<'_>) -> io::Result<()>;
    fn read(&mut self, data: &mut [u8]) -> io::Result<usize>;
}

pub(crate) fn open() -> io::Result<Box<dyn Device>> {
    let f = OpenOptions::new()
        .read(true)
        .write(true)
        .custom_flags(libc::O_NONBLOCK | libc::O_NOFOLLOW)
        .open("/dev/fm")?;
    if !f.metadata()?.file_type().is_char_device() {
        return Err(io::Error::from_raw_os_error(libc::ENODEV));
    }
    Ok(Box::new(RadioFile(f)))
}

struct RadioFile(File);
impl Device for RadioFile {
    fn call(&mut self, encoding: Encoding, op: Op, arg: Arg<'_>) -> io::Result<()> {
        use Op::*;
        let req = op.request(encoding, size_of::<usize>() as u32) as libc::Ioctl;
        let fd = self.0.as_raw_fd();
        // Keep the accepted operation/payload pairs closed. A Word also provides
        // enough writable space for commands whose kernel payload is only u16.
        let rc = match (op, arg) {
            (Tune | PowerUp, Arg::Tune(v)) => unsafe { libc::ioctl(fd, req, v.0.as_mut_ptr()) },
            (Probe, Arg::Probe(v)) => unsafe { libc::ioctl(fd, req, std::ptr::from_mut(v)) },
            (Stereo, Arg::Scalar(mono)) => unsafe { libc::ioctl(fd, req, usize::from(mono)) },
            (
                PowerDown | Mute | Rssi | Chip | Rds | RdsSupport | Powered | Stereo,
                Arg::Word(v),
            ) => unsafe { libc::ioctl(fd, req, std::ptr::from_mut(v)) },
            _ => return Err(io::Error::from_raw_os_error(libc::EINVAL)),
        };
        match rc {
            0 => Ok(()),
            -1 => Err(io::Error::last_os_error()),
            _ => Err(io::Error::other(format!("driver status {rc}"))),
        }
    }
    fn read(&mut self, data: &mut [u8]) -> io::Result<usize> {
        self.0.read(data)
    }
}
