//! Shared runtime state and core synchronization primitives for the FM HCI backend.

use std::sync::atomic::AtomicU64;
use std::sync::{Arc, Condvar, Mutex};
use std::thread::JoinHandle;
use std::time::Instant;

use crate::backend::hci_qcom::ffi::FmHciTransport;
use crate::backend::qcom_controls::{PiDecision, SameFreqPiGuard};
use crate::log::Logger;
use crate::protocol::state::{EventSink, RadioStatePatch};
use crate::radio::config::{SignalThreshold, StartupRegion, StereoMode};
use crate::radio::region::{FM_EMPHASIS_50_US, FM_RDS_STANDARD_RDS, get_region_profile};
use crate::radio::scan::ScanResultCollector;
use crate::rds::parser::RdsPtynAssembler;
use crate::rds::rt_plus::RtPlusContext;

pub(super) const HCI_LOG: Logger = Logger::new("hci");

pub(super) const CMD_TIMEOUT_MS: u64 = 2000;
pub(super) const ENABLE_TIMEOUT_MS: u64 = 3000;
pub(super) const SHUTDOWN_TIMEOUT_MS: u64 = 2000;
pub(super) const CLOSE_TIMEOUT_MS: u64 = 500;
pub(super) const METRIC_TIMEOUT_MS: u64 = 5000;
pub(super) const SEEK_TIMEOUT_MS: u64 = 15_000;

/// In-flight synchronous HCI command waiting for `HCI_EV_CMD_COMPLETE` (or error `CMD_STATUS`).
#[derive(Default)]
pub(super) struct PendingCmd {
    pub(super) active: bool,
    pub(super) opcode: u16,
    pub(super) completed: bool,
    pub(super) status: u8,
    pub(super) payload: Vec<u8>,
}

/// Classification of the in-flight cancellation or timeout tail being drained.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum CancelKind {
    /// Scan cancellation: drain `SEARCH_COMPLETE` plus the observed `02`/`04` restore pair.
    Scan,

    /// Seek cancellation: drain `SEARCH_COMPLETE` plus the `02` restore tune
    /// (Helium does not reliably emit a follow-up `04` on strong restored stations).
    Seek,

    /// Seek timed out after `SEARCH_COMPLETE` already arrived (no `CANCEL_SEARCH` sent);
    /// absorb at most one stray `TUNE_STATUS` within a short bounded window.
    LateSeekTune,
}

/// Cancellation ACK only confirms the command. On Helium an end and a
/// restore tune can follow it.
pub(super) struct CancelDrain {
    pub kind: CancelKind,
    pub started: Instant,
    pub terminal: bool,
    pub restore_khz: Option<i32>,
}

impl CancelDrain {
    pub fn for_scan() -> Self {
        Self {
            kind: CancelKind::Scan,
            started: Instant::now(),
            terminal: false,
            restore_khz: None,
        }
    }

    pub fn for_seek(terminal: bool) -> Self {
        Self {
            kind: CancelKind::Seek,
            started: Instant::now(),
            terminal,
            restore_khz: None,
        }
    }

    pub fn for_late_seek_tune() -> Self {
        Self {
            kind: CancelKind::LateSeekTune,
            started: Instant::now(),
            terminal: true,
            restore_khz: None,
        }
    }

    pub fn timeout_ms(&self, scan_tune_timeout_ms: u64) -> u64 {
        match self.kind {
            CancelKind::Scan | CancelKind::Seek => scan_tune_timeout_ms,
            CancelKind::LateSeekTune => scan_tune_timeout_ms.min(500),
        }
    }
}

/// Mutable state shared between the command thread, `libfm-hci.so` RX callback thread,
/// and the spectrum sweep worker; protected by [`HciCore::state`].
pub(super) struct HciState {
    pub(super) initialized: bool,
    pub(super) enabled: bool,
    pub(super) disable_pending: bool,
    pub(super) receiver_cleanup_needed: bool,
    pub(super) close_done: bool,
    pub(super) slimbus_enabled: bool,

    pub(super) low_power: bool,
    pub(super) stereo_requested: StereoMode,
    pub(super) auto_af: bool,
    pub(super) soft_mute: bool,
    pub(super) antenna: i32,
    pub(super) notch_filter_mode: i32,
    pub(super) signal_threshold: SignalThreshold,

    pub(super) region: StartupRegion,
    pub(super) lower_band_khz: i32,
    pub(super) upper_band_khz: i32,
    pub(super) spacing_khz: i32,
    pub(super) emphasis: i32,
    pub(super) rds_standard: i32,

