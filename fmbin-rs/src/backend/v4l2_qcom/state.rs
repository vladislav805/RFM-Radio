//! Shared runtime state, seek/scan state machine, and environment hooks for Qualcomm V4L2 backends.

use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use crate::backend::qcom_controls::SameFreqPiGuard;
use crate::backend::v4l2_base::V4l2Handle;
use crate::backend::v4l2_qcom::bootstrap::classify_v4l2_bootstrap_mode;
use crate::backend::v4l2_qcom::protocol;
use crate::log::Logger;
use crate::protocol::state::EventSink;
use crate::radio::config::StartupRegion;
use crate::radio::deadline::monotonic_ms;
use crate::radio::region::get_region_profile;
use crate::radio::scan::ScanResultCollector;
use crate::radio::spectrum::{SPECTRUM_SAMPLE_GAP_MS, SPECTRUM_SETTLE_MS};
use crate::rds::rt_plus::RtPlusContext;
use crate::sys::android;
use crate::sys::signal::{self, ThreadHandle};
use crate::sys::v4l2::V4l2Device;

pub(super) const QCOM_LOG: Logger = Logger::new("qcv4l2");
pub(super) const RTC6226_LOG: Logger = Logger::new("rtc6226");

pub(super) const ERR_FAILED: &str = "ERR_FAILED";
pub(super) const ERR_ALREADY_ENABLED: &str = "ERR_ALREADY_ENABLED";
pub(super) const ERR_INVALID_ANTENNA: &str = "ERR_UNV_ANT";
pub(super) const ERR_CANT_SET_REGION: &str = "ERR_CNS_REG";

