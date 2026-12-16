//! Qualcomm FM backend talking directly to `libfm-hci.so` via the Helium HCI protocol.
//!
//! Uses controller-processed RDS events for PS (with TP/TA/MS), RT, AF, ECC, and RT+,
//! plus `blockStatus`-validated raw `HCI_EV_RDS_RX_DATA` groups for 4A (Clock-Time)
//! and 10A (PTYN).

pub mod events;
pub mod ffi;
pub mod protocol;

#[cfg(test)]
mod tests;

use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use crate::backend::hci_qcom::ffi::{FmHciTransport, HciEventHandler, RealFmHciTransport};
use crate::backend::{Backend, BackendKind, BackendResult};
use crate::log::Logger;
use crate::log_msg;
use crate::protocol::state::EventSink;
use crate::radio::config::{SignalThreshold, StartupConfig, StartupRegion};
use crate::radio::region::{FM_EMPHASIS_50_US, FM_RDS_STANDARD_RDS, get_region_profile};
use crate::radio::scan::ScanResultCollector;
use crate::rds::parser::RdsPtynAssembler;
use crate::rds::rt_plus::RtPlusContext;

const HCI_LOG: Logger = Logger::new("hci");

const CMD_TIMEOUT_MS: u64 = 2000;
const ENABLE_TIMEOUT_MS: u64 = 3000;
const SHUTDOWN_TIMEOUT_MS: u64 = 2000;
const CLOSE_TIMEOUT_MS: u64 = 500;
const METRIC_TIMEOUT_MS: u64 = 5000;
const SEEK_TIMEOUT_MS: u64 = 15_000;

#[derive(Default)]
pub(crate) struct PendingCmd {
    pub(crate) active: bool,
    pub(crate) opcode: u16,
    pub(crate) completed: bool,
    pub(crate) status: u8,
    pub(crate) payload: Vec<u8>,
}

pub(crate) struct HciState {
    pub(crate) initialized: bool,
    pub(crate) enabled: bool,
    pub(crate) disable_pending: bool,
    pub(crate) receiver_cleanup_needed: bool,
    pub(crate) close_done: bool,
    pub(crate) slimbus_enabled: bool,

    pub(crate) low_power: bool,
    pub(crate) stereo_requested: bool,
    pub(crate) auto_af: bool,
    pub(crate) soft_mute: bool,
    pub(crate) antenna: i32,
    pub(crate) notch_filter_mode: i32,
    pub(crate) signal_threshold: SignalThreshold,

    pub(crate) region: StartupRegion,
    pub(crate) lower_band_khz: i32,
    pub(crate) upper_band_khz: i32,
    pub(crate) spacing_khz: i32,
    pub(crate) emphasis: i32,
    pub(crate) rds_standard: i32,

    pub(crate) confirmed_frequency_khz: u32,
    pub(crate) current_frequency_khz: u32,
    pub(crate) tune_pending: bool,
    pub(crate) tune_started_at: Option<Instant>,
    pub(crate) scan_start_tune_freq_khz: Option<i32>,
    pub(crate) scan_start_tune_failed: bool,
    pub(crate) seek_active: bool,
    pub(crate) seek_started_at: Option<Instant>,
    pub(crate) seek_complete_received: bool,
    pub(crate) seek_tune_received: bool,
    pub(crate) scan_active: bool,
    pub(crate) scan_muted: bool,
    pub(crate) last_scan_frequency_khz: i32,
    pub(crate) scan_result: ScanResultCollector,

    pub(crate) metric_pending: bool,
    pub(crate) metric_started_at: Option<Instant>,

    pub(crate) pending_cmd: PendingCmd,

    pub(crate) rt_plus: RtPlusContext,
    pub(crate) ptyn_assembler: RdsPtynAssembler,
    pub(crate) last_ct: String,
    pub(crate) last_rt_plus: Option<[u8; 15]>,
    pub(crate) last_ecc: Option<[u8; 12]>,
    pub(crate) last_tp: Option<bool>,
    pub(crate) last_ta: Option<bool>,
    pub(crate) last_ms: Option<bool>,
}

