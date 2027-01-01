//! Qualcomm FM backend talking directly to `libfm-hci.so` via the Helium HCI protocol.
//!
//! Uses controller-processed RDS events for PS (with TP/TA/MS), RT, AF, ECC, and RT+,
//! plus `blockStatus`-validated raw `HCI_EV_RDS_RX_DATA` groups for 4A (Clock-Time)
//! and 10A (PTYN).

pub mod events;
pub mod ffi;
pub mod protocol;
mod rds;
mod spectrum;
mod state;
mod tuner;

#[cfg(test)]
mod tests;

use std::sync::Arc;
#[cfg(test)]
use std::sync::atomic::Ordering;
use std::thread;
use std::time::{Duration, Instant};

use crate::backend::hci_qcom::ffi::{FmHciTransport, HciEventHandler, RealFmHciTransport};
use crate::backend::hci_qcom::state::{
    CLOSE_TIMEOUT_MS, CMD_TIMEOUT_MS, ENABLE_TIMEOUT_MS, HciCore, METRIC_TIMEOUT_MS,
    SHUTDOWN_TIMEOUT_MS,
};
use crate::backend::{Backend, BackendKind, BackendResult};
use crate::log_msg;
use crate::protocol::state::{EventSink, RadioStatePatch};
use crate::radio::config::{SignalThreshold, StartupConfig, StartupRegion, StereoMode};

pub struct HciQcomBackend {
    core: Arc<HciCore>,
}

impl HciQcomBackend {
    fn drain_cancel(&self) {
        let s = self.core.state.lock().unwrap();
        let Some(cancel) = &s.cancel else {
            return;
        };

        let limit_ms = cancel.timeout_ms(self.core.scan_tune_timeout_ms);
        let remaining = Duration::from_millis(limit_ms).saturating_sub(cancel.started.elapsed());
        let (mut s, _) = self
            .core
            .event_cond
            .wait_timeout_while(s, remaining, |s| s.enabled && s.cancel.is_some())
            .unwrap();

        if s.cancel.take().is_some() {
            log_msg!(self.core.log, "search", "cancel drain expired");
        }
    }

    pub fn new(sink: Arc<dyn EventSink>) -> Self {
        Self::with_transport(Arc::new(RealFmHciTransport::new()), sink)
    }

    pub fn with_transport(transport: Arc<dyn FmHciTransport>, sink: Arc<dyn EventSink>) -> Self {
        Self {
            core: HciCore::new(transport, sink),
        }
    }

    #[cfg(test)]
    fn with_transport_and_timeouts(
        transport: Arc<dyn FmHciTransport>,
        sink: Arc<dyn EventSink>,
        scan_tune_timeout_ms: u64,
        tune_pending_timeout_ms: u64,
        seek_timeout_ms: u64,
    ) -> Self {
        Self {
            core: HciCore::new_with_timeouts(
                transport,
                sink,
                scan_tune_timeout_ms,
                tune_pending_timeout_ms,
                seek_timeout_ms,
            ),
        }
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

    pub fn shutdown_with_timeout(&self, timeout_ms: u64) -> BackendResult {
        self.core.stop_spectrum_thread();
        let (need_off, need_wait) = {
            let mut s = self.core.state.lock().unwrap();

            if s.receiver_cleanup_needed {
                if !s.disable_pending {
                    s.disable_pending = true;
                    (true, true)
                } else {
                    (false, true)
                }
            } else {
                (false, false)
            }
        };

        if need_off {
            if self
                .core
                .send_cmd_raw(protocol::HCI_OP_DISABLE_RECV, &[])
                .is_err()
            {
                self.core.state.lock().unwrap().disable_pending = false;
                log_msg!(
                    self.core.log,
                    "error",
                    "failed to transmit disable command during shutdown"
                );
                return Err("failed to transmit disable command during shutdown");
            }

            let _ = self
                .core
                .send_cmd_raw(protocol::HCI_OP_ENABLE_SLIMBUS, &[0]);
        }

        if need_wait {
            let guard = self.core.state.lock().unwrap();
            let (s, _) = self
                .core
                .event_cond
                .wait_timeout_while(guard, Duration::from_millis(timeout_ms), |st| {
                    st.receiver_cleanup_needed
                })
                .unwrap();

            if s.receiver_cleanup_needed {
                log_msg!(
                    self.core.log,
                    "error",
                    "timed out waiting for HCI disable completion"
                );
                return Err("timed out waiting for HCI disable completion");
            }
        }

        let is_initialized = self.core.state.lock().unwrap().initialized;

        if is_initialized {
            self.core.transport.close();
            let guard = self.core.state.lock().unwrap();
            let (mut s, _) = self
                .core
                .event_cond
                .wait_timeout_while(guard, Duration::from_millis(CLOSE_TIMEOUT_MS), |st| {
                    !st.close_done
                })
                .unwrap();
            s.initialized = false;
        }

        Ok(())
    }
}

impl Backend for HciQcomBackend {
    fn kind(&self) -> BackendKind {
        BackendKind::HciQcom
    }

