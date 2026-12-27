//! Low-level V4L2 tuner controls, frequency tuning, metrics, and hardware seek for [`QcomCore`].

use std::sync::atomic::Ordering;

use crate::backend::qcom_controls;
use crate::backend::v4l2_base::{freq_to_khz, khz_to_freq};
use crate::backend::v4l2_qcom::protocol;
use crate::backend::v4l2_qcom::state::{QcomCore, QcomVariant};
use crate::log_msg;
use crate::protocol::state::{MetricPatch, RadioStatePatch};
use crate::radio::config::StartupRegion;
use crate::radio::region::get_region_profile;
use crate::radio::rmssi::decode_rmssi;
use crate::sys::v4l2;

impl QcomCore {
    pub(super) fn apply_tuner_state(&self, state: protocol::FmTunerState) -> bool {
        self.v4l2
            .set_ctrl(qcom_controls::V4L2_CTRL_STATE, state as i32)
    }

    pub(super) fn apply_emphasis(&self, emphasis: i32) -> bool {
        self.v4l2
            .set_ctrl(qcom_controls::V4L2_CTRL_EMPHASIS, emphasis)
    }

    pub(super) fn apply_spacing(&self, spacing: protocol::ChannelSpace) -> bool {
        if !self
            .v4l2
            .set_ctrl(qcom_controls::V4L2_CTRL_CHANNEL_SPACING, spacing as i32)
        {
            return false;
        }

        self.storage.lock().unwrap().space_type = spacing;
        true
    }

    pub(super) fn apply_antenna(&self, antenna: u8) -> bool {
        if self.variant == QcomVariant::Rtc6226 {
            log_msg!(
                self.log,
                "setup",
                "RTC6226 antenna control is unsupported (no-op), skipping antenna={antenna}"
            );
            return true;
        }

        self.v4l2
            .set_ctrl(qcom_controls::V4L2_CTRL_ANTENNA, antenna as i32)
    }

    fn iris_tuner(region: StartupRegion, mode: protocol::StereoMode) -> v4l2::V4l2Tuner {
        let profile = get_region_profile(region);
        v4l2::V4l2Tuner {
            index: 0,
            tuner_type: v4l2::V4L2_TUNER_RADIO,
            rangelow: khz_to_freq(profile.lower_frequency_khz),
            rangehigh: khz_to_freq(profile.upper_frequency_khz),
            audmode: mode as u32,
            ..Default::default()
        }
    }

    /// Configures V4L2 tuner band limits (and Iris region CID; on RTC6226 preserves `audmode`).
    pub(super) fn apply_band(&self, region: StartupRegion) -> bool {
        let Some(fd) = self.v4l2.fd() else {
            return false;
        };

        let profile = get_region_profile(region);

        match self.variant {
            QcomVariant::Iris => {
                let mut current = self.current_region.lock().unwrap();
                let mode = self.storage.lock().unwrap().stereo_type;
                let tuner = Self::iris_tuner(region, mode);

                if self.v4l2.dev.set_tuner(fd, &tuner).is_err() {
                    return false;
                }

                if self
                    .v4l2
                    .set_ctrl(qcom_controls::V4L2_CTRL_REGION, profile.legacy_band)
                {
                    *current = region;
                    return true;
                }

                let tuner_failed = self
                    .v4l2
                    .dev
                    .set_tuner(fd, &Self::iris_tuner(*current, mode))
                    .is_err();

                if tuner_failed {
                    log_msg!(
                        self.log,
                        "error",
                        "failed to restore Iris tuner after REGION failure"
                    );
                }

                false
            }
            QcomVariant::Rtc6226 => {
                let stereo_type = self.storage.lock().unwrap().stereo_type;
                let tuner = v4l2::V4l2Tuner {
                    index: 0,
                    tuner_type: v4l2::V4L2_TUNER_RADIO,
                    rangelow: khz_to_freq(profile.lower_frequency_khz),
                    rangehigh: khz_to_freq(profile.upper_frequency_khz),
                    audmode: if stereo_type == protocol::StereoMode::Stereo {
                        v4l2::V4L2_TUNER_MODE_STEREO
                    } else {
                        v4l2::V4L2_TUNER_MODE_MONO
                    },
                    ..v4l2::V4l2Tuner::default()
                };

                if let Err(err) = self.v4l2.dev.set_tuner(fd, &tuner) {
                    log_msg!(
                        self.log,
                        "v4l2",
                        "RTC6226 set tuner range failed, errno={:?} ({err})",
                        err.raw_os_error()
                    );
                    return false;
                }

                // Diagnostic readback only: cached driver registers cannot prove RF writes.
                let mut readback = v4l2::V4l2Tuner {
                    index: 0,
                    tuner_type: v4l2::V4L2_TUNER_RADIO,
                    ..v4l2::V4l2Tuner::default()
                };
                match self.v4l2.dev.get_tuner(fd, &mut readback) {
                    Ok(()) => log_msg!(
                        self.log,
                        "v4l2",
                        "RTC6226 band readback lower_khz={} upper_khz={} audmode={}",
                        freq_to_khz(readback.rangelow),
                        freq_to_khz(readback.rangehigh),
                        readback.audmode
                    ),
                    Err(err) => log_msg!(
                        self.log,
                        "v4l2",
                        "RTC6226 band readback failed, errno={:?} ({err})",
                        err.raw_os_error()
                    ),
                }

                *self.current_region.lock().unwrap() = region;
                true
            }
        }
    }

