//! Qualcomm V4L2 (`radio-iris` / `radio-tavarua`) and Richwave RTC6226 FM receiver backend.

mod bootstrap;
pub mod events;
pub mod protocol;
mod rds;
mod spectrum;
pub mod state;
mod tuner;

#[cfg(test)]
mod tests;

pub use bootstrap::classify_v4l2_bootstrap_mode;
pub use state::{QcomSysOps, QcomVariant, RealQcomSysOps};

use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::thread;

use crate::backend::qcom_controls;
use crate::backend::v4l2_qcom::state::{
    ERR_ALREADY_ENABLED, ERR_CANT_SET_REGION, ERR_FAILED, ERR_INVALID_ANTENNA, METRIC_SETTLE_MS,
    QcomCore,
};
use crate::backend::{Backend, BackendKind, BackendResult};
use crate::log_msg;
use crate::protocol::state::EventSink;
use crate::radio::config::{SignalThreshold, StartupConfig, StartupRegion, StereoMode};
use crate::radio::deadline::monotonic_ms;
use crate::radio::region::{clamp_frequency_to_region, get_region_profile};
use crate::sys::v4l2::{RealV4l2Device, V4l2Device};

pub struct V4l2QcomBackend {
    core: Arc<QcomCore>,
}

impl V4l2QcomBackend {
    pub fn new(sink: Arc<dyn EventSink>) -> Self {
        Self::with_deps(
            QcomVariant::Iris,
            Arc::new(RealV4l2Device),
            sink,
            Arc::new(RealQcomSysOps),
        )
    }

    pub fn new_rtc6226(sink: Arc<dyn EventSink>) -> Self {
        Self::with_deps(
            QcomVariant::Rtc6226,
            Arc::new(RealV4l2Device),
            sink,
            Arc::new(RealQcomSysOps),
        )
    }

    pub fn with_deps(
        variant: QcomVariant,
        dev: Arc<dyn V4l2Device>,
        sink: Arc<dyn EventSink>,
        sys: Arc<dyn QcomSysOps>,
    ) -> Self {
        Self {
            core: QcomCore::new(variant, dev, sink, sys),
        }
    }

    #[cfg(test)]
    fn clear_metric_settle_for_test(&self) {
        self.core.metric_resume_at_ms.store(0, Ordering::Release);
    }

    #[cfg(test)]
    fn is_event_thread_started(&self) -> bool {
        self.core.event_thread.lock().unwrap().is_some()
    }

    #[cfg(test)]
    fn set_spectrum_timing_for_test(&self, settle_ms: u64, sample_gap_ms: u64) {
        self.core
            .spectrum_settle_ms
            .store(settle_ms, Ordering::Release);
        self.core
            .spectrum_sample_gap_ms
            .store(sample_gap_ms, Ordering::Release);
    }
}

impl Drop for V4l2QcomBackend {
    fn drop(&mut self) {
        self.shutdown();
    }
}

impl Backend for V4l2QcomBackend {
    fn kind(&self) -> BackendKind {
        match self.core.variant {
            QcomVariant::Iris => BackendKind::V4l2Qcom,
            QcomVariant::Rtc6226 => BackendKind::V4l2Rtc6226,
        }
    }

    fn init(&self) -> BackendResult {
        if self.core.open_device() {
            Ok(())
        } else {
            Err(ERR_FAILED)
        }
    }

