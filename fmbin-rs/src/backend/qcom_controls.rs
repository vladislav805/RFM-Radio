//! Qualcomm Tavarua/Iris private V4L2 control IDs and shared RDS text logging helper.
//!
//! Mirrored from Qualcomm kernel headers (`V4L2_CID_PRIVATE_BASE = 0x08000000`).

use crate::log::Logger;
use crate::log_msg;
use crate::radio::rmssi::format_hex_dump;
use crate::rds::parser::{RDS_TEXT_HEADER_SIZE, RdsTextPayload};

/// Grace period for an explicit loss of RDS lock without fresh PS or RT.
/// Checked during normal polling. A single tune status never starts this clock.
pub(super) const RDS_LOSS_GRACE: std::time::Duration = std::time::Duration::from_secs(10);

/// Base offset for Qualcomm V4L2 private FM controls (`V4L2_CID_PRIVATE_BASE`).
pub const V4L2_PRIVATE_BASE: u32 = 0x0800_0000;

/// Hardware search mode selector (seek vs scan).
pub const V4L2_CTRL_SEARCH_MODE: u32 = V4L2_PRIVATE_BASE + 0x01;

/// Hardware scan dwell period at each discovered station.
pub const V4L2_CTRL_SCAN_DWELL: u32 = V4L2_PRIVATE_BASE + 0x02;

/// Active search control (write `0` to cancel ongoing search/scan).
pub const V4L2_CTRL_SEARCH_ON: u32 = V4L2_PRIVATE_BASE + 0x03;

/// Receiver power/mode state (`0 = OFF`, `1 = RX`, `2 = TX`).
pub const V4L2_CTRL_STATE: u32 = V4L2_PRIVATE_BASE + 0x04;

/// Transmit mode selector.
pub const V4L2_CTRL_TRANSMIT_MODE: u32 = V4L2_PRIVATE_BASE + 0x05;

/// Raw RDS group pass-through bitmask (e.g. group 3A ODA / group 1A ECC).
pub const V4L2_CTRL_RDS_GROUP_MASK: u32 = V4L2_PRIVATE_BASE + 0x06;

/// Hardware FM region/band selector.
pub const V4L2_CTRL_REGION: u32 = V4L2_PRIVATE_BASE + 0x07;

/// Hardware seek/scan signal level threshold preset (`0..3` on Qcom, dBuV on RTC6226).
pub const V4L2_CTRL_SIGNAL_THRESHOLD: u32 = V4L2_PRIVATE_BASE + 0x08;

/// Program Type (PTY) filter for RDS seek/scan.
pub const V4L2_CTRL_SEARCH_PTY: u32 = V4L2_PRIVATE_BASE + 0x09;

/// Program Identification (PI) filter for RDS seek.
pub const V4L2_CTRL_SEARCH_PI: u32 = V4L2_PRIVATE_BASE + 0x0a;

/// Maximum station count for hardware search-list scans.
pub const V4L2_CTRL_SEARCH_COUNT: u32 = V4L2_PRIVATE_BASE + 0x0b;

/// De-emphasis filter selector (`0 = 75 us`, `1 = 50 us`).
pub const V4L2_CTRL_EMPHASIS: u32 = V4L2_PRIVATE_BASE + 0x0c;

/// RDS standard selector (`0 = RBDS`, `1 = RDS`, `2 = none`).
pub const V4L2_CTRL_RDS_STANDARD: u32 = V4L2_PRIVATE_BASE + 0x0d;

/// Channel spacing selector (`0 = 200 kHz`, `1 = 100 kHz`, `2 = 50 kHz`).
pub const V4L2_CTRL_CHANNEL_SPACING: u32 = V4L2_PRIVATE_BASE + 0x0e;

/// RDS receiver enable flag (`0 = off`, `1 = on`).
pub const V4L2_CTRL_RDS_ON: u32 = V4L2_PRIVATE_BASE + 0x0f;

/// Processed RDS group enable mask (PS / RT / AF).
pub const V4L2_CTRL_RDS_GROUP_PROC: u32 = V4L2_PRIVATE_BASE + 0x10;

/// Receiver power mode (`0 = normal`, `1 = low power`).
pub const V4L2_CTRL_LOW_POWER_MODE: u32 = V4L2_PRIVATE_BASE + 0x11;