    pub(super) fn apply_frequency_khz(&self, frequency_khz: u32) -> bool {
        let Some(fd) = self.v4l2.fd() else {
            return false;
        };

        let freq = v4l2::V4l2Frequency {
            tuner: 0,
            freq_type: v4l2::V4L2_TUNER_RADIO,
            frequency: khz_to_freq(frequency_khz),
            reserved: [0; 8],
        };

        if let Err(err) = self.v4l2.dev.set_frequency(fd, &freq) {
            log_msg!(
                self.log,
                "tune",
                "set frequency_khz={frequency_khz} failed, errno={:?} ({err})",
                err.raw_os_error()
            );
            return false;
        }

        true
    }

    /// Requests a user/scan tune while updating `V4l2ScanState::tune_pending` so a trailing
    /// `TUNE_SUCC` cannot falsely complete a subsequent seek.
    pub(super) fn tune_frequency_khz(&self, frequency_khz: u32) -> bool {
        log_msg!(self.log, "tune", "request frequency_khz={frequency_khz}");
        self.scan_state.lock().unwrap().on_tune_requested();

        if !self.apply_frequency_khz(frequency_khz) {
            self.scan_state.lock().unwrap().tune_failed();
            log_msg!(
                self.log,
                "tune",
                "request frequency_khz={frequency_khz} failed"
            );
            return false;
        }

        // Update expected frequency and drop trusted PI immediately so any
        // queued AF list from the previous station is rejected as stale.
        // A synchronous completion can already have published a new PI.
        {
            let scan = self.scan_state.lock().unwrap();

            if scan.tune_pending || scan.is_scan_in_progress() {
                self.current_frequency_khz
                    .store(frequency_khz as i32, Ordering::Release);
                self.trusted_pi.store(0, Ordering::Release);
            }
        }

        log_msg!(
            self.log,
            "tune",
            "request frequency_khz={frequency_khz} accepted"
        );
        true
    }

    pub(super) fn read_frequency_khz(&self) -> u32 {
        let Some(fd) = self.v4l2.fd() else {
            return 0;
        };

        let mut freq = v4l2::V4l2Frequency {
            tuner: 0,
            freq_type: v4l2::V4L2_TUNER_RADIO,
            ..v4l2::V4l2Frequency::default()
        };

        match self.v4l2.dev.get_frequency(fd, &mut freq) {
            Ok(()) => freq_to_khz(freq.frequency),
            Err(err) => {
                log_msg!(
                    self.log,
                    "tune",
                    "get frequency failed, errno={:?} ({err})",
                    err.raw_os_error()
                );
                0
            }
        }
    }

    pub(super) fn read_rmssi_raw(&self) -> Option<(i32, u32)> {
        let fd = self.v4l2.fd()?;
        let mut tuner = v4l2::V4l2Tuner {
            index: 0,
            tuner_type: v4l2::V4L2_TUNER_RADIO,
            ..v4l2::V4l2Tuner::default()
        };

        if let Err(err) = self.v4l2.dev.get_tuner(fd, &mut tuner) {
            log_msg!(
                self.log,
                "metric",
                "get rmssi failed, errno={:?} ({err})",
                err.raw_os_error()
            );
            return None;
        }

        Some((decode_rmssi(tuner.signal), tuner.rxsubchans))
    }