    fn init(&self) -> BackendResult {
        {
            let mut s = self.core.state.lock().unwrap();

            if s.initialized {
                log_msg!(self.core.log, "open", "already initialized");
                return Ok(());
            }

            s.close_done = false;
        }

        let handler: Arc<dyn HciEventHandler> = self.core.clone();

        if let Err(err) = self.core.transport.init(handler) {
            log_msg!(self.core.log, "error", "{err}");
            return Err(err);
        }

        self.core.state.lock().unwrap().initialized = true;
        Ok(())
    }

    fn enable(&self, config: &StartupConfig) -> BackendResult {
        self.init()?;

        {
            let mut s = self.core.state.lock().unwrap();
            s.apply_region_profile(config.region);
            s.spacing_khz = config.spacing_khz;
            s.stereo_requested = config.stereo;
            s.soft_mute = config.soft_mute;
            s.antenna = config.antenna;
            s.auto_af = config.auto_af;
            s.published_frequency_khz = None;
            s.confirmed_frequency_khz = config.frequency_khz;
            s.current_frequency_khz = config.frequency_khz;
            s.disable_pending = false;
            s.cancel = None;
            s.awaiting_search_status = false;
            s.tune_pending = false;
            s.tune_started_at = None;
            s.reset_seek();
            s.metric_pending = false;
            s.reset_scan();
            s.reset_rds();
        }

        log_msg!(
            self.core.log,
            "enable",
            "startup freq={} region={} spacing={} stereo={:?} soft_mute={} antenna={} af={}",
            config.frequency_khz,
            config.region.as_str(),
            config.spacing_khz,
            config.stereo,
            i32::from(config.soft_mute),
            config.antenna,
            i32::from(config.auto_af)
        );

        if self.set_slimbus(true).is_err() {
            log_msg!(
                self.core.log,
                "enable",
                "slimbus enable failed before receiver enable, continuing"
            );
        }

        if let Err(err) = self.core.send_cmd_sync_ok(
            protocol::HCI_OP_ENABLE_RECV,
            &[],
            "failed to enable FM receiver",
            ENABLE_TIMEOUT_MS,
        ) {
            let _ = self.set_slimbus(false);
            return Err(err);
        }

        {
            let mut s = self.core.state.lock().unwrap();
            s.enabled = true;
            s.receiver_cleanup_needed = true;
        }

        let configure_result = (|| -> BackendResult {
            self.core.apply_recv_conf()?;
            self.set_stereo(config.stereo)?;

            // Some Qualcomm controllers reject SetAntenna when antenna selection is fixed in HW.
            if self.set_antenna(config.antenna).is_err() {
                log_msg!(
                    self.core.log,
                    "enable",
                    "antenna={} rejected by controller, continuing",
                    config.antenna
                );
            }

            self.set_soft_mute(config.soft_mute)?;
            self.core.apply_signal_threshold()?;

            let notch_mode = self.core.state.lock().unwrap().notch_filter_mode;

            if notch_mode != 0 && self.set_notch_filter(notch_mode).is_err() {
                log_msg!(
                    self.core.log,
                    "enable",
                    "notch_filter={notch_mode} rejected by controller, continuing"
                );
            }

            let (lp, af) = {
                let s = self.core.state.lock().unwrap();
                (s.low_power, s.auto_af)
            };

            self.core.apply_rds_config(lp, af)?;
            self.set_frequency(config.frequency_khz)
        })();

        if let Err(err) = configure_result {
            let _ = self.disable();
            return Err(err);
        }

        Ok(())
    }