pub(super) const METRIC_SETTLE_MS: u64 = 750;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum V4l2ScanTerminal {
    None,
    Completed(Vec<i32>),
    Cancelled,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Status {
    Idle,
    SeekStarting,
    Seeking,
    Scanning,
    Cancelling,
}

/// Manages state and station collection for sequential V4L2 hardware scans and seeks.
///
/// Why the `SeekStarting` / `tune_pending` / `seek_tune_seen` dance exists:
///
/// In both Qualcomm Tavarua/Iris (`radio-iris`) and Richwave RTC6226
/// (`vendor_qcom_opensource_bt-kernel`, `rtc6226/radio-rtc6226-i2c.c`), a completed
/// hardware seek emits two events back-to-back: `EVT_SEEK_COMPLETE` followed by
/// `EVT_TUNE_SUCC` (the actual frequency the tuner landed on). Events are drained
/// asynchronously by `event_thread_loop()` while `VIDIOC_S_HW_FREQ_SEEK` runs on the
/// command thread.
///
/// Two real races happen without this state machine:
/// 1. Fast seek: the interrupt queues `SEEK_COMPLETE` + `TUNE_SUCC` and the event
///    thread consumes `TUNE_SUCC` *before* `VIDIOC_S_HW_FREQ_SEEK` returns to the
///    command thread. `begin_seek()` enters `SeekStarting` before the ioctl, `on_tune()`
///    records `seek_tune_seen = true`, and `start_seek()` immediately emits `seek_done`
///    once the ioctl succeeds (otherwise `seek_done` would be lost forever).
/// 2. Trailing tune: a `TUNE_SUCC` from a just-issued `setfreq` arrives right after
///    `seek()` starts; `tune_pending` swallows that stale `TUNE_SUCC` so it does not
///    falsely complete the new seek.
#[derive(Debug)]
pub struct V4l2ScanState {
    status: Status,
    pub(super) tune_pending: bool,
    pub(super) confirmed_khz: i32,
    seek_tune_seen: bool,
    pending_frequency_khz: i32,
    stations: ScanResultCollector,
}

impl Default for V4l2ScanState {
    fn default() -> Self {
        Self::new()
    }
}

impl V4l2ScanState {
    pub fn new() -> Self {
        Self {
            status: Status::Idle,
            tune_pending: false,
            confirmed_khz: 0,
            seek_tune_seen: false,
            pending_frequency_khz: 0,
            stations: ScanResultCollector::new(),
        }
    }

    pub fn on_tune_requested(&mut self) {
        if self.status == Status::Idle {
            self.tune_pending = true;
        }
    }

    pub fn tune_failed(&mut self) {
        if self.status == Status::Idle {
            self.tune_pending = false;
        }
    }

    pub fn begin_seek(&mut self) -> bool {
        if self.status != Status::Idle {
            return false;
        }

        self.status = Status::SeekStarting;
        self.seek_tune_seen = false;
        true
    }

    /// Transitions seek state after `VIDIOC_S_HW_FREQ_SEEK` succeeds.
    /// Returns `(started, already_completed_during_start)`.
    pub fn start_seek(&mut self) -> (bool, bool) {
        if self.status != Status::Idle && self.status != Status::SeekStarting {
            return (false, false);
        }

        if self.status == Status::SeekStarting && self.seek_tune_seen {
            self.reset();
            return (true, true);
        }

        self.status = Status::Seeking;
        self.seek_tune_seen = false;
        (true, false)
    }

    pub fn seek_failed(&mut self) {
        if matches!(self.status, Status::SeekStarting | Status::Seeking) {
            self.status = Status::Idle;
            self.seek_tune_seen = false;
        }
    }

    pub fn start(&mut self) -> bool {
        if self.status != Status::Idle {
            return false;
        }

        self.status = Status::Scanning;
        self.tune_pending = false;
        self.pending_frequency_khz = 0;
        self.stations.reset();
        true
    }

    pub fn start_failed(&mut self) {
        if self.status == Status::Scanning {
            self.reset();
        }
    }

    pub fn begin_cancel(&mut self) -> bool {
        if self.status != Status::Scanning {
            return false;
        }

        self.status = Status::Cancelling;
        self.pending_frequency_khz = 0;
        true
    }

    pub fn cancel_failed(&mut self) {
        if self.status == Status::Cancelling {
            self.status = Status::Scanning;
        }
    }

    /// Returns `true` when an active single seek completes on this tune event.
    pub fn on_tune(&mut self, frequency_khz: i32) -> bool {
        match self.status {
            Status::Idle => {
                self.tune_pending = false;
                false
            }
            Status::SeekStarting => {
                if self.tune_pending {
                    self.tune_pending = false;
                    return false;
                }

                self.seek_tune_seen = true;
                false
            }
            Status::Seeking => {
                if self.tune_pending {
                    self.tune_pending = false;
                    return false;
                }

                self.reset();
                true
            }
            Status::Scanning => {
                if frequency_khz > 0 {
                    self.pending_frequency_khz = frequency_khz;
                }

                false
            }
            Status::Cancelling => false,
        }
    }

    pub fn on_scan_next(&mut self, fallback_frequency_khz: i32) -> i32 {
        if self.status != Status::Scanning {
            return 0;
        }

        let frequency_khz = if self.pending_frequency_khz > 0 {
            self.pending_frequency_khz
        } else {
            fallback_frequency_khz
        };

        self.pending_frequency_khz = 0;

        if frequency_khz <= 0 {
            return 0;
        }

        self.stations.add(frequency_khz);
        frequency_khz
    }

    pub fn station_count(&self) -> usize {
        self.stations.count()
    }

    pub fn on_seek_complete(&mut self) -> V4l2ScanTerminal {
        match self.status {
            Status::SeekStarting | Status::Seeking => {
                self.tune_pending = false;
                V4l2ScanTerminal::None
            }
            Status::Cancelling => {
                self.reset();
                V4l2ScanTerminal::Cancelled
            }
            Status::Scanning => {
                let sorted = self.stations.sorted();
                self.reset();
                V4l2ScanTerminal::Completed(sorted)
            }
            Status::Idle => V4l2ScanTerminal::None,
        }
    }

    pub fn busy(&self) -> bool {
        self.status != Status::Idle
    }

    pub fn is_scan_in_progress(&self) -> bool {
        matches!(self.status, Status::Scanning | Status::Cancelling)
    }

    pub fn reset(&mut self) {
        self.confirmed_khz = 0;
        self.status = Status::Idle;
        self.tune_pending = false;
        self.seek_tune_seen = false;
        self.pending_frequency_khz = 0;
        self.stations.reset();
    }
}

/// Selects between Qualcomm `radio-iris`/`radio-tavarua` and Richwave `rtc6226` V4L2 quirks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum QcomVariant {
    Iris,
    Rtc6226,
}