impl HciState {
    fn new(log: Logger) -> Self {
        Self {
            initialized: false,
            enabled: false,
            disable_pending: false,
            receiver_cleanup_needed: false,
            close_done: false,
            slimbus_enabled: false,
            low_power: false,
            stereo_requested: true,
            auto_af: false,
            soft_mute: true,
            antenna: 0,
            notch_filter_mode: 0,
            signal_threshold: SignalThreshold::Weak,
            region: StartupRegion::Europe,
            lower_band_khz: 87_500,
            upper_band_khz: 108_000,
            spacing_khz: 100,
            emphasis: FM_EMPHASIS_50_US,
            rds_standard: FM_RDS_STANDARD_RDS,
            confirmed_frequency_khz: 87_500,
            current_frequency_khz: 87_500,
            tune_pending: false,
            tune_started_at: None,
            scan_start_tune_freq_khz: None,
            scan_start_tune_failed: false,
            seek_active: false,
            seek_started_at: None,
            seek_complete_received: false,
            seek_tune_received: false,
            scan_active: false,
            scan_muted: false,
            last_scan_frequency_khz: 0,
            scan_result: ScanResultCollector::new(),
            metric_pending: false,
            metric_started_at: None,
            pending_cmd: PendingCmd::default(),
            rt_plus: RtPlusContext::new(log),
            ptyn_assembler: RdsPtynAssembler::new(),
            last_ct: String::new(),
            last_rt_plus: None,
            last_ecc: None,
            last_tp: None,
            last_ta: None,
            last_ms: None,
        }
    }

    pub(crate) fn apply_region_profile(&mut self, region: StartupRegion) {
        let profile = get_region_profile(region);
        self.region = region;
        self.lower_band_khz = profile.lower_frequency_khz as i32;
        self.upper_band_khz = profile.upper_frequency_khz as i32;
        self.emphasis = profile.emphasis;
        self.rds_standard = profile.rds_standard;
    }

    pub(crate) fn reset_seek(&mut self) {
        self.seek_active = false;
        self.seek_started_at = None;
        self.seek_complete_received = false;
        self.seek_tune_received = false;
    }

    pub(crate) fn reset_scan(&mut self) {
        self.scan_active = false;
        self.scan_start_tune_freq_khz = None;
        self.scan_start_tune_failed = false;
        self.last_scan_frequency_khz = 0;
        self.scan_result.reset();
    }

    pub(crate) fn clear_expired_tune_pending(&mut self, now: Instant, timeout_ms: u64) -> bool {
        if !self.tune_pending || self.scan_start_tune_freq_khz.is_some() {
            return false;
        }

        let expired = self.tune_started_at.is_some_and(|started| {
            now.saturating_duration_since(started).as_millis() as u64 >= timeout_ms
        });

        if expired {
            self.tune_pending = false;
            self.tune_started_at = None;
            self.current_frequency_khz = self.confirmed_frequency_khz;
        }

        expired
    }

    pub(crate) fn clear_expired_seek(&mut self, now: Instant, timeout_ms: u64) -> bool {
        if !self.seek_active {
            return false;
        }

        let expired = self.seek_started_at.is_some_and(|started| {
            now.saturating_duration_since(started).as_millis() as u64 >= timeout_ms
        });

        if expired {
            self.reset_seek();
        }

        expired
    }

    pub(crate) fn reset_rds(&mut self) {
        self.rt_plus.reset();
        self.ptyn_assembler.reset();
        self.last_ct.clear();
        self.last_rt_plus = None;
        self.last_ecc = None;
        self.last_tp = None;
        self.last_ta = None;
        self.last_ms = None;
    }

    pub(crate) fn is_rds_event_active(&self) -> bool {
        self.enabled && !self.scan_active && !self.seek_active && !self.tune_pending
    }
}

pub(crate) struct HciCore {
    pub(crate) log: Logger,
    pub(crate) transport: Arc<dyn FmHciTransport>,
    pub(crate) sink: Arc<dyn EventSink>,
    pub(crate) state: Mutex<HciState>,
    pub(crate) cmd_tx_lock: Mutex<()>,
    pub(crate) cmd_cond: Condvar,
    pub(crate) event_cond: Condvar,
    pub(crate) scan_tune_timeout_ms: u64,
    pub(crate) tune_pending_timeout_ms: u64,
    pub(crate) seek_timeout_ms: u64,
}