    fn enable(&self, config: &StartupConfig) -> BackendResult {
        let stereo = config.stereo.v4l2_stereo()?;
        if self.core.variant == QcomVariant::Rtc6226 {
            self.core
                .rtc6226_reported_stereo
                .store(-1, Ordering::Release);
        }

        if self.core.enabled.load(Ordering::Acquire) {
            log_msg!(self.core.log, "enable", "rejected: already enabled");
            return Err(ERR_ALREADY_ENABLED);
        }

        if self.core.event_thread.lock().unwrap().is_some() && !self.core.stop_event_thread() {
            log_msg!(
                self.core.log,
                "enable",
                "rejected: previous event thread still active"
            );
            return Err(ERR_FAILED);
        }

        if self.core.v4l2.fd().is_none() && !self.core.open_device() {
            return Err(ERR_FAILED);
        }

        let profile = get_region_profile(config.region);
        let cfg_data = protocol::FmConfigData {
            emphasis: profile.emphasis,
            spacing: protocol::ChannelSpace::from_khz(config.spacing_khz),
            antenna: config.antenna as u8,
        };

        log_msg!(self.core.log, "enable", "requested");
        log_msg!(
            self.core.log,
            "setup",
            "runtime region_vendor={} lower_khz={} upper_khz={} spacing_vendor={} emphasis={} rds_vendor={} stereo={} soft_mute={} antenna={}",
            profile.legacy_band,
            profile.lower_frequency_khz,
            profile.upper_frequency_khz,
            cfg_data.spacing as i32,
            cfg_data.emphasis,
            profile.rds_standard,
            i32::from(stereo),
            i32::from(config.soft_mute),
            config.antenna
        );

        if !self.core.prepare_receiver(&cfg_data) {
            return self.core.rollback_enable(ERR_FAILED);
        }

        // Driver rejects RDS_ON if the band is configured first. Keep RDS
        // setup before apply_band(), then tune and unmute last.
        let rds_system = protocol::RdsSystem::from_vendor(profile.rds_standard);

        if !self.core.apply_rds_config(rds_system) {
            return self.core.rollback_enable(ERR_FAILED);
        }

        if self.core.variant == QcomVariant::Iris {
            self.core.storage.lock().unwrap().stereo_type = if stereo {
                protocol::StereoMode::Stereo
            } else {
                protocol::StereoMode::Mono
            };
        }

        if !self.core.apply_band(config.region) {
            return self.core.rollback_enable(ERR_CANT_SET_REGION);
        }

        if let Err(e) = self.set_stereo(config.stereo) {
            return self.core.rollback_enable(e);
        }

        if let Err(e) = self.set_auto_af(config.auto_af) {
            return self.core.rollback_enable(e);
        }

        let is_rtc = self.core.variant == QcomVariant::Rtc6226;

        if is_rtc && let Err(e) = self.set_soft_mute(config.soft_mute) {
            return self.core.rollback_enable(e);
        }

        if let Err(e) = self.set_frequency(config.frequency_khz) {
            return self.core.rollback_enable(e);
        }

        if !self.core.unmute(Some(config.soft_mute)) {
            return self.core.rollback_enable(ERR_FAILED);
        }

        log_msg!(
            self.core.log,
            "audio",
            "set mute={} accepted",
            protocol::MuteMode::NoMute as i32
        );

        log_msg!(self.core.log, "enable", "accepted");
        self.core.enabled.store(true, Ordering::Release);
        Ok(())
    }

    fn disable(&self) -> BackendResult {
        self.core.stop_spectrum_thread();

        if self.core.disable_receiver() {
            self.core.enabled.store(false, Ordering::Release);
            self.core.scan_state.lock().unwrap().reset();
            Ok(())
        } else {
            Err(ERR_FAILED)
        }
    }

    fn set_frequency(&self, frequency_khz: u32) -> BackendResult {
        if self.core.is_busy() {
            return Err(ERR_FAILED);
        }

        if !self.core.tune_frequency_khz(frequency_khz) {
            return Err(ERR_FAILED);
        }

        self.core.metric_resume_at_ms.store(
            monotonic_ms().saturating_add(METRIC_SETTLE_MS),
            Ordering::Release,
        );
        Ok(())
    }

    fn jump(&self, direction: i32) -> BackendResult<u32> {
        if self.core.is_busy() {
            return Err(ERR_FAILED);
        }

        let current_khz = self.core.read_frequency_khz();

        if current_khz == 0 {
            return Err(ERR_FAILED);
        }

        let step_khz = self.core.storage.lock().unwrap().space_type.step_khz();

        let target_khz = if direction >= 0 {
            current_khz.saturating_add(step_khz)
        } else {
            current_khz.saturating_sub(step_khz)
        };

        if !self.core.tune_frequency_khz(target_khz) {
            return Err(ERR_FAILED);
        }

        self.core.metric_resume_at_ms.store(
            monotonic_ms().saturating_add(METRIC_SETTLE_MS),
            Ordering::Release,
        );
        Ok(target_khz)
    }