    // Internal scan/spectrum confirmations need not describe the UI station.
    pub(super) published_frequency_khz: Option<u32>,
    pub(super) confirmed_frequency_khz: u32,
    pub(super) current_frequency_khz: u32,
    pub(super) tune_pending: bool,
    pub(super) tune_started_at: Option<Instant>,
    pub(super) scan_start_tune_freq_khz: Option<i32>,
    pub(super) scan_start_tune_failed: bool,

    // Learned controller capability: once a transport emits CMD_STATUS for
    // SEARCH_STATIONS, preserve that knowledge across enable/disable cycles
    // on the same controller so post-enable searches stay protected.
    pub(super) search_status_seen: bool,

    // Per-operation pre-ACK gate; valid only while `seek_active || scan_active`.
    pub(super) awaiting_search_status: bool,
    pub(super) cancel: Option<CancelDrain>,
    pub(super) scan_activity: Option<Instant>,
    pub(super) seek_active: bool,
    pub(super) seek_started_at: Option<Instant>,
    pub(super) seek_complete_received: bool,
    pub(super) seek_tune_received: bool,
    pub(super) scan_active: bool,
    pub(super) scan_muted: bool,
    pub(super) last_scan_frequency_khz: i32,
    pub(super) scan_result: ScanResultCollector,

    pub(super) spectrum_active: bool,
    pub(super) spectrum_cancel: bool,
    pub(super) spectrum_tune_target_khz: Option<i32>,
    pub(super) spectrum_tune_failed: bool,
    pub(super) spectrum_tune_rssi: Option<i32>,
    pub(super) spectrum_tune_sinr: Option<i32>,

    pub(super) metric_pending: bool,
    pub(super) metric_started_at: Option<Instant>,

    pub(super) pending_cmd: PendingCmd,

    pub(super) rt_plus: RtPlusContext,
    pub(super) ptyn_assembler: RdsPtynAssembler,
    pub(super) last_ct: String,
    pub(super) last_rt_plus: Option<[u8; 15]>,
    pub(super) last_ecc: Option<[u8; 12]>,
    pub(super) sync_lost: Option<Instant>,
    pub(super) pi_guard: SameFreqPiGuard,
    pub(super) last_tp: Option<bool>,
    pub(super) last_ta: Option<bool>,
    pub(super) last_ms: Option<bool>,
}

impl HciState {
    pub(super) fn new(log: Logger) -> Self {
        Self {
            initialized: false,
            enabled: false,
            disable_pending: false,
            receiver_cleanup_needed: false,
            close_done: false,
            slimbus_enabled: false,
            low_power: false,
            stereo_requested: StereoMode::Auto,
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
            published_frequency_khz: None,
            confirmed_frequency_khz: 87_500,
            current_frequency_khz: 87_500,
            tune_pending: false,
            tune_started_at: None,
            scan_start_tune_freq_khz: None,
            scan_start_tune_failed: false,
            search_status_seen: false,
            awaiting_search_status: false,
            cancel: None,
            scan_activity: None,
            seek_active: false,
            seek_started_at: None,
            seek_complete_received: false,
            seek_tune_received: false,
            scan_active: false,
            scan_muted: false,
            last_scan_frequency_khz: 0,
            scan_result: ScanResultCollector::new(),
            spectrum_active: false,
            spectrum_cancel: false,
            spectrum_tune_target_khz: None,
            spectrum_tune_failed: false,
            spectrum_tune_rssi: None,
            spectrum_tune_sinr: None,
            metric_pending: false,
            metric_started_at: None,
            pending_cmd: PendingCmd::default(),
            rt_plus: RtPlusContext::new(log),
            ptyn_assembler: RdsPtynAssembler::new(),
            last_ct: String::new(),
            last_rt_plus: None,
            last_ecc: None,
            sync_lost: None,
            pi_guard: SameFreqPiGuard::new(),
            last_tp: None,
            last_ta: None,
            last_ms: None,
        }
    }

    pub(super) fn apply_region_profile(&mut self, region: StartupRegion) {
        let profile = get_region_profile(region);
        self.region = region;
        self.lower_band_khz = profile.lower_frequency_khz as i32;
        self.upper_band_khz = profile.upper_frequency_khz as i32;
        self.emphasis = profile.emphasis;
        self.rds_standard = profile.rds_standard;
    }

    pub(super) fn reset_seek(&mut self) {
        self.seek_active = false;
        self.seek_started_at = None;
        self.seek_complete_received = false;
        self.seek_tune_received = false;

        if !self.scan_active {
            self.awaiting_search_status = false;
        }
    }