    fn disable(&self) -> BackendResult {
        self.core.stop_spectrum_thread();

        {
            let mut s = self.core.state.lock().unwrap();

            if !s.initialized {
                log_msg!(self.core.log, "error", "FM HCI backend is not initialized");
                return Err("FM HCI backend is not initialized");
            }

            if !s.enabled && !s.receiver_cleanup_needed {
                log_msg!(self.core.log, "disable", "already disabled");
                return Ok(());
            }

            s.disable_pending = true;
            s.cancel = None;
            s.awaiting_search_status = false;
            self.core.event_cond.notify_all();
            s.tune_pending = false;
            s.tune_started_at = None;
            s.reset_seek();
            s.metric_pending = false;
            s.metric_started_at = None;
            s.reset_scan();
            s.reset_rds();
        }

        let disabled_ok = matches!(
            self.core
                .send_cmd_sync(protocol::HCI_OP_DISABLE_RECV, &[], SHUTDOWN_TIMEOUT_MS),
            Some((protocol::FM_HC_STATUS_SUCCESS, _))
        );

        let _ = self.set_slimbus(false);

        if disabled_ok {
            {
                let mut s = self.core.state.lock().unwrap();
                s.enabled = false;
                s.disable_pending = false;
                s.receiver_cleanup_needed = false;
                s.scan_muted = false;
            }

            self.core.event_cond.notify_all();
            self.core.sink.send_native_event("disabled");
            return Ok(());
        }

        log_msg!(self.core.log, "error", "failed to disable FM receiver");
        Err("failed to disable FM receiver")
    }

    fn set_frequency(&self, frequency_khz: u32) -> BackendResult {
        let (need_cancel, was_scan) = {
            let mut s = self.core.state.lock().unwrap();

            if !s.enabled || s.disable_pending || s.spectrum_active {
                log_msg!(self.core.log, "error", "FM receiver is not enabled or busy");
                return Err("FM receiver is not enabled");
            }

            let was_scan = s.scan_active;
            let need_cancel = s.seek_active || was_scan;

            if need_cancel {
                let end_seen = !was_scan && s.seek_complete_received;
                let tune_seen = !was_scan && s.seek_tune_received;
                let mut drain = if was_scan {
                    state::CancelDrain::for_scan()
                } else if end_seen {
                    state::CancelDrain::for_late_seek_tune()
                } else {
                    state::CancelDrain::for_seek(false)
                };

                if tune_seen && s.confirmed_frequency_khz > 0 {
                    drain.restore_khz = Some(s.confirmed_frequency_khz as i32);
                }

                s.cancel = Some(drain);
                s.reset_seek();
                s.reset_scan();
            } else {
                // An explicit tune supersedes asynchronous cancellation recovery.
                s.cancel = None;
            }

            s.current_frequency_khz = frequency_khz;
            s.tune_pending = true;
            s.tune_started_at = Some(Instant::now());
            s.scan_start_tune_freq_khz = None;
            s.scan_start_tune_failed = false;
            s.reset_rds();
            (need_cancel, was_scan)
        };

        if need_cancel {
            let cancel_ok = self
                .core
                .send_cmd_sync_ok(
                    protocol::HCI_OP_CANCEL_SEARCH,
                    &[],
                    "failed to cancel search before tune",
                    CMD_TIMEOUT_MS,
                )
                .is_ok();

            if was_scan {
                self.core.apply_mute(false);
            }

            if cancel_ok {
                self.drain_cancel();
            }

            let mut s = self.core.state.lock().unwrap();

            if !s.enabled || s.disable_pending || s.spectrum_active {
                log_msg!(self.core.log, "error", "FM receiver is not enabled or busy");
                return Err("FM receiver is not enabled");
            }

            s.cancel = None;
            s.current_frequency_khz = frequency_khz;
            s.tune_pending = true;
            s.tune_started_at = Some(Instant::now());
        }

        let freq_param = (frequency_khz as i32).to_le_bytes();

        if self
            .core
            .send_cmd_raw(protocol::HCI_OP_TUNE_STATION, &freq_param)
            .is_err()
        {
            let reconcile_khz = {
                let mut s = self.core.state.lock().unwrap();
                s.tune_pending = false;
                s.tune_started_at = None;
                s.current_frequency_khz = s.confirmed_frequency_khz;
                let confirmed = s.confirmed_frequency_khz;
                let mismatch =
                    confirmed > 0 && !s.is_busy() && s.published_frequency_khz != Some(confirmed);

                if mismatch {
                    s.published_frequency_khz = Some(confirmed);
                    s.reset_rds();
                    Some(confirmed as i32)
                } else {
                    None
                }
            };

            if let Some(freq) = reconcile_khz {
                let mut patch = RadioStatePatch::station_metadata_reset();
                patch.frequency_khz = Some(freq);
                self.core.sink.send_radio_state_patch(&patch);
            }

            log_msg!(self.core.log, "error", "failed to transmit tune command");
            return Err("failed to transmit tune command");
        }

        Ok(())
    }