    fn seek(&self, direction: i32) -> BackendResult {
        if self.core.is_busy() {
            return Err(ERR_FAILED);
        }

        if !self.core.scan_state.lock().unwrap().begin_seek() {
            log_msg!(
                self.core.log,
                "search",
                "seek rejected because another search is active"
            );
            return Err(ERR_FAILED);
        }

        let dir = if direction >= 0 { 1 } else { 0 };
        let seek_ok = self.core.start_hw_seek(protocol::SearchMode::Seek, dir, 7);

        if seek_ok {
            let (started, completed) = self.core.scan_state.lock().unwrap().start_seek();

            if completed {
                self.core.sink.send_native_event("seek_done");
                let _ = self.core.publish_metrics();
            }

            return if started { Ok(()) } else { Err(ERR_FAILED) };
        }

        self.core.scan_state.lock().unwrap().seek_failed();
        Err(ERR_FAILED)
    }

    fn set_power_mode(&self, low_power: bool) -> BackendResult {
        if self.core.is_busy() {
            return Err(ERR_FAILED);
        }

        log_msg!(
            self.core.log,
            "setup",
            "set low_power={}",
            i32::from(low_power)
        );

        let mode = if low_power {
            protocol::PowerMode::Low
        } else {
            protocol::PowerMode::Normal
        };

        if self
            .core
            .v4l2
            .set_ctrl(qcom_controls::V4L2_CTRL_LOW_POWER_MODE, mode as i32)
        {
            Ok(())
        } else {
            Err(ERR_FAILED)
        }
    }

    fn set_stereo(&self, mode: StereoMode) -> BackendResult {
        let enabled = mode.v4l2_stereo()?;

        log_msg!(self.core.log, "audio", "set stereo={}", i32::from(enabled));

        let mode = if enabled {
            protocol::StereoMode::Stereo
        } else {
            protocol::StereoMode::Mono
        };

        if self.core.apply_stereo_mode(mode) {
            Ok(())
        } else {
            Err(ERR_FAILED)
        }
    }

    fn set_antenna(&self, antenna: i32) -> BackendResult {
        log_msg!(self.core.log, "setup", "set antenna={antenna}");

        if self.core.apply_antenna(antenna as u8) {
            Ok(())
        } else {
            Err(ERR_INVALID_ANTENNA)
        }
    }

    fn set_region(&self, region: StartupRegion) -> BackendResult {
        if self.core.is_busy() {
            return Err(ERR_FAILED);
        }

        let prev_region = *self.core.current_region.lock().unwrap();
        let prev_profile = get_region_profile(prev_region);
        let tracked_freq = {
            let confirmed = self.core.scan_state.lock().unwrap().confirmed_khz;

            if confirmed > 0 {
                confirmed as u32
            } else {
                let current = self.core.current_frequency_khz.load(Ordering::Acquire);

                if current > 0 {
                    current as u32
                } else {
                    self.core.read_frequency_khz()
                }
            }
        };

        let profile = get_region_profile(region);
        log_msg!(self.core.log, "setup", "set region={}", region.as_str());
        log_msg!(
            self.core.log,
            "setup",
            "apply region_vendor={} lower_khz={} upper_khz={} emphasis={} rds_vendor={}",
            profile.legacy_band,
            profile.lower_frequency_khz,
            profile.upper_frequency_khz,
            profile.emphasis,
            profile.rds_standard
        );

        if !self.core.apply_band(region) {
            return Err(ERR_CANT_SET_REGION);
        }

        if !self.core.apply_emphasis(profile.emphasis) {
            return Err(ERR_FAILED);
        }

        let rds_system = protocol::RdsSystem::from_vendor(profile.rds_standard);

        if !self.core.apply_rds_system(rds_system) {
            return Err(ERR_FAILED);
        }

        let current_freq = if self.core.variant == QcomVariant::Iris && tracked_freq > 0 {
            tracked_freq
        } else {
            self.core.read_frequency_khz()
        };

        if current_freq == 0 {
            return Ok(());
        }

        let target = clamp_frequency_to_region(profile, current_freq);

        if target != current_freq {
            return self.set_frequency(target);
        }

        // On Qualcomm Iris, changing the lower band edge shifts the firmware's
        // channel-offset frequency returned by GET_STATION_PARAM (e.g. 88.4 MHz in EU
        // reads back as 76.9 MHz in JP) without moving the synthesizer or emitting
        // TUNE_SUCC. Refresh the cached driver frequency after recv_conf and re-anchor
        // only when it diverged, keeping tune_pending=false so TUNE_SUCC is treated as
        // a same-frequency refresh without wiping RDS.
        let lower_band_changed = self.core.variant == QcomVariant::Iris
            && prev_profile.lower_frequency_khz != profile.lower_frequency_khz;

        if lower_band_changed {
            let _ = self.core.read_rmssi_raw();
            let hw_freq = self.core.read_frequency_khz();

            if hw_freq != target {
                log_msg!(
                    self.core.log,
                    "tune",
                    "re-anchoring Iris frequency_khz={target} after band shift (driver_khz={hw_freq})"
                );

                if !self.core.apply_frequency_khz(target) {
                    return Err(ERR_FAILED);
                }
            }
        }

        Ok(())
    }