    /// Reads RMSSI via `VIDIOC_G_TUNER` and, on RTC6226, publishes live stereo pilot state
    /// from `tuner.rxsubchans` (RTC6226 does not emit reliable `EVT_STEREO`/`EVT_MONO`).
    pub(super) fn read_rmssi(&self) -> Option<i32> {
        let (rmssi, rxsubchans) = self.read_rmssi_raw()?;

        if self.variant == QcomVariant::Rtc6226 {
            let stereo_available = (rxsubchans & v4l2::V4L2_TUNER_SUB_STEREO) != 0;
            let stereo_value = i32::from(stereo_available);
            let prev = self
                .rtc6226_reported_stereo
                .swap(stereo_value, Ordering::AcqRel);

            if prev != stereo_value {
                let mut patch = RadioStatePatch::empty();
                patch.stereo = Some(stereo_available);
                self.sink.send_radio_state_patch(&patch);
                log_msg!(
                    self.log,
                    "audio",
                    "RTC6226 receive stereo={stereo_value} rxsubchans=0x{:x}",
                    rxsubchans
                );
            }
        }

        Some(rmssi)
    }

    pub(super) fn read_sinr(&self) -> Option<i32> {
        let val = self.v4l2.get_ctrl(qcom_controls::V4L2_CTRL_IRIS_SINR)?;
        Some((val as u8) as i8 as i32)
    }

    pub(super) fn apply_mute(&self, muted: bool) -> bool {
        let mode = if muted {
            protocol::MuteMode::MuteBoth
        } else {
            protocol::MuteMode::NoMute
        };
        self.v4l2.set_ctrl(v4l2::V4L2_CID_AUDIO_MUTE, mode as i32)
    }

    fn reconcile_soft_mute(&self, desired: bool, initial: bool) -> bool {
        let id = qcom_controls::V4L2_CTRL_SOFT_MUTE;
        let actual = self.v4l2.get_ctrl(id);

        if actual == Some(i32::from(desired)) {
            return true;
        }

        // Known hard mute implementations either preserve the byte or force ON.
        // With no usable readback, only OFF needs recovery after startup.
        if desired && !initial && !matches!(actual, Some(0 | 1)) {
            log_msg!(
                self.log,
                "audio",
                "soft mute unavailable; retaining requested ON"
            );
            return true;
        }

        self.v4l2.set_ctrl(id, i32::from(desired))
    }

    pub(super) fn set_requested_soft_mute(&self, enabled: bool) -> bool {
        if self.variant == QcomVariant::Rtc6226 {
            return self
                .v4l2
                .set_ctrl(qcom_controls::V4L2_CTRL_SOFT_MUTE, i32::from(enabled));
        }

        let mut requested = self.requested_soft_mute.lock().unwrap();

        if !self.reconcile_soft_mute(enabled, true) {
            return false;
        }

        *requested = Some(enabled);
        true
    }

    pub(super) fn unmute(&self, startup: Option<bool>) -> bool {
        self.unmute_locked(startup, &mut self.requested_soft_mute.lock().unwrap())
    }

    fn unmute_locked(&self, startup: Option<bool>, requested: &mut Option<bool>) -> bool {
        if !self.apply_mute(false) {
            log_msg!(self.log, "error", "hard unmute failed");
            return false;
        }

        let desired = startup
            .or(*requested)
            .filter(|_| self.variant == QcomVariant::Iris);

        if let Some(desired) = desired {
            if !self.reconcile_soft_mute(desired, startup.is_some()) {
                log_msg!(
                    self.log,
                    "error",
                    "soft mute restoration failed desired={desired}"
                );
                return false;
            }

            *requested = Some(desired);
        }

        true
    }

    pub(super) fn unmute_after_scan(&self) {
        let mut requested = self.requested_soft_mute.lock().unwrap();

        if self.scan_muted.load(Ordering::Acquire) {
            let _ = self.unmute_locked(None, &mut requested);
            self.scan_muted.store(false, Ordering::Release);
        }
    }

    pub(super) fn apply_stereo_mode(&self, mode: protocol::StereoMode) -> bool {
        let Some(fd) = self.v4l2.fd() else {
            return false;
        };

        let mut tuner = v4l2::V4l2Tuner {
            index: 0,
            tuner_type: v4l2::V4L2_TUNER_RADIO,
            ..v4l2::V4l2Tuner::default()
        };

        match self.variant {
            QcomVariant::Iris => {
                let region = self.current_region.lock().unwrap();
                tuner = Self::iris_tuner(*region, mode);

                if self.v4l2.dev.set_tuner(fd, &tuner).is_err() {
                    return false;
                }

                self.storage.lock().unwrap().stereo_type = mode;
                return true;
            }
            QcomVariant::Rtc6226 => {
                // Preserve the RTC6226 frequency range when changing only audmode.
                let tuner_ok = self.v4l2.dev.get_tuner(fd, &mut tuner).is_ok();
                let missing_range = !tuner_ok || tuner.rangelow == 0 || tuner.rangehigh == 0;

                if missing_range {
                    let region = *self.current_region.lock().unwrap();
                    let profile = get_region_profile(region);
                    tuner.rangelow = khz_to_freq(profile.lower_frequency_khz);
                    tuner.rangehigh = khz_to_freq(profile.upper_frequency_khz);
                }

                tuner.audmode = if mode == protocol::StereoMode::Stereo {
                    v4l2::V4L2_TUNER_MODE_STEREO
                } else {
                    v4l2::V4L2_TUNER_MODE_MONO
                };
            }
        }

        if let Err(err) = self.v4l2.dev.set_tuner(fd, &tuner) {
            log_msg!(
                self.log,
                "audio",
                "set stereo failed, errno={:?} ({err})",
                err.raw_os_error()
            );
            return false;
        }

        self.storage.lock().unwrap().stereo_type = mode;
        true
    }