/// Injectable environment hooks for host unit tests.
pub trait QcomSysOps: Send + Sync {
    fn sleep_us(&self, usec: u64);
    fn read_prop(&self, name: &str) -> String;
    fn write_prop(&self, name: &str, value: &str) -> bool;
    fn file_exists(&self, path: &str) -> bool;
    fn is_executable(&self, path: &str) -> bool;
    fn run_shell(&self, cmd: &str) -> i32;
    fn select_bootstrap_mode(&self) -> protocol::V4l2BootstrapMode {
        let svc = self.read_prop("init.svc.fm_dl");
        let has_dl = [
            "/system/bin/fm_qsoc_patches",
            "/vendor/bin/fm_qsoc_patches",
            "/system/xbin/fm_qsoc_patches",
        ]
        .iter()
        .any(|p| self.is_executable(p));
        classify_v4l2_bootstrap_mode(&svc, has_dl)
    }
    fn interrupt_event_thread(&self, handle: ThreadHandle) {
        signal::interrupt_thread(handle);
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct RealQcomSysOps;

impl QcomSysOps for RealQcomSysOps {
    fn sleep_us(&self, usec: u64) {
        thread::sleep(Duration::from_micros(usec));
    }
    fn read_prop(&self, name: &str) -> String {
        android::read_system_property(name)
    }
    fn write_prop(&self, name: &str, value: &str) -> bool {
        android::write_system_property(name, value)
    }
    fn file_exists(&self, path: &str) -> bool {
        android::file_exists(path)
    }
    fn is_executable(&self, path: &str) -> bool {
        android::is_executable_file(path)
    }
    fn run_shell(&self, cmd: &str) -> i32 {
        android::run_shell_command(cmd)
    }
}

/// Shared `Arc`-wrapped runtime internals of [`super::V4l2QcomBackend`],
/// shared between the main command thread, `event_thread_loop`, and `spectrum_worker`.
pub(super) struct QcomCore {
    pub(super) variant: QcomVariant,
    pub(super) log: Logger,
    pub(super) v4l2: V4l2Handle,
    pub(super) sink: Arc<dyn EventSink>,
    pub(super) sys: Arc<dyn QcomSysOps>,

    pub(super) enabled: AtomicBool,
    pub(super) power_on_completed: AtomicBool,
    pub(super) disabled_notified: AtomicBool,
    pub(super) thread_running: AtomicBool,
    pub(super) event_thread_running: AtomicBool,
    /// Last tuned or requested frequency in kHz, used to reject stale AF lists after retune.
    pub(super) current_frequency_khz: AtomicI32,
    /// Last trusted RDS PI code (`0` when unknown/reset), used to reject stale AF lists.
    pub(super) trusted_pi: AtomicI32,
    /// Same-frequency PI confirmation guard for Qualcomm Iris (unused on RTC6226).
    pub(super) pi_guard: Mutex<SameFreqPiGuard>,
    /// Monotonic timestamp (ms) until which signal polling pauses after a tune/jump (`METRIC_SETTLE_MS`).
    pub(super) metric_resume_at_ms: AtomicU64,
    /// Latched to `false` once `V4L2_CTRL_IRIS_SINR` fails so polling falls back to RMSSI only.
    pub(super) sinr_supported: AtomicBool,
    pub(super) extended_signal_info: AtomicBool,
    pub(super) requested_soft_mute: Mutex<Option<bool>>,
    pub(super) scan_muted: AtomicBool,
    pub(super) spectrum_active: AtomicBool,
    pub(super) spectrum_cancel: AtomicBool,
    pub(super) spectrum_settle_ms: AtomicU64,
    pub(super) spectrum_sample_gap_ms: AtomicU64,
    /// Latched after `fm_dl`/`fm_qsoc_patches` fails so subsequent opens skip the firmware wait.
    pub(super) firmware_bootstrap_failed: AtomicBool,
    pub(super) direct_v4l2_transport: AtomicBool,

    // RTC6226-specific state.
    pub(super) rtc6226_reported_stereo: AtomicI32,
    /// Latched to `true` once `VIDIOC_DQBUF` returns `ENOTTY` on RTC6226, switching to FIFO `read()`.
    pub(super) rtc6226_read_fallback: AtomicBool,

    pub(super) current_region: Mutex<StartupRegion>,
    pub(super) qsoc_poweron_cmd: Mutex<String>,
    pub(super) storage: Mutex<protocol::FmCurrentStorage>,
    pub(super) scan_state: Mutex<V4l2ScanState>,
    pub(super) sync_lost: Mutex<Option<std::time::Instant>>,
    pub(super) rt_plus: Mutex<RtPlusContext>,
    pub(super) event_thread_id: Mutex<Option<ThreadHandle>>,
    pub(super) event_thread: Mutex<Option<JoinHandle<()>>>,
    /// Incremented by `event_thread_loop` on `TAVARUA_EVT_TUNE_SUCC` during spectrum sweep.
    pub(super) spectrum_tune_seq: Mutex<u64>,
    pub(super) spectrum_tune_cond: Condvar,
    pub(super) spectrum_thread: Mutex<Option<JoinHandle<()>>>,
}

impl QcomCore {
    pub(super) fn new(
        variant: QcomVariant,
        dev: Arc<dyn V4l2Device>,
        sink: Arc<dyn EventSink>,
        sys: Arc<dyn QcomSysOps>,
    ) -> Arc<Self> {
        let log = match variant {
            QcomVariant::Iris => QCOM_LOG,
            QcomVariant::Rtc6226 => RTC6226_LOG,
        };

        Arc::new(Self {
            variant,
            log,
            v4l2: V4l2Handle::new(log, dev),
            sink,
            sys,
            enabled: AtomicBool::new(false),
            power_on_completed: AtomicBool::new(false),
            disabled_notified: AtomicBool::new(false),
            thread_running: AtomicBool::new(false),
            event_thread_running: AtomicBool::new(false),
            current_frequency_khz: AtomicI32::new(0),
            trusted_pi: AtomicI32::new(0),
            pi_guard: Mutex::new(SameFreqPiGuard::new()),
            metric_resume_at_ms: AtomicU64::new(0),
            sinr_supported: AtomicBool::new(true),
            extended_signal_info: AtomicBool::new(false),
            requested_soft_mute: Mutex::new(None),
            scan_muted: AtomicBool::new(false),
            spectrum_active: AtomicBool::new(false),
            spectrum_cancel: AtomicBool::new(false),
            spectrum_settle_ms: AtomicU64::new(SPECTRUM_SETTLE_MS),
            spectrum_sample_gap_ms: AtomicU64::new(SPECTRUM_SAMPLE_GAP_MS),
            firmware_bootstrap_failed: AtomicBool::new(false),
            direct_v4l2_transport: AtomicBool::new(false),
            rtc6226_reported_stereo: AtomicI32::new(-1),
            rtc6226_read_fallback: AtomicBool::new(false),
            current_region: Mutex::new(StartupRegion::Europe),
            qsoc_poweron_cmd: Mutex::new(String::new()),
            storage: Mutex::new(protocol::FmCurrentStorage::default()),
            scan_state: Mutex::new(V4l2ScanState::new()),
            sync_lost: Mutex::new(None),
            rt_plus: Mutex::new(RtPlusContext::new(log)),
            event_thread_id: Mutex::new(None),
            event_thread: Mutex::new(None),
            spectrum_tune_seq: Mutex::new(0),
            spectrum_tune_cond: Condvar::new(),
            spectrum_thread: Mutex::new(None),
        })
    }

    pub(super) fn reset_pi_state(&self) {
        self.trusted_pi.store(0, Ordering::Release);
        self.pi_guard.lock().unwrap().reset();
    }

    pub(super) fn finish_seek_or_scan(&self) -> V4l2ScanTerminal {
        let rtc_lower = (self.variant == QcomVariant::Rtc6226).then(|| {
            let region = *self.current_region.lock().unwrap();
            get_region_profile(region).lower_frequency_khz as i32
        });
        let mut scan = self.scan_state.lock().unwrap();
        // rtc6226_scan checks the lower edge after wrapping. A hit queues
        // TUNE_SUCC without SCAN_NEXT. Never collect the initial upper-edge tune.
        if scan.status == Status::Scanning && rtc_lower == Some(scan.pending_frequency_khz) {
            let frequency = scan.pending_frequency_khz;
            scan.stations.add(frequency);
        }
        scan.on_seek_complete()
    }

    /// Returns `true` while a seek, scan, or spectrum sweep is active.
    pub(super) fn is_busy(&self) -> bool {
        self.spectrum_active.load(Ordering::Acquire)
            || self.scan_muted.load(Ordering::Acquire)
            || self.scan_state.lock().unwrap().busy()
    }

    pub(super) fn can_request_signal_metric(&self) -> bool {
        self.enabled.load(Ordering::Acquire)
            && self.v4l2.fd().is_some()
            && !self.is_busy()
            && monotonic_ms() >= self.metric_resume_at_ms.load(Ordering::Acquire)
    }
}