    fn set_spacing(&self, spacing_khz: i32) -> BackendResult {
        if self.core.is_busy() {
            return Err(ERR_FAILED);
        }

        log_msg!(self.core.log, "setup", "set spacing_khz={spacing_khz}");
        let spacing = protocol::ChannelSpace::from_khz(spacing_khz);

        if self.core.apply_spacing(spacing) {
            Ok(())
        } else {
            Err(ERR_FAILED)
        }
    }

    fn search(&self) -> BackendResult {
        if self.core.spectrum_active.load(Ordering::Acquire) {
            return Err(ERR_FAILED);
        }

        let scan_rejected = self.core.scan_muted.load(Ordering::Acquire)
            || !self.core.scan_state.lock().unwrap().start();

        if scan_rejected {
            log_msg!(
                self.core.log,
                "search",
                "scan rejected because another scan is active"
            );
            return Err(ERR_FAILED);
        }

        let region = *self.core.current_region.lock().unwrap();
        let profile = get_region_profile(region);
        // Iris wraps from the upper edge. RTC6226 starts its own upward scan
        // and checks the lower edge on the final wrap.
        log_msg!(
            self.core.log,
            "search",
            "scan start frequency_khz={}",
            profile.upper_frequency_khz
        );

        if self.core.apply_mute(true) {
            self.core.scan_muted.store(true, Ordering::Release);
        }

        if !self.core.tune_frequency_khz(profile.upper_frequency_khz) {
            self.core.scan_state.lock().unwrap().start_failed();
            self.core.unmute_after_scan();
            return Err(ERR_FAILED);
        }

        log_msg!(
            self.core.log,
            "search",
            "scan requested mode={} direction=1 dwell=0",
            protocol::SearchMode::Scan as i32
        );
        let scan_ok = self.core.start_hw_seek(protocol::SearchMode::Scan, 1, 0);

        if scan_ok {
            return Ok(());
        }

        self.core.scan_state.lock().unwrap().start_failed();
        self.core.unmute_after_scan();
        Err(ERR_FAILED)
    }

    fn cancel_search(&self) -> BackendResult {
        let cancelling = self.core.scan_state.lock().unwrap().begin_cancel();
        log_msg!(self.core.log, "search", "cancel requested");

        if self
            .core
            .v4l2
            .set_ctrl(qcom_controls::V4L2_CTRL_SEARCH_ON, 0)
        {
            return Ok(());
        }

        if cancelling {
            self.core.scan_state.lock().unwrap().cancel_failed();
        }

        Err(ERR_FAILED)
    }

    fn start_spectrum(&self) -> BackendResult {
        if !self.core.enabled.load(Ordering::Acquire) || self.core.is_busy() {
            return Err(ERR_FAILED);
        }

        if self
            .core
            .spectrum_active
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .is_err()
        {
            return Err(ERR_FAILED);
        }

        if let Some(prev) = self.core.spectrum_thread.lock().unwrap().take() {
            let _ = prev.join();
        }

        self.core.spectrum_cancel.store(false, Ordering::Release);
        let saved_freq = self.core.read_frequency_khz();
        let saved_spacing = self.core.storage.lock().unwrap().space_type;
        let region = *self.core.current_region.lock().unwrap();

        let core = Arc::clone(&self.core);
        let spawned = thread::Builder::new()
            .name("fm-qcom-spec".into())
            .spawn(move || core.spectrum_worker(saved_freq, saved_spacing, region));

        match spawned {
            Ok(handle) => {
                *self.core.spectrum_thread.lock().unwrap() = Some(handle);
                Ok(())
            }
            Err(err) => {
                log_msg!(self.core.log, "spectrum", "thread spawn failed: {err}");
                self.core.spectrum_active.store(false, Ordering::Release);
                Err(ERR_FAILED)
            }
        }
    }

    fn cancel_spectrum(&self) -> BackendResult {
        self.core.stop_spectrum_thread();
        Ok(())
    }