    fn jump(&self, direction: i32) -> BackendResult<u32> {
        let target = {
            let s = self.core.state.lock().unwrap();

            if !s.enabled || s.spectrum_active {
                log_msg!(self.core.log, "error", "FM receiver is not enabled or busy");
                return Err("FM receiver is not enabled");
            }

            let step = if s.spacing_khz > 0 {
                s.spacing_khz
            } else {
                100
            };
            let delta = if direction >= 0 { step } else { -step };
            let mut next = (s.current_frequency_khz as i32) + delta;

            if next > s.upper_band_khz {
                next = s.lower_band_khz;
            } else if next < s.lower_band_khz {
                next = s.upper_band_khz;
            }

            next as u32
        };

        self.set_frequency(target)?;
        Ok(target)
    }

    fn seek(&self, direction: i32) -> BackendResult {
        self.drain_cancel();

        {
            let mut s = self.core.state.lock().unwrap();

            if !s.enabled || s.disable_pending || s.is_busy() || s.scan_muted {
                log_msg!(self.core.log, "error", "FM receiver is not enabled or busy");
                return Err("FM receiver is not enabled");
            }

            s.reset_scan();
            s.reset_rds();
            s.tune_pending = false;
            s.tune_started_at = None;
            s.seek_active = true;
            s.seek_started_at = Some(Instant::now());
            s.seek_complete_received = false;
            s.seek_tune_received = false;
            s.awaiting_search_status = s.search_status_seen;
        }

        let req = protocol::HciFmSearchStationReq {
            srch_mode: protocol::HCI_SEARCH_MODE_SEEK,
            scan_time: 0,
            srch_dir: if direction >= 0 {
                protocol::HCI_SEARCH_DIR_UP
            } else {
                protocol::HCI_SEARCH_DIR_DOWN
            },
        };

        if self
            .core
            .send_cmd_raw(protocol::HCI_OP_SEARCH_STATIONS, &req.to_bytes())
            .is_err()
        {
            self.core.state.lock().unwrap().reset_seek();
            log_msg!(self.core.log, "error", "failed to start seek");
            return Err("failed to start seek");
        }

        Ok(())
    }

    fn search(&self) -> BackendResult {
        self.drain_cancel();
        let start_freq = {
            let mut s = self.core.state.lock().unwrap();

            if !s.enabled || s.disable_pending || s.is_busy() || s.scan_muted {
                log_msg!(self.core.log, "error", "FM receiver is not enabled or busy");
                return Err("FM receiver is not enabled");
            }

            s.reset_seek();
            s.reset_scan();
            s.tune_pending = true;
            s.tune_started_at = Some(Instant::now());
            // Start from upper_band_khz so upward SCAN wraps immediately to lower_band_khz
            // and checks the lower band edge (e.g. 87.5 MHz) before monotonicity stops on wrap.
            s.scan_start_tune_freq_khz = Some(s.upper_band_khz);
            s.scan_start_tune_failed = false;
            s.reset_rds();
            s.upper_band_khz
        };

        self.core.apply_mute(true);

        if self
            .core
            .send_cmd_raw(protocol::HCI_OP_TUNE_STATION, &start_freq.to_le_bytes())
            .is_err()
        {
            let mut s = self.core.state.lock().unwrap();
            s.tune_pending = false;
            s.tune_started_at = None;
            s.reset_scan();
            drop(s);
            self.core.apply_mute(false);
            log_msg!(
                self.core.log,
                "error",
                "failed to tune scan start frequency"
            );
            return Err("failed to tune scan start frequency");
        }

        // Wait for the controller to confirm tuning to `start_freq` before entering scan mode.
        // Failing closed on timeout or rejection prevents a late EV_TUNE_STATUS(upper_band_khz)
        // from being recorded as a discovered station.
        {
            let guard = self.core.state.lock().unwrap();
            let (mut s, _) = self
                .core
                .event_cond
                .wait_timeout_while(
                    guard,
                    Duration::from_millis(self.core.scan_tune_timeout_ms),
                    |st| {
                        st.enabled
                            && st.scan_start_tune_freq_khz.is_some()
                            && !st.scan_start_tune_failed
                    },
                )
                .unwrap();

            if !s.enabled || s.scan_start_tune_freq_khz.is_some() || s.scan_start_tune_failed {
                s.tune_pending = false;
                s.tune_started_at = None;
                s.reset_scan();
                drop(s);
                self.core.apply_mute(false);
                log_msg!(
                    self.core.log,
                    "error",
                    "scan start tune to {start_freq} kHz timed out or was rejected"
                );
                return Err("failed to tune scan start frequency");
            }

            s.tune_pending = false;
            s.tune_started_at = None;
            s.awaiting_search_status = s.search_status_seen;
            s.scan_activity = Some(Instant::now());
            s.scan_active = true;
        }

        let req = protocol::HciFmSearchStationReq {
            srch_mode: protocol::HCI_SEARCH_MODE_SCAN,
            scan_time: 0,
            srch_dir: protocol::HCI_SEARCH_DIR_UP,
        };

        if self
            .core
            .send_cmd_raw(protocol::HCI_OP_SEARCH_STATIONS, &req.to_bytes())
            .is_err()
        {
            self.core.state.lock().unwrap().reset_scan();
            self.core.apply_mute(false);
            log_msg!(self.core.log, "error", "failed to start scan");
            return Err("failed to start scan");
        }

        Ok(())
    }