impl HciCore {
    fn new(transport: Arc<dyn FmHciTransport>, sink: Arc<dyn EventSink>) -> Arc<Self> {
        Self::new_with_timeouts(
            transport,
            sink,
            CMD_TIMEOUT_MS,
            CMD_TIMEOUT_MS,
            SEEK_TIMEOUT_MS,
        )
    }

    fn new_with_timeouts(
        transport: Arc<dyn FmHciTransport>,
        sink: Arc<dyn EventSink>,
        scan_tune_timeout_ms: u64,
        tune_pending_timeout_ms: u64,
        seek_timeout_ms: u64,
    ) -> Arc<Self> {
        Arc::new(Self {
            log: HCI_LOG,
            transport,
            sink,
            state: Mutex::new(HciState::new(HCI_LOG)),
            cmd_tx_lock: Mutex::new(()),
            cmd_cond: Condvar::new(),
            event_cond: Condvar::new(),
            scan_tune_timeout_ms,
            tune_pending_timeout_ms,
            seek_timeout_ms,
        })
    }

    pub(crate) fn send_cmd_raw(&self, opcode: u16, payload: &[u8]) -> Result<(), &'static str> {
        match self.transport.transmit(opcode, payload) {
            Ok(()) => Ok(()),
            Err(ret) => {
                log_msg!(
                    self.log,
                    "hci",
                    "tx failed opcode=0x{opcode:04x} len={} ret={ret}",
                    payload.len()
                );
                Err("FM HCI transmit failed")
            }
        }
    }

    fn send_cmd_sync(&self, opcode: u16, payload: &[u8], timeout_ms: u64) -> Option<(u8, Vec<u8>)> {
        let _tx_guard = self.cmd_tx_lock.lock().unwrap();

        {
            let mut s = self.state.lock().unwrap();
            s.pending_cmd = PendingCmd {
                active: true,
                opcode,
                completed: false,
                status: 0xFF,
                payload: Vec::new(),
            };
        }

        if self.send_cmd_raw(opcode, payload).is_err() {
            self.state.lock().unwrap().pending_cmd.active = false;
            return None;
        }

        let guard = self.state.lock().unwrap();
        let (mut s, _) = self
            .cmd_cond
            .wait_timeout_while(guard, Duration::from_millis(timeout_ms), |st| {
                !st.pending_cmd.completed
            })
            .unwrap();

        let done = s.pending_cmd.completed;
        let status = s.pending_cmd.status;
        let rsp = std::mem::take(&mut s.pending_cmd.payload);
        s.pending_cmd.active = false;

        if !done {
            log_msg!(
                self.log,
                "hci",
                "timeout waiting for CMD_COMPLETE opcode=0x{opcode:04x}"
            );
            return None;
        }

        Some((status, rsp))
    }

    fn send_cmd_sync_ok(
        &self,
        opcode: u16,
        payload: &[u8],
        error_message: &'static str,
        timeout_ms: u64,
    ) -> BackendResult {
        let Some((status, _)) = self.send_cmd_sync(opcode, payload, timeout_ms) else {
            log_msg!(self.log, "error", "{error_message}");
            return Err(error_message);
        };

        if status != protocol::FM_HC_STATUS_SUCCESS {
            log_msg!(
                self.log,
                "hci",
                "opcode=0x{opcode:04x} failed controller status={status}"
            );
            log_msg!(self.log, "error", "{error_message}");
            return Err(error_message);
        }

        Ok(())
    }

    fn apply_recv_conf(&self) -> BackendResult {
        let conf = {
            let s = self.state.lock().unwrap();
            protocol::HciFmRecvConfReq {
                emphasis: s.emphasis as u8,
                ch_spacing: protocol::map_spacing_to_hci(s.spacing_khz),
                rds_std: s.rds_standard as u8,
                hlsi: 0,
                band_low_limit: s.lower_band_khz,
                band_high_limit: s.upper_band_khz,
            }
        };

        log_msg!(
            self.log,
            "setup",
            "set recv_conf band={}..{} spacing={} emphasis={} rds_std={}",
            conf.band_low_limit,
            conf.band_high_limit,
            conf.ch_spacing,
            conf.emphasis,
            conf.rds_std
        );

        self.send_cmd_sync_ok(
            protocol::HCI_OP_SET_RECV_CONF,
            &conf.to_bytes(),
            "failed to apply receiver configuration",
            CMD_TIMEOUT_MS,
        )
    }

    fn apply_rds_config(&self, low_power: bool, auto_af: bool) -> BackendResult {
        let event_mask = if low_power {
            0x00
        } else {
            protocol::HCI_EVENT_MASK_NORMAL
        };

        self.send_cmd_sync_ok(
            protocol::HCI_OP_SET_EVENT_MASK,
            &[event_mask],
            "failed to set HCI event mask",
            CMD_TIMEOUT_MS,
        )?;

        let raw_req = protocol::HciFmRdsGrpReq {
            rds_grp_enable_mask: if low_power {
                0
            } else {
                protocol::HCI_RAW_RDS_GROUP_MASK_DEFAULT as i32
            },
            rds_buf_size: 1,
            en_rds_change_filter: 0,
        };

        self.send_cmd_sync_ok(
            protocol::HCI_OP_SET_RDS_GRP_MASK,
            &raw_req.to_bytes(),
            "failed to set raw RDS group mask",
            CMD_TIMEOUT_MS,
        )?;

        let mut proc_mask = if auto_af {
            protocol::HCI_RDS_PROC_AF_JUMP_BIT
        } else {
            0
        };

        if !low_power {
            proc_mask |= protocol::HCI_RDS_PROC_NORMAL_MASK;
        }

        self.send_cmd_sync_ok(
            protocol::HCI_OP_SET_RDS_GRP_PROC,
            &proc_mask.to_le_bytes(),
            "failed to set RDS group processing",
            CMD_TIMEOUT_MS,
        )
    }

    fn apply_signal_threshold(&self) -> BackendResult {
        let threshold = self.state.lock().unwrap().signal_threshold;
        let preset = threshold.preset();

        log_msg!(
            self.log,
            "search",
            "set signal_threshold={} qcom_level={} sinr_db={}",
            threshold.as_str(),
            preset.qcom_signal_level,
            preset.sinr_threshold_db
        );

        let sig_level = preset.qcom_signal_level as u8;
        self.send_cmd_sync_ok(
            protocol::HCI_OP_SET_SIGNAL_THRESHOLD,
            &[sig_level],
            "failed to set signal threshold",
            CMD_TIMEOUT_MS,
        )?;

        // Best-effort read-modify-write of channel detection SINR threshold.
        let current_det = self
            .send_cmd_sync(protocol::HCI_OP_GET_CH_DET_THRESHOLD, &[], CMD_TIMEOUT_MS)
            .filter(|(status, _)| *status == protocol::FM_HC_STATUS_SUCCESS)
            .and_then(|(_, rsp)| protocol::HciFmChDetThreshold::from_bytes(&rsp));

        if let Some(mut det) = current_det {
            det.sinr = preset.sinr_threshold_db as i8;
            let _ = self.send_cmd_sync(
                protocol::HCI_OP_SET_CH_DET_THRESHOLD,
                &det.to_bytes(),
                CMD_TIMEOUT_MS,
            );
        }

        Ok(())
    }

    pub(crate) fn set_scan_mute(&self, muted: bool) {
        let soft_mute = {
            let mut s = self.state.lock().unwrap();

            if muted {
                s.scan_muted = true;
            } else if !s.scan_muted {
                return;
            } else {
                s.scan_muted = false;
            }

            if !s.enabled {
                return;
            }

            s.soft_mute
        };

        let req = protocol::HciFmMuteModeReq {
            hard_mute: if muted { 3 } else { 0 },
            soft_mute: u8::from(soft_mute),
        };
        let _ = self.send_cmd_raw(protocol::HCI_OP_SET_MUTE_MODE, &req.to_bytes());
    }
}