    fn set_auto_af(&self, enabled: bool) -> BackendResult {
        if self.core.variant == QcomVariant::Rtc6226 {
            log_msg!(
                self.core.log,
                "af",
                "RTC6226 AF_JUMP is unsupported (no-op), skipping auto={}",
                i32::from(enabled)
            );
            return Ok(());
        }

        log_msg!(self.core.log, "af", "set auto={}", i32::from(enabled));

        if self
            .core
            .v4l2
            .set_ctrl(qcom_controls::V4L2_CTRL_AF_JUMP, i32::from(enabled))
        {
            Ok(())
        } else {
            Err(ERR_FAILED)
        }
    }

    fn set_soft_mute(&self, enabled: bool) -> BackendResult {
        log_msg!(
            self.core.log,
            "audio",
            "set soft_mute={}",
            i32::from(enabled)
        );

        if self.core.set_requested_soft_mute(enabled) {
            Ok(())
        } else {
            Err(ERR_FAILED)
        }
    }

    fn set_notch_filter(&self, mode: i32) -> BackendResult {
        if !(0..=2).contains(&mode) {
            return Err(ERR_FAILED);
        }

        log_msg!(self.core.log, "audio", "set notch_filter={mode}");

        if self
            .core
            .v4l2
            .set_ctrl(qcom_controls::V4L2_CTRL_SET_NOTCH_FILTER, mode)
        {
            Ok(())
        } else {
            Err(ERR_FAILED)
        }
    }

    fn set_signal_threshold(&self, threshold: SignalThreshold) -> BackendResult {
        let preset = threshold.preset();

        match self.core.variant {
            QcomVariant::Iris => {
                log_msg!(
                    self.core.log,
                    "search",
                    "set signal_threshold={} sinr={} fallback_level={}",
                    threshold.as_str(),
                    preset.sinr_threshold_db,
                    preset.qcom_signal_level
                );
                // Prefer Iris SINR_THRESHOLD (dB); fall back to legacy Tavarua SIGNAL_TH (0..3)
                // only when the driver rejects SINR_THRESHOLD.
                let ok = self.core.v4l2.set_ctrl(
                    qcom_controls::V4L2_CTRL_SINR_THRESHOLD,
                    preset.sinr_threshold_db,
                ) || self.core.v4l2.set_ctrl(
                    qcom_controls::V4L2_CTRL_SIGNAL_THRESHOLD,
                    preset.qcom_signal_level,
                );

                if ok { Ok(()) } else { Err(ERR_FAILED) }
            }
            QcomVariant::Rtc6226 => {
                // RTC6226 SIGNAL_TH writes SEEKCFG1[11:8] = rssi / 4 (4 dBuV step, range 0..60 dBuV).
                log_msg!(
                    self.core.log,
                    "search",
                    "set signal_threshold={} rssi_dbuv={}",
                    threshold.as_str(),
                    preset.rtc6226_rssi_dbuv
                );
                let ok = self.core.v4l2.set_ctrl(
                    qcom_controls::V4L2_CTRL_SIGNAL_THRESHOLD,
                    preset.rtc6226_rssi_dbuv,
                );

                if ok { Ok(()) } else { Err(ERR_FAILED) }
            }
        }
    }

    fn set_slimbus(&self, _enabled: bool) -> BackendResult {
        Ok(())
    }

    fn set_extended_signal_info(&self, enabled: bool) {
        self.core
            .extended_signal_info
            .store(enabled, Ordering::Release);
    }

    fn request_signal_metric(&self) -> bool {
        if !self.core.can_request_signal_metric() {
            return false;
        }

        self.core.expire_lost_sync();
        self.core.publish_metrics()
    }

    fn shutdown(&self) {
        self.core.stop_spectrum_thread();
        let disable_receiver = self.core.enabled.swap(false, Ordering::AcqRel);
        log_msg!(
            self.core.log,
            "shutdown",
            "requested disable_receiver={}",
            i32::from(disable_receiver)
        );
        self.core.scan_state.lock().unwrap().reset();

        if disable_receiver && !self.core.apply_tuner_state(protocol::FmTunerState::Off) {
            log_msg!(self.core.log, "shutdown", "failed to set radio state off");
        }

        if !self.core.direct_v4l2_transport.load(Ordering::Acquire) {
            self.core.sys.write_prop("ctl.stop", "fm_dl");
        } else {
            self.core.clear_direct_init_marker();
        }

        self.core.stop_event_thread();
        log_msg!(self.core.log, "shutdown", "completed");
    }
}