    fn cancel_search(&self) -> BackendResult {
        {
            let mut s = self.core.state.lock().unwrap();

            if !s.enabled || (!s.seek_active && !s.scan_active) {
                return Ok(());
            }

            let was_scan = s.scan_active;
            let end_seen = !was_scan && s.seek_complete_received;
            s.cancel = Some(if was_scan {
                state::CancelDrain::for_scan()
            } else if end_seen {
                state::CancelDrain::for_late_seek_tune()
            } else {
                state::CancelDrain::for_seek(false)
            });

            s.reset_seek();
            s.reset_scan();
        }

        let result = self.core.send_cmd_sync_ok(
            protocol::HCI_OP_CANCEL_SEARCH,
            &[],
            "failed to cancel search",
            CMD_TIMEOUT_MS,
        );
        self.core.apply_mute(false);
        result
    }

    fn start_spectrum(&self) -> BackendResult {
        let (saved_freq_khz, saved_spacing_khz, lower_khz, upper_khz) = {
            let mut s = self.core.state.lock().unwrap();

            if !s.enabled || s.is_busy() {
                log_msg!(
                    self.core.log,
                    "spectrum",
                    "rejected: enabled={} scan={} seek={} spectrum={}",
                    i32::from(s.enabled),
                    i32::from(s.scan_active),
                    i32::from(s.seek_active),
                    i32::from(s.spectrum_active)
                );
                return Err("FM receiver busy or not enabled");
            }

            s.spectrum_active = true;
            s.spectrum_cancel = false;
            s.spectrum_tune_target_khz = None;
            s.spectrum_tune_failed = false;
            s.metric_pending = false;
            s.metric_started_at = None;
            (
                s.confirmed_frequency_khz,
                s.spacing_khz,
                s.lower_band_khz as u32,
                s.upper_band_khz as u32,
            )
        };

        if let Some(prev) = self.core.spectrum_thread.lock().unwrap().take() {
            let _ = prev.join();
        }

        let core = Arc::clone(&self.core);
        let spawned = thread::Builder::new()
            .name("fm-hci-spec".into())
            .spawn(move || {
                core.spectrum_worker(saved_freq_khz, saved_spacing_khz, lower_khz, upper_khz)
            });

        match spawned {
            Ok(handle) => {
                *self.core.spectrum_thread.lock().unwrap() = Some(handle);
                Ok(())
            }
            Err(err) => {
                log_msg!(self.core.log, "spectrum", "thread spawn failed: {err}");
                let mut s = self.core.state.lock().unwrap();
                s.spectrum_active = false;
                s.spectrum_cancel = false;
                Err("failed to spawn spectrum thread")
            }
        }
    }

    fn cancel_spectrum(&self) -> BackendResult {
        self.core.stop_spectrum_thread();
        Ok(())
    }