/// Antenna selector (`0 = external/headset`, `1 = internal` where supported).
pub const V4L2_CTRL_ANTENNA: u32 = V4L2_PRIVATE_BASE + 0x12;

/// Raw RDS group buffer size (number of groups buffered before interrupt).
pub const V4L2_CTRL_RDS_DATA_BUFFER: u32 = V4L2_PRIVATE_BASE + 0x13;

/// Program Service PS_ALL reporting mode.
pub const V4L2_CTRL_PS_ALL: u32 = V4L2_PRIVATE_BASE + 0x14;

/// Automatic Alternative Frequency (AF) jump enable flag.
pub const V4L2_CTRL_AF_JUMP: u32 = V4L2_PRIVATE_BASE + 0x1b;

/// Weak-signal soft mute toggle (`0 = off`, `1 = on`).
pub const V4L2_CTRL_SOFT_MUTE: u32 = V4L2_PRIVATE_BASE + 0x1e;

/// Hardware notch filter mode (`0 = auto`, `1 = low`, `2 = high`).
pub const V4L2_CTRL_SET_NOTCH_FILTER: u32 = V4L2_PRIVATE_BASE + 0x28;

/// Live SINR (Signal-to-Interference-plus-Noise Ratio) metric readout.
pub const V4L2_CTRL_IRIS_SINR: u32 = V4L2_PRIVATE_BASE + 0x2c;

/// Hardware seek/scan SINR threshold in dB.
pub const V4L2_CTRL_SINR_THRESHOLD: u32 = V4L2_PRIVATE_BASE + 0x2f;

/// Logs the 5-byte vendor header alongside parsed PS/RT text.
/// Processed PS/RT headers retain vendor bytes that the text parser masks or skips.
pub fn log_qcom_rds_text(log: Logger, kind: &str, payload: &[u8], text: &RdsTextPayload) {
    let header = format_hex_dump(payload, RDS_TEXT_HEADER_SIZE);
    log_msg!(
        log,
        "rds",
        "{kind} pi={:04x} pty={} header=[{header}] text=`{}` (len={})",
        text.pi,
        text.pty,
        text.text,
        text.text.len()
    );
}

/// Decision made when observing a PS or RT packet's Program Identification (PI) on the same frequency.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PiDecision {
    /// Normal accepted packet (`pi == 0`, initial nonzero PI, or matches trusted PI).
    Accept,

    /// Single differing nonzero PI packet; quarantine the entire packet without mutating state.
    Quarantine,

    /// Second consecutive matching differing nonzero PI packet; confirm station change and reset once.
    ConfirmedChange,
}

/// Guards same-frequency station identity against a single corrupted or adjacent-channel PI packet.
///
/// Only PS and RT packets advance this guard. Auxiliary RDS packets (RT+, ECC, AF, raw groups)
/// should check [`Self::matches_trusted`] and drop mismatched nonzero PIs without advancing the guard.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct SameFreqPiGuard {
    trusted: Option<u16>,
    pending_candidate: Option<u16>,
}

impl SameFreqPiGuard {
    pub(crate) const fn new() -> Self {
        Self {
            trusted: None,
            pending_candidate: None,
        }
    }

    pub(crate) fn reset(&mut self) {
        self.trusted = None;
        self.pending_candidate = None;
    }

    pub(crate) fn set_trusted(&mut self, pi: u16) {
        self.trusted = (pi != 0).then_some(pi);
        self.pending_candidate = None;
    }

    pub(crate) fn trusted(&self) -> Option<u16> {
        self.trusted
    }

    pub(crate) fn matches_trusted(&self, pi: u16) -> bool {
        pi == 0 || self.trusted.is_none_or(|trusted| trusted == pi)
    }

    pub(crate) fn observe(&mut self, pi: u16) -> PiDecision {
        if pi == 0 {
            return PiDecision::Accept;
        }

        let Some(trusted) = self.trusted else {
            self.trusted = Some(pi);
            self.pending_candidate = None;
            return PiDecision::Accept;
        };

        if pi == trusted {
            self.pending_candidate = None;
            return PiDecision::Accept;
        }

        if self.pending_candidate == Some(pi) {
            self.trusted = Some(pi);
            self.pending_candidate = None;
            return PiDecision::ConfirmedChange;
        }

        self.pending_candidate = Some(pi);
        PiDecision::Quarantine
    }
}
