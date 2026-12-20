//! Session-local MTK negotiation. No RF operation is performed by --probe.
use super::*;
use crate::sys::mediatek_abi::{Arg, Encoding, Op, Probe, Tune};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Layout {
    Legacy,
    Deemphasis,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Stereo {
    Scalar,
    Pointer,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Units {
    Khz100,
    Khz10,
}
#[derive(Clone, Copy, Debug)]
pub(super) struct Abi {
    pub layout: Layout,
    pub stereo: Stereo,
    pub units: Units,
}

pub(super) fn bounds(region: StartupRegion) -> (u32, u32) {
    let p = get_region_profile(region);
    (
        p.lower_frequency_khz,
        if region == StartupRegion::Japan {
            90_000
        } else {
            p.upper_frequency_khz
        },
    )
}

fn header(config: StartupConfig) -> BackendResult<Tune> {
    let band = match config.region {
        StartupRegion::Europe | StartupRegion::UnitedStates => 1,
        StartupRegion::Japan => 2,
        StartupRegion::JapanWide => 3,
    };
    let space = match config.spacing_khz {
        100 => 1,
        200 => 2,
        50 => 5,
        _ => return Err(INVALID),
    };
    Ok(Tune([0, band, space, 0, 0, 0, 0, 0]))
}

fn deemphasis(region: StartupRegion) -> u8 {
    u8::from(region == StartupRegion::UnitedStates)
}

/// Only channels with a low byte equal to the MTK deemphasis are legal in both layouts.
pub(super) fn startup(config: StartupConfig) -> BackendResult<Tune> {
    let mut t = header(config)?;
    let (lo, hi) = bounds(config.region);
    let freq = [76_800u32, 76_900, 102_400, 102_500]
        .into_iter()
        .find(|&f| {
            (lo..=hi).contains(&f)
                && (f - lo).is_multiple_of(config.spacing_khz as u32)
                && (f / 100) as u8 == deemphasis(config.region)
        })
        .ok_or("ERR_MTK_PROBE_GRID")?;
    t.0[4..6].copy_from_slice(&((freq / 100) as u16).to_le_bytes());
    t.0[6..].copy_from_slice(&((freq / 10) as u16).to_le_bytes());
    Ok(t)
}

pub(super) fn encode(config: StartupConfig, abi: Abi) -> BackendResult<Tune> {
    let mut t = header(config)?;
    let (lo, hi) = bounds(config.region);
    let freq = config.frequency_khz;
    let unit = match abi.units {
        Units::Khz100 => 100,
        Units::Khz10 => 10,
    };
    if !(lo..=hi).contains(&freq) || !freq.is_multiple_of(unit) {
        return Err(INVALID);
    }
    let i = match abi.layout {
        Layout::Legacy => 4,
        Layout::Deemphasis => {
            t.0[4] = deemphasis(config.region);
            6
        }
    };
    t.0[i..i + 2].copy_from_slice(&((freq / unit) as u16).to_le_bytes());
    Ok(t)
}

pub(super) struct Radio {
    dev: Box<dyn Device>,
    encoding: Encoding,
    pub abi: Option<Abi>,
    owned: bool,
    pub rds: bool,
}

impl Radio {
    pub fn identify(mut dev: Box<dyn Device>) -> BackendResult<Self> {
        // Jiayu-style handlers reject unknown command sizes with EPERM.
        // Require an actual copy-out from a read-only query before selecting a family.
        let mut chip = 0xffff;
        let mut encoding = Encoding::Pointer;
        if let Err(e) = dev.call(encoding, Op::Chip, Arg::Word(&mut chip)) {
            log_msg!(LOG, "identify", "GETCHIPID pointer: {e}");
            if !matches!(
                e.raw_os_error(),
                Some(libc::ENOTTY | libc::EINVAL | libc::EPERM)
            ) {
                return Err(IO);
            }
            encoding = Encoding::Value;
            chip = 0xffff;
            dev.call(encoding, Op::Chip, Arg::Word(&mut chip))
                .map_err(|e| {
                    log_msg!(LOG, "identify", "GETCHIPID value: {e}");
                    IO
                })?;
        }
        if !(0..0xffff).contains(&chip) {
            return Err(IO);
        }
        log_msg!(
            LOG,
            "identify",
            "chip={chip:#x} encoding={encoding:?} width={}",
            usize::BITS
        );
        Ok(Self {
            dev,
            encoding,
            abi: None,
            owned: false,
            rds: false,
        })
    }

    fn call(&mut self, op: Op, arg: Arg<'_>) -> io::Result<()> {
        let mode = if matches!(arg, Arg::Scalar(_)) {
            "scalar"
        } else {
            "pointer"
        };
        let result = self.dev.call(self.encoding, op, arg);
        if let Err(e) = &result {
            log_msg!(
                LOG,
                "ioctl",
                "{op:?} request={:#x} {mode}: {e}",
                op.request(self.encoding, size_of::<usize>() as u32)
            )
        }
        result
    }
    pub fn word(&mut self, op: Op, mut value: i32) -> BackendResult<i32> {
        self.call(op, Arg::Word(&mut value)).map_err(|_| IO)?;
        Ok(value)
    }
    fn tune_call(&mut self, op: Op, mut t: Tune) -> BackendResult {
        let requested = t.0;
        self.call(op, Arg::Tune(&mut t)).map_err(|_| IO)?;
        if t.0[0] != 0 {
            log_msg!(LOG, "tune", "{op:?} status={}", t.0[0]);
            return Err(IO);
        }
        if t.0[4..] != requested[4..] {
            log_msg!(
                LOG,
                "tune",
                "{op:?} contradictory frequency bytes sent={requested:?} returned={:?}",
                t.0
            );
            return Err("ERR_MTK_ABI");
        }
        Ok(())
    }
    fn negotiate(&mut self) -> BackendResult<Abi> {
        match self.call(Op::Stereo, Arg::Scalar(false)) {
            Ok(()) => Ok(Abi {
                layout: Layout::Legacy,
                stereo: Stereo::Scalar,
                units: Units::Khz100,
            }),
            Err(e) if e.raw_os_error() == Some(libc::EFAULT) => {
                self.word(Op::Stereo, 0)?;
                if self.encoding == Encoding::Value {
                    return Err("ERR_MTK_ABI");
                }
                Ok(Abi {
                    layout: Layout::Deemphasis,
                    stereo: Stereo::Pointer,
                    units: Units::Khz10,
                })
            }
            Err(_) => Err("ERR_MTK_ABI"),
        }
    }

    pub fn enable(&mut self, config: StartupConfig) -> BackendResult {
        if self.owned {
            return Err(BUSY);
        }
        let (lo, hi) = bounds(config.region);
        if !(lo..=hi).contains(&config.frequency_khz) || !config.frequency_khz.is_multiple_of(10) {
            return Err(INVALID);
        }
        let t = startup(config).inspect_err(|reason| {
            log_msg!(
                LOG,
                "probe",
                "{reason} region={:?} spacing={}",
                config.region,
                config.spacing_khz
            )
        })?;
        self.power_up(t)?;
        let abi = self.negotiate()?;
        log_msg!(LOG, "probe", "experimental ABI={abi:?}");
        self.abi = Some(abi);
        if !config.stereo {
            self.stereo(false)?;
        }
        self.tune(config)?;
        self.start_audio()
    }

    fn power_up(&mut self, t: Tune) -> BackendResult {
        let powered = self.word(Op::Powered, -1)?;
        log_msg!(LOG, "power", "already powered={powered}");
        if powered != 0 {
            return Err("ERR_MTK_IN_USE");
        }
        if let Err(e) = self.tune_call(Op::PowerUp, t) {
            // POWERUP may have powered the chip and failed the implicit tune.
            self.owned = self.word(Op::Powered, -1) == Ok(1);
            return Err(e);
        }
        self.owned = true;
        self.mute(true)
    }

    // Sampled drivers update fm_config.rx_cfg.deemphasis only in POWERUP.
    pub fn restart(&mut self, config: StartupConfig) -> BackendResult {
        let abi = self.abi.ok_or(IO)?;
        let t = encode(config, abi)?;
        self.stop()?;
        self.power_up(t)?;
        self.abi = Some(abi);
        self.stereo(config.stereo)?;
        self.start_audio()
    }

    fn start_audio(&mut self) -> BackendResult {
        let supported = self.word(Op::RdsSupport, 0).unwrap_or(0);
        log_msg!(LOG, "rds", "support={supported}");
        if supported == 1 {
            self.resume_rds();
        }
        self.mute(false)
    }

    pub fn tune(&mut self, config: StartupConfig) -> BackendResult {
        let abi = self.abi.ok_or(IO)?;
        if config.spacing_khz == 50 && abi.units == Units::Khz100 {
            log_msg!(
                LOG,
                "tune",
                "50 kHz spacing requires verified 10 kHz tuning units"
            );
            return Err("ERR_MTK_SPACING");
        }
        let t = encode(config, abi)?;
        // Reset the driver's decoded packet as well as our per-station decoder.
        let resume = self.pause_rds()?;
        let result = self.tune_call(Op::Tune, t);
        if resume {
            self.resume_rds();
        }
        result
    }
    pub fn pause_rds(&mut self) -> BackendResult<bool> {
        if !self.rds {
            return Ok(false);
        }
        self.word(Op::Rds, 0)?;
        self.rds = false;
        Ok(true)
    }
    pub fn resume_rds(&mut self) {
        self.rds = self.word(Op::Rds, 1).is_ok();
    }
    pub fn stereo(&mut self, enabled: bool) -> BackendResult {
        match self.abi.ok_or(IO)?.stereo {
            Stereo::Scalar => self.call(Op::Stereo, Arg::Scalar(!enabled)).map_err(|_| IO),
            Stereo::Pointer => self.word(Op::Stereo, i32::from(!enabled)).map(|_| ()),
        }
    }
    pub fn mute(&mut self, mute: bool) -> BackendResult {
        self.word(Op::Mute, i32::from(mute)).map(|_| ())
    }
    pub fn probe(&mut self, khz: u32) -> BackendResult<Option<i32>> {
        let mut p = Probe {
            freq: (khz / 10) as u16,
            ..Probe::default()
        };
        self.call(Op::Probe, Arg::Probe(&mut p)).map_err(|_| IO)?;
        match p.valid {
            0 => Ok(None),
            1 => Ok(Some(p.rssi)),
            _ => Err(IO),
        }
    }
    pub fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.dev.read(buf)
    }
    pub fn stop(&mut self) -> BackendResult {
        if !self.owned {
            return Ok(());
        }
        let _ = self.mute(true);
        if self.rds {
            let _ = self.word(Op::Rds, 0);
            self.rds = false;
        }
        let result = self.word(Op::PowerDown, 0).map(|_| ());
        log_msg!(LOG, "stop", "powerdown={result:?}");
        self.owned = false;
        self.abi = None;
        result
    }
}
impl Drop for Radio {
    fn drop(&mut self) {
        let _ = self.stop();
    }
}