    fn set_power_mode(&self, low_power: bool) -> BackendResult {
        let (is_enabled, af) = {
            let mut s = self.core.state.lock().unwrap();
            s.low_power = low_power;
            (s.enabled, s.auto_af)
        };

        if !is_enabled {
            return Ok(());
        }

        self.core.apply_rds_config(low_power, af)
    }

    fn set_stereo(&self, mode: StereoMode) -> BackendResult {
        let is_enabled = {
            let mut s = self.core.state.lock().unwrap();
            s.stereo_requested = mode;
            s.enabled
        };

        if !is_enabled {
            return Ok(());
        }

        // Helium HCI encodes 0 = stereo, 1 = mono.
        let req = protocol::HciFmStereoModeReq {
            stereo_mode: u8::from(mode == StereoMode::Mono),
            sig_blend: u8::from(mode != StereoMode::PreferStereo),
            intf_blend: 0,
            most_switch: 0,
        };

        self.core.send_cmd_sync_ok(
            protocol::HCI_OP_SET_STEREO_MODE,
            &req.to_bytes(),
            "failed to set stereo mode",
            CMD_TIMEOUT_MS,
        )
    }

    fn set_antenna(&self, antenna: i32) -> BackendResult {
        let is_enabled = {
            let mut s = self.core.state.lock().unwrap();
            s.antenna = antenna;
            s.enabled
        };

        if !is_enabled {
            return Ok(());
        }

        self.core.send_cmd_sync_ok(
            protocol::HCI_OP_SET_ANTENNA,
            &[antenna as u8],
            "failed to set antenna",
            CMD_TIMEOUT_MS,
        )
    }

    fn set_region(&self, region: StartupRegion) -> BackendResult {
        let is_enabled = {
            let mut s = self.core.state.lock().unwrap();
            s.apply_region_profile(region);
            s.enabled
        };

        if !is_enabled {
            return Ok(());
        }

        self.core.apply_recv_conf()
    }

    fn set_spacing(&self, spacing_khz: i32) -> BackendResult {
        let is_enabled = {
            let mut s = self.core.state.lock().unwrap();
            s.spacing_khz = spacing_khz;
            s.enabled
        };

        if !is_enabled {
            return Ok(());
        }

        self.core.apply_recv_conf()
    }

    fn set_auto_af(&self, enabled: bool) -> BackendResult {
        let (is_enabled, lp) = {
            let mut s = self.core.state.lock().unwrap();
            s.auto_af = enabled;
            (s.enabled, s.low_power)
        };

        if !is_enabled {
            return Ok(());
        }

        self.core.apply_rds_config(lp, enabled)
    }

    fn set_soft_mute(&self, enabled: bool) -> BackendResult {
        let (is_enabled, scan_muted) = {
            let mut s = self.core.state.lock().unwrap();
            s.soft_mute = enabled;
            (s.enabled, s.scan_muted)
        };

        if !is_enabled {
            return Ok(());
        }

        let req = protocol::HciFmMuteModeReq {
            hard_mute: if scan_muted { 3 } else { 0 },
            soft_mute: u8::from(enabled),
        };

        self.core.send_cmd_sync_ok(
            protocol::HCI_OP_SET_MUTE_MODE,
            &req.to_bytes(),
            "failed to set soft mute",
            CMD_TIMEOUT_MS,
        )
    }

    fn set_notch_filter(&self, mode: i32) -> BackendResult {
        let is_enabled = {
            let mut s = self.core.state.lock().unwrap();
            s.notch_filter_mode = mode;
            s.enabled
        };

        if !is_enabled {
            return Ok(());
        }

        let Some((status, _)) = self.core.send_cmd_sync(
            protocol::HCI_OP_SET_NOTCH_FILTER,
            &mode.to_le_bytes(),
            CMD_TIMEOUT_MS,
        ) else {
            log_msg!(self.core.log, "error", "failed to set notch filter");
            return Err("failed to set notch filter");
        };

        if status != protocol::FM_HC_STATUS_SUCCESS {
            log_msg!(
                self.core.log,
                "setup",
                "notch_filter={mode} controller status={status}"
            );
        }

        Ok(())
    }

    fn set_signal_threshold(&self, threshold: SignalThreshold) -> BackendResult {
        let is_enabled = {
            let mut s = self.core.state.lock().unwrap();
            s.signal_threshold = threshold;
            s.enabled
        };

        if !is_enabled {
            return Ok(());
        }

        self.core.apply_signal_threshold()
    }