    pub(super) fn reset_scan(&mut self) {
        self.scan_activity = None;
        self.scan_active = false;
        self.scan_start_tune_freq_khz = None;
        self.scan_start_tune_failed = false;
        self.last_scan_frequency_khz = 0;
        self.scan_result.reset();

        if !self.seek_active {
            self.awaiting_search_status = false;
        }
    }

    pub(super) fn clear_expired_tune_pending(&mut self, now: Instant, timeout_ms: u64) -> bool {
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

    pub(super) fn clear_expired_seek(&mut self, now: Instant, timeout_ms: u64) -> bool {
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

    pub(super) fn observe_pi(&mut self, pi: u16, patch: &mut RadioStatePatch) -> PiDecision {
        let previous_trusted = self.pi_guard.trusted();
        let decision = self.pi_guard.observe(pi);

        match decision {
            PiDecision::Quarantine => {}
            PiDecision::ConfirmedChange => {
                self.reset_rds();
                self.pi_guard.set_trusted(pi);
                *patch = RadioStatePatch::station_metadata_reset();
                patch.pi = Some(format!("{pi:04X}"));
            }
            PiDecision::Accept => {
                self.sync_lost = None;

                if pi != 0 && previous_trusted != Some(pi) {
                    patch.pi = Some(format!("{pi:04X}"));
                }
            }
        }

        decision
    }

    pub(super) fn reset_rds(&mut self) {
        self.sync_lost = None;
        self.pi_guard.reset();
        self.rt_plus.reset();
        self.ptyn_assembler.reset();
        self.last_ct.clear();
        self.last_rt_plus = None;
        self.last_ecc = None;
        self.last_tp = None;
        self.last_ta = None;
        self.last_ms = None;
    }

    /// Returns `true` while a seek, full-band scan, or spectrum sweep owns the controller.
    pub(super) fn is_busy(&self) -> bool {
        self.seek_active || self.scan_active || self.spectrum_active
    }

    /// Returns `true` when incoming RDS/metric events belong to a settled tuned station.
    pub(super) fn is_rds_event_active(&self) -> bool {
        self.enabled && !self.tune_pending && !self.is_busy()
    }

    pub(super) fn update_tp(&mut self, tp: bool, patch: &mut RadioStatePatch) -> bool {
        if self.last_tp == Some(tp) {
            return false;
        }

        self.last_tp = Some(tp);
        patch.tp = Some(tp);
        true
    }
}

/// Shared `Arc`-wrapped runtime internals of [`super::HciQcomBackend`], registered as
/// the [`crate::backend::hci_qcom::ffi::HciEventHandler`] callback target for `libfm-hci.so`.
pub(super) struct HciCore {
    pub(super) log: Logger,
    pub(super) transport: Arc<dyn FmHciTransport>,
    pub(super) sink: Arc<dyn EventSink>,
    pub(super) state: Mutex<HciState>,
    /// Serializes synchronous `send_cmd_sync` callers so only one `PendingCmd` is active at a time.
    pub(super) cmd_tx_lock: Mutex<()>,
    /// Signalled on `HCI_EV_CMD_COMPLETE` / error `HCI_EV_CMD_STATUS` for `pending_cmd`.
    pub(super) cmd_cond: Condvar,
    /// Signalled on async controller transitions (scan-start tune, spectrum tune, disable, close).
    pub(super) event_cond: Condvar,
    pub(super) scan_tune_timeout_ms: u64,
    pub(super) tune_pending_timeout_ms: u64,
    pub(super) seek_timeout_ms: u64,
    pub(super) spectrum_settle_ms: AtomicU64,
    pub(super) spectrum_sample_gap_ms: AtomicU64,
    pub(super) spectrum_thread: Mutex<Option<JoinHandle<()>>>,
}

impl HciCore {
    pub(super) fn new(transport: Arc<dyn FmHciTransport>, sink: Arc<dyn EventSink>) -> Arc<Self> {
        Self::new_with_timeouts(
            transport,
            sink,
            CMD_TIMEOUT_MS,
            CMD_TIMEOUT_MS,
            SEEK_TIMEOUT_MS,
        )
    }

    pub(super) fn new_with_timeouts(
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
            spectrum_settle_ms: AtomicU64::new(0),
            spectrum_sample_gap_ms: AtomicU64::new(0),
            spectrum_thread: Mutex::new(None),
        })
    }
}