    pub(super) fn start_hw_seek(
        &self,
        mode: protocol::SearchMode,
        search_dir: i8,
        dwell_period: u8,
    ) -> bool {
        log_msg!(
            self.log,
            "search",
            "seek requested direction={search_dir} dwell={dwell_period}"
        );

        let Some(fd) = self.v4l2.fd() else {
            return false;
        };

        if !self
            .v4l2
            .set_ctrl(qcom_controls::V4L2_CTRL_SEARCH_MODE, mode as i32)
        {
            log_msg!(self.log, "search", "set seek mode failed");
            return false;
        }

        let mut dwell_ok = self
            .v4l2
            .set_ctrl(qcom_controls::V4L2_CTRL_SCAN_DWELL, dwell_period as i32);

        if !dwell_ok && dwell_period == 0 {
            log_msg!(
                self.log,
                "search",
                "scan dwell=0 rejected, falling back to dwell=1"
            );
            dwell_ok = self.v4l2.set_ctrl(qcom_controls::V4L2_CTRL_SCAN_DWELL, 1);
        }

        if !dwell_ok {
            log_msg!(self.log, "search", "set scan dwell failed");
            return false;
        }

        let hw_seek = v4l2::V4l2HwFreqSeek {
            tuner: 0,
            seek_type: v4l2::V4L2_TUNER_RADIO,
            seek_upward: search_dir as u32,
            // Request wrapping for full scans. Some drivers manage wrap internally.
            wrap_around: u32::from(mode == protocol::SearchMode::Scan),
            ..v4l2::V4l2HwFreqSeek::default()
        };

        if let Err(err) = self.v4l2.dev.hw_freq_seek(fd, &hw_seek) {
            log_msg!(
                self.log,
                "search",
                "seek failed, errno={:?} ({err})",
                err.raw_os_error()
            );
            return false;
        }

        log_msg!(self.log, "search", "seek direction={search_dir} accepted");
        true
    }

    /// Reads SINR (Iris) and/or RMSSI and emits a state patch; in normal background mode
    /// skips the second `G_TUNER` ioctl on Iris when SINR already succeeded.
    pub(super) fn publish_metrics(&self) -> bool {
        let mut sinr_opt = None;
        let mut cleared_sinr_on_fallback = false;
        let extended = self.extended_signal_info.load(Ordering::Acquire);

        if self.variant != QcomVariant::Rtc6226 && self.sinr_supported.load(Ordering::Acquire) {
            if let Some(sinr) = self.read_sinr() {
                sinr_opt = Some(sinr);
            } else {
                log_msg!(
                    self.log,
                    "legacy",
                    "SINR not supported via V4L2, falling back to RMSSI"
                );
                self.sinr_supported.store(false, Ordering::Release);
                cleared_sinr_on_fallback = true;
            }
        }

        // In normal background mode, avoid a second V4L2 ioctl when SINR already succeeded.
        let need_rmssi = extended || sinr_opt.is_none();
        let rmssi_opt = if need_rmssi { self.read_rmssi() } else { None };

        if sinr_opt.is_none() && rmssi_opt.is_none() {
            if cleared_sinr_on_fallback {
                let mut patch = RadioStatePatch::empty();
                patch.sinr = MetricPatch::Clear;
                self.sink.send_radio_state_patch(&patch);
            }

            return false;
        }

        log_msg!(self.log, "metric", "sinr={sinr_opt:?} rmssi={rmssi_opt:?}");
        let mut patch = RadioStatePatch::empty();
        patch.sinr = match sinr_opt {
            Some(v) => MetricPatch::Value(v),
            None => MetricPatch::Clear,
        };
        patch.rmssi = match rmssi_opt {
            Some(v) => MetricPatch::Value(v),
            None => MetricPatch::Clear,
        };
        self.sink.send_radio_state_patch(&patch);
        true
    }
}