    fn set_slimbus(&self, enabled: bool) -> BackendResult {
        log_msg!(self.core.log, "setup", "set slimbus={}", i32::from(enabled));
        let value = u8::from(enabled);

        match self
            .core
            .send_cmd_sync(protocol::HCI_OP_ENABLE_SLIMBUS, &[value], CMD_TIMEOUT_MS)
        {
            Some((protocol::FM_HC_STATUS_SUCCESS, _)) => {
                self.core.state.lock().unwrap().slimbus_enabled = enabled;
                Ok(())
            }
            Some((status, _)) => {
                log_msg!(
                    self.core.log,
                    "setup",
                    "slimbus={} failed status={status}",
                    i32::from(enabled)
                );
                Err("failed to set slimbus")
            }
            None => {
                log_msg!(
                    self.core.log,
                    "setup",
                    "slimbus={} failed status=255",
                    i32::from(enabled)
                );
                Err("failed to set slimbus")
            }
        }
    }

    fn request_signal_metric(&self) -> bool {
        let mut reconcile_khz: Option<i32> = None;

        {
            let mut s = self.core.state.lock().unwrap();
            let now = Instant::now();

            if s.clear_expired_tune_pending(now, self.core.tune_pending_timeout_ms) {
                log_msg!(
                    self.core.log,
                    "event",
                    "previous tune confirmation timed out after {} ms; resuming polling",
                    self.core.tune_pending_timeout_ms
                );
                let confirmed = s.confirmed_frequency_khz;

                if confirmed > 0 && !s.is_busy() && s.published_frequency_khz != Some(confirmed) {
                    s.published_frequency_khz = Some(confirmed);
                    s.reset_rds();
                    reconcile_khz = Some(confirmed as i32);
                }
            }

            // Bound inactivity, not total scan time. Never publish a timed-out partial list.
            if s.scan_activity.is_some_and(|start| {
                let limit = if s.awaiting_search_status {
                    self.core.scan_tune_timeout_ms
                } else {
                    60_000
                };

                now.saturating_duration_since(start) >= Duration::from_millis(limit)
            }) {
                s.reset_scan();
                s.cancel = Some(state::CancelDrain::for_scan());
                drop(s);
                let _ = self.core.send_cmd_raw(protocol::HCI_OP_CANCEL_SEARCH, &[]);
                self.core.apply_mute(false);
                self.core.sink.send_native_event("search_failed");
                return false;
            }

            let end_seen = s.seek_complete_received;

            if s.clear_expired_seek(now, self.core.seek_timeout_ms) {
                s.cancel = Some(if end_seen {
                    state::CancelDrain::for_late_seek_tune()
                } else {
                    state::CancelDrain::for_seek(false)
                });
                drop(s);

                if !end_seen {
                    let _ = self.core.send_cmd_raw(protocol::HCI_OP_CANCEL_SEARCH, &[]);
                }

                self.core.sink.send_native_event("seek_done");
                s = self.core.state.lock().unwrap();
                log_msg!(
                    self.core.log,
                    "search",
                    "seek timed out after {} ms without completion; resuming RDS and polling",
                    self.core.seek_timeout_ms
                );
            }

            let busy = !s.enabled || s.disable_pending || s.tune_pending || s.is_busy();

            if busy {
                return false;
            }

            if s.metric_pending {
                let elapsed_ms = s.metric_started_at.map_or(0, |started| {
                    now.saturating_duration_since(started).as_millis() as u64
                });

                if elapsed_ms < METRIC_TIMEOUT_MS {
                    return false;
                }

                log_msg!(
                    self.core.log,
                    "metric",
                    "previous station param request timed out after {elapsed_ms} ms"
                );
            }

            s.metric_pending = true;
            s.metric_started_at = Some(now);
        }

        if let Some(freq) = reconcile_khz {
            let mut patch = RadioStatePatch::station_metadata_reset();
            patch.frequency_khz = Some(freq);
            self.core.sink.send_radio_state_patch(&patch);
        }

        if self
            .core
            .send_cmd_raw(protocol::HCI_OP_GET_STATION_PARAM, &[])
            .is_err()
        {
            self.core.state.lock().unwrap().metric_pending = false;
            return false;
        }

        true
    }

    fn shutdown(&self) {
        let _ = self.shutdown_with_timeout(SHUTDOWN_TIMEOUT_MS);
    }
}