pub struct HciQcomBackend {
    pub(crate) core: Arc<HciCore>,
}

impl HciQcomBackend {
    pub fn new(sink: Arc<dyn EventSink>) -> Self {
        Self::with_transport(Arc::new(RealFmHciTransport::new()), sink)
    }

    pub fn with_transport(transport: Arc<dyn FmHciTransport>, sink: Arc<dyn EventSink>) -> Self {
        Self {
            core: HciCore::new(transport, sink),
        }
    }

    #[cfg(test)]
    pub(crate) fn with_transport_and_timeouts(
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

    pub fn shutdown_with_timeout(&self, timeout_ms: u64) -> BackendResult {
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
            s.confirmed_frequency_khz = config.frequency_khz;
            s.current_frequency_khz = config.frequency_khz;
            s.disable_pending = false;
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
            "startup freq={} region={} spacing={} stereo={} soft_mute={} antenna={} af={}",
            config.frequency_khz,
            config.region.as_str(),
            config.spacing_khz,
            i32::from(config.stereo),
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
        {
            let mut s = self.core.state.lock().unwrap();

            if !s.enabled {
                log_msg!(self.core.log, "error", "FM receiver is not enabled");
                return Err("FM receiver is not enabled");
            }

            s.current_frequency_khz = frequency_khz;
            s.tune_pending = true;
            s.tune_started_at = Some(Instant::now());
            s.scan_start_tune_freq_khz = None;
            s.scan_start_tune_failed = false;
            s.reset_rds();
        }

        let freq_param = (frequency_khz as i32).to_le_bytes();

        if self
            .core
            .send_cmd_raw(protocol::HCI_OP_TUNE_STATION, &freq_param)
            .is_err()
        {
            let mut s = self.core.state.lock().unwrap();
            s.tune_pending = false;
            s.tune_started_at = None;
            s.current_frequency_khz = s.confirmed_frequency_khz;
            log_msg!(self.core.log, "error", "failed to transmit tune command");
            return Err("failed to transmit tune command");
        }

        Ok(())
    }

    fn jump(&self, direction: i32) -> BackendResult<u32> {
        let target = {
            let s = self.core.state.lock().unwrap();

            if !s.enabled {
                log_msg!(self.core.log, "error", "FM receiver is not enabled");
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
        {
            let mut s = self.core.state.lock().unwrap();

            if !s.enabled {
                log_msg!(self.core.log, "error", "FM receiver is not enabled");
                return Err("FM receiver is not enabled");
            }

            s.tune_pending = false;
            s.tune_started_at = None;
            s.seek_active = true;
            s.seek_started_at = Some(Instant::now());
            s.seek_complete_received = false;
            s.seek_tune_received = false;
            s.reset_scan();
            s.reset_rds();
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
        let start_freq = {
            let mut s = self.core.state.lock().unwrap();

            if !s.enabled {
                log_msg!(self.core.log, "error", "FM receiver is not enabled");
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

        self.core.set_scan_mute(true);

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
            self.core.set_scan_mute(false);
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
                self.core.set_scan_mute(false);
                log_msg!(
                    self.core.log,
                    "error",
                    "scan start tune to {start_freq} kHz timed out or was rejected"
                );
                return Err("failed to tune scan start frequency");
            }

            s.tune_pending = false;
            s.tune_started_at = None;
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
            self.core.set_scan_mute(false);
            log_msg!(self.core.log, "error", "failed to start scan");
            return Err("failed to start scan");
        }

        Ok(())
    }

    fn cancel_search(&self) -> BackendResult {
        {
            let mut s = self.core.state.lock().unwrap();

            if !s.enabled {
                return Ok(());
            }

            s.reset_seek();
            s.reset_scan();
        }

        let result = self.core.send_cmd_sync_ok(
            protocol::HCI_OP_CANCEL_SEARCH,
            &[],
            "failed to cancel search",
            CMD_TIMEOUT_MS,
        );
        self.core.set_scan_mute(false);
        result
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

    fn set_stereo(&self, enabled: bool) -> BackendResult {
        let is_enabled = {
            let mut s = self.core.state.lock().unwrap();
            s.stereo_requested = enabled;
            s.enabled
        };

        if !is_enabled {
            return Ok(());
        }

        // Helium HCI encodes 0 = stereo, 1 = mono.
        let req = protocol::HciFmStereoModeReq {
            stereo_mode: if enabled { 0 } else { 1 },
            sig_blend: 1,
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
            }

            if s.clear_expired_seek(now, self.core.seek_timeout_ms) {
                log_msg!(
                    self.core.log,
                    "search",
                    "seek timed out after {} ms without completion; resuming RDS and polling",
                    self.core.seek_timeout_ms
                );
            }

            let busy =
                !s.enabled || s.disable_pending || s.tune_pending || s.seek_active || s.scan_active;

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
