pub mod events;
pub mod scan_state;
pub mod types;

#[cfg(test)]
mod tests;

use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use crate::backend::qcom_controls;
use crate::backend::v4l2_base::{V4l2Handle, freq_to_khz, khz_to_freq};
use crate::backend::v4l2_qcom::scan_state::V4l2ScanState;

use crate::backend::{Backend, BackendKind, BackendResult};
use crate::log::Logger;
use crate::log_msg;
use crate::protocol::state::{EventSink, MetricPatch, RadioStatePatch};
use crate::radio::config::{SignalThreshold, StartupConfig, StartupRegion};
use crate::radio::deadline::monotonic_ms;
use crate::radio::region::{clamp_frequency_to_region, get_region_profile};
use crate::radio::rmssi::decode_rmssi;
use crate::rds::rt_plus::RtPlusContext;
use crate::sys::android;
use crate::sys::signal::{self, ThreadHandle};
use crate::sys::v4l2::{self, RealV4l2Device, V4l2Device};

const QCOM_LOG: Logger = Logger::new("qcv4l2");
const RTC6226_LOG: Logger = Logger::new("rtc6226");

const ERR_FAILED: &str = "ERR_FAILED";
const ERR_ALREADY_ENABLED: &str = "ERR_ALREADY_ENABLED";
const ERR_INVALID_ANTENNA: &str = "ERR_UNV_ANT";
const ERR_CANT_SET_REGION: &str = "ERR_CNS_REG";

const IRIS_TRANSPORT_MODULE_PATH: &str = "/system/lib/modules/radio-iris-transport.ko";
const METRIC_SETTLE_MS: u64 = 750;
const FIRMWARE_POLL_MAX_ATTEMPTS: usize = 600;
const DIRECT_READY_WAIT_MAX_ATTEMPTS: usize = 300;
const LEGACY_READY_WAIT_MAX_ATTEMPTS: usize = 100;
const RTC6226_TUNER_PROBE_MAX_ATTEMPTS: usize = 10;
const EVENT_THREAD_STOP_MAX_ATTEMPTS: usize = 100;
const EVENT_THREAD_STOP_POLL_US: u64 = 10_000;
const DEFAULT_LEGACY_TUNE_POWER_LEVEL: i32 = 7;

const RDS_GROUP_OPTION_RT_MASK: u8 = 0x01;
const RDS_GROUP_OPTION_PS_MASK: u8 = 0x02;
const RDS_GROUP_OPTION_AF_MASK: u8 = 0x04;
const RDS_GROUP_PROC_OPTIONS_MASK: u8 =
    RDS_GROUP_OPTION_RT_MASK | RDS_GROUP_OPTION_PS_MASK | RDS_GROUP_OPTION_AF_MASK;
const RDS_GROUP_PROC_PRESERVE_MASK: u8 = 0xC7;
const RDS_GROUP_PROC_OPTIONS_SHIFT: u8 = 3;
const RDS_OPTION_PS_ALL_SHIFT: i32 = 4;
const RDS_OPTION_PS_ALL_BIT: i32 = 1 << RDS_OPTION_PS_ALL_SHIFT;
const V4L2_QCOM_RDS_MASK: i32 = (RDS_GROUP_PROC_OPTIONS_MASK as i32) | RDS_OPTION_PS_ALL_BIT;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum QcomVariant {
    Iris,
    Rtc6226,
}

/// Classifies the Qualcomm V4L2 bootstrap mode from pure probe inputs.
pub fn classify_v4l2_bootstrap_mode(
    fm_dl_service_state: &str,
    has_patch_downloader: bool,
) -> types::V4l2BootstrapMode {
    if fm_dl_service_state.is_empty() && !has_patch_downloader {
        types::V4l2BootstrapMode::Direct
    } else {
        types::V4l2BootstrapMode::FirmwareThenDirect
    }
}

/// Injectable environment hooks for host unit tests.
pub trait QcomSysOps: Send + Sync {
    fn sleep_us(&self, usec: u64);
    fn read_prop(&self, name: &str) -> String;
    fn write_prop(&self, name: &str, value: &str) -> bool;
    fn file_exists(&self, path: &str) -> bool;
    fn is_executable(&self, path: &str) -> bool;
    fn run_shell(&self, cmd: &str) -> i32;
    fn select_bootstrap_mode(&self) -> types::V4l2BootstrapMode {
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

pub(crate) struct QcomCore {
    pub(crate) variant: QcomVariant,
    pub(crate) log: Logger,
    pub(crate) v4l2: V4l2Handle,
    pub(crate) sink: Arc<dyn EventSink>,
    pub(crate) sys: Arc<dyn QcomSysOps>,

    pub(crate) enabled: AtomicBool,
    pub(crate) power_on_completed: AtomicBool,
    pub(crate) thread_running: AtomicBool,
    pub(crate) event_thread_running: AtomicBool,
    pub(crate) metric_resume_at_ms: AtomicU64,
    pub(crate) sinr_supported: AtomicBool,
    pub(crate) extended_signal_info: AtomicBool,
    pub(crate) scan_muted: AtomicBool,
    pub(crate) firmware_bootstrap_failed: AtomicBool,
    pub(crate) direct_v4l2_transport: AtomicBool,

    // RTC6226-specific state.
    pub(crate) rtc6226_reported_stereo: AtomicI32,
    pub(crate) rtc6226_read_fallback: AtomicBool,

    pub(crate) current_region: Mutex<StartupRegion>,
    pub(crate) qsoc_poweron_cmd: Mutex<String>,
    pub(crate) storage: Mutex<types::FmCurrentStorage>,
    pub(crate) scan_state: Mutex<V4l2ScanState>,
    pub(crate) rt_plus: Mutex<RtPlusContext>,
    pub(crate) event_thread_id: Mutex<Option<ThreadHandle>>,
    pub(crate) event_thread: Mutex<Option<JoinHandle<()>>>,
}

impl QcomCore {
    pub(crate) fn new(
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
            thread_running: AtomicBool::new(false),
            event_thread_running: AtomicBool::new(false),
            metric_resume_at_ms: AtomicU64::new(0),
            sinr_supported: AtomicBool::new(true),
            extended_signal_info: AtomicBool::new(false),
            scan_muted: AtomicBool::new(false),
            firmware_bootstrap_failed: AtomicBool::new(false),
            direct_v4l2_transport: AtomicBool::new(false),
            rtc6226_reported_stereo: AtomicI32::new(-1),
            rtc6226_read_fallback: AtomicBool::new(false),
            current_region: Mutex::new(StartupRegion::Europe),
            qsoc_poweron_cmd: Mutex::new(String::new()),
            storage: Mutex::new(types::FmCurrentStorage::default()),
            scan_state: Mutex::new(V4l2ScanState::new()),
            rt_plus: Mutex::new(RtPlusContext::new(log)),
            event_thread_id: Mutex::new(None),
            event_thread: Mutex::new(None),
        })
    }

    pub(crate) fn clear_direct_init_marker(&self) {
        let is_direct = self.direct_v4l2_transport.load(Ordering::Acquire);

        if is_direct && !self.sys.write_prop("hw.fm.init", "0") {
            log_msg!(self.log, "setup", "failed to clear hw.fm.init");
        }
    }

    fn is_smd_transport_layer(&self) -> bool {
        self.sys.read_prop("ro.qualcomm.bt.hci_transport") == "smd"
    }

    fn is_rome_chip(&self) -> bool {
        self.sys.read_prop("vendor.bluetooth.soc") == "rome"
            || self.sys.read_prop("qcom.bluetooth.soc") == "rome"
    }

    fn spawn_event_thread(self: &Arc<Self>) -> bool {
        self.event_thread_running.store(true, Ordering::Release);
        let core = Arc::clone(self);
        let spawned = thread::Builder::new()
            .name("fm-v4l2-evt".into())
            .spawn(move || core.event_thread_loop());

        match spawned {
            Ok(handle) => {
                *self.event_thread.lock().unwrap() = Some(handle);
                true
            }
            Err(err) => {
                log_msg!(self.log, "event", "thread spawn failed: {err}");
                self.thread_running.store(false, Ordering::Release);
                self.event_thread_running.store(false, Ordering::Release);
                false
            }
        }
    }

    pub(crate) fn stop_event_thread(&self) -> bool {
        self.power_on_completed.store(false, Ordering::Release);
        self.thread_running.store(false, Ordering::Release);

        let has_thread = self.event_thread.lock().unwrap().is_some();

        if !has_thread {
            self.v4l2.close_device();
            return true;
        }

        let on_event_thread = self
            .event_thread_id
            .lock()
            .unwrap()
            .is_some_and(signal::is_current_thread);

        if on_event_thread {
            return false;
        }

        for _ in 0..EVENT_THREAD_STOP_MAX_ATTEMPTS {
            if !self.event_thread_running.load(Ordering::Acquire) {
                break;
            }

            if let Some(tid) = *self.event_thread_id.lock().unwrap() {
                self.sys.interrupt_event_thread(tid);
            }

            self.sys.sleep_us(EVENT_THREAD_STOP_POLL_US);
        }

        if self.event_thread_running.load(Ordering::Acquire) {
            log_msg!(
                self.log,
                "event",
                "timed out waiting for interrupt thread to exit"
            );
            return false;
        }

        if let Some(handle) = self.event_thread.lock().unwrap().take() {
            let _ = handle.join();
        }

        *self.event_thread_id.lock().unwrap() = None;
        self.v4l2.close_device();
        true
    }

    pub(crate) fn receiver_set_state(&self, state: types::FmTunerState) -> bool {
        self.v4l2
            .set_ctrl(qcom_controls::V4L2_CTRL_STATE, state as i32)
    }

    fn receiver_set_emphasis(&self, emphasis: i32) -> bool {
        self.v4l2
            .set_ctrl(qcom_controls::V4L2_CTRL_EMPHASIS, emphasis)
    }

    fn receiver_set_spacing(&self, spacing: types::ChannelSpace) -> bool {
        if !self
            .v4l2
            .set_ctrl(qcom_controls::V4L2_CTRL_CHANNEL_SPACING, spacing as i32)
        {
            return false;
        }

        self.storage.lock().unwrap().space_type = spacing;
        true
    }

    fn receiver_set_rds_state(&self, enable: bool) -> bool {
        self.v4l2
            .set_ctrl(qcom_controls::V4L2_CTRL_RDS_ON, i32::from(enable))
    }

    fn receiver_set_rds_system(&self, system: types::RdsSystem) -> bool {
        self.v4l2
            .set_ctrl(qcom_controls::V4L2_CTRL_RDS_STANDARD, system as i32)
    }

    fn receiver_set_antenna(&self, antenna: u8) -> bool {
        self.v4l2
            .set_ctrl(qcom_controls::V4L2_CTRL_ANTENNA, antenna as i32)
    }

    fn receiver_set_band(&self, region: StartupRegion) -> bool {
        let Some(fd) = self.v4l2.fd() else {
            return false;
        };

        let profile = get_region_profile(region);

        match self.variant {
            QcomVariant::Iris => {
                let tuner = v4l2::V4l2Tuner {
                    index: 0,
                    tuner_type: v4l2::V4L2_TUNER_RADIO,
                    rangelow: khz_to_freq(profile.lower_frequency_khz),
                    rangehigh: khz_to_freq(profile.upper_frequency_khz),
                    ..v4l2::V4l2Tuner::default()
                };

                if self.v4l2.dev.set_tuner(fd, &tuner).is_err() {
                    return false;
                }

                if self
                    .v4l2
                    .set_ctrl(qcom_controls::V4L2_CTRL_REGION, profile.legacy_band)
                {
                    *self.current_region.lock().unwrap() = region;
                    return true;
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
                    audmode: if stereo_type == types::StereoMode::Stereo {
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

                *self.current_region.lock().unwrap() = region;
                true
            }
        }
    }

    fn receiver_set_tuned_frequency(&self, frequency_khz: u32) -> bool {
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

    pub(crate) fn receiver_get_tuned_frequency(&self) -> u32 {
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

    fn receiver_get_rmssi(&self) -> Option<i32> {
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

        let rmssi = decode_rmssi(tuner.signal);

        if self.variant == QcomVariant::Rtc6226 {
            let stereo_available = (tuner.rxsubchans & v4l2::V4L2_TUNER_SUB_STEREO) != 0;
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
                    tuner.rxsubchans
                );
            }
        }

        Some(rmssi)
    }

    fn receiver_get_sinr(&self) -> Option<i32> {
        let val = self.v4l2.get_ctrl(qcom_controls::V4L2_CTRL_IRIS_SINR)?;
        Some((val as u8) as i8 as i32)
    }

    fn receiver_set_mute_mode(&self, mode: types::MuteMode) -> bool {
        self.v4l2.set_ctrl(v4l2::V4L2_CID_AUDIO_MUTE, mode as i32)
    }

    pub(crate) fn unmute_after_scan(&self) {
        if self.scan_muted.swap(false, Ordering::AcqRel) {
            let _ = self.receiver_set_mute_mode(types::MuteMode::NoMute);
        }
    }

    fn receiver_set_stereo_mode(&self, mode: types::StereoMode) -> bool {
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
                tuner.audmode = mode as u32;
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

                tuner.audmode = if mode == types::StereoMode::Stereo {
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

    fn receiver_search_station_seek(
        &self,
        mode: types::SearchMode,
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
            // Ignored by Qualcomm radio-iris/tavarua (which control wrap via SRCHMODE),
            // but required by Richwave RTC6226 so an upward scan from upper_frequency_khz wraps.
            wrap_around: u32::from(mode == types::SearchMode::Scan),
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

    pub(crate) fn command_open(&self) -> bool {
        self.direct_v4l2_transport.store(false, Ordering::Release);

        if self.variant == QcomVariant::Rtc6226 {
            self.rtc6226_read_fallback.store(false, Ordering::Release);
            self.direct_v4l2_transport.store(true, Ordering::Release);
            log_msg!(
                self.log,
                "open",
                "mode=direct_v4l2 reason=rtc6226_driver_detected"
            );
        } else {
            let mode = self.sys.select_bootstrap_mode();

            if mode == types::V4l2BootstrapMode::Direct {
                self.direct_v4l2_transport.store(true, Ordering::Release);
                log_msg!(self.log, "open", "mode=direct_v4l2 reason=fm_dl_absent");
            } else if self.firmware_bootstrap_failed.load(Ordering::Acquire) {
                self.direct_v4l2_transport.store(true, Ordering::Release);
                log_msg!(
                    self.log,
                    "open",
                    "mode=direct_v4l2 reason=previous_firmware_failed"
                );
            } else {
                log_msg!(self.log, "open", "mode=firmware_then_direct");
                self.sys.write_prop("hw.fm.init", "0");
                self.sys.write_prop("hw.fm.mode", "normal");
                self.sys.write_prop("hw.fm.version", "0");
                self.sys.write_prop("ctl.start", "fm_dl");
                log_msg!(
                    self.log,
                    "open",
                    "started fm_dl with pre-cleared hw.fm.init=0"
                );

                if self.sys.file_exists(IRIS_TRANSPORT_MODULE_PATH) {
                    log_msg!(
                        self.log,
                        "open",
                        "found {IRIS_TRANSPORT_MODULE_PATH}, loading"
                    );
                    self.sys.run_shell(&format!(
                        "insmod {IRIS_TRANSPORT_MODULE_PATH} >/dev/null 2>/dev/null"
                    ));
                }

                let mut init_success = false;
                let mut attempts = 0;

                for attempt in 0..FIRMWARE_POLL_MAX_ATTEMPTS {
                    attempts = attempt + 1;

                    if self.sys.read_prop("hw.fm.init").starts_with('1') {
                        init_success = true;
                        break;
                    }

                    self.sys.sleep_us(10_000);
                }

                if !init_success {
                    log_msg!(
                        self.log,
                        "open",
                        "mode=firmware_failed reason=hw_fm_init_timeout attempts={attempts}"
                    );
                    self.firmware_bootstrap_failed
                        .store(true, Ordering::Release);
                    self.direct_v4l2_transport.store(true, Ordering::Release);
                    log_msg!(
                        self.log,
                        "open",
                        "hw.fm.init=1 never observed — continuing in direct mode"
                    );
                }
            }
        }

        self.sys.sleep_us(500_000);
        log_msg!(self.log, "open", "opening /dev/radio0");

        if !self.v4l2.open_device("/dev/radio0") {
            log_msg!(self.log, "open", "failed to open /dev/radio0");
            return false;
        }

        self.sys.sleep_us(700_000);
        true
    }

    fn command_prepare(self: &Arc<Self>, config: &types::FmConfigData) -> bool {
        log_msg!(self.log, "prepare", "reading driver version");

        let Some(fd) = self.v4l2.fd() else {
            return false;
        };

        let Ok(cap) = self.v4l2.dev.querycap(fd) else {
            log_msg!(self.log, "prepare", "query capabilities failed");
            return false;
        };

        log_msg!(
            self.log,
            "prepare",
            "VIDIOC_QUERYCAP version=0x{:x}",
            cap.version
        );
        let version_str = format!("{}", cap.version as i32);
        self.sys.write_prop("hw.fm.version", &version_str);
        log_msg!(self.log, "prepare", "hw.fm.version={version_str}");

        let cmd = format!("fm_qsoc_patches {} 0", cap.version);
        log_msg!(self.log, "prepare", "qsoc_onpath={cmd}");
        *self.qsoc_poweron_cmd.lock().unwrap() = cmd;

        log_msg!(self.log, "prepare", "completed");
        self.command_setup_receiver(config)
    }

    fn command_setup_receiver(self: &Arc<Self>, config: &types::FmConfigData) -> bool {
        self.power_on_completed.store(false, Ordering::Release);

        if self.event_thread.lock().unwrap().is_some() && !self.stop_event_thread() {
            return false;
        }

        if !self.direct_v4l2_transport.load(Ordering::Acquire) {
            if self.is_smd_transport_layer() {
                self.sys.write_prop("ctl.start", "fm_dl");
                self.sys.sleep_us(1_000_000);
            } else if !self.is_rome_chip() {
                let cmd = self.qsoc_poweron_cmd.lock().unwrap().clone();

                if cmd.is_empty() {
                    return false;
                }

                let res = self.sys.run_shell(&cmd);

                if res != 0 {
                    log_msg!(
                        self.log,
                        "setup",
                        "mode=firmware_failed reason=qsoc_patches_failed ret={res}"
                    );
                    self.firmware_bootstrap_failed
                        .store(true, Ordering::Release);
                    self.direct_v4l2_transport.store(true, Ordering::Release);
                    log_msg!(
                        self.log,
                        "setup",
                        "fm_qsoc_patches failed (ret={res}) — falling back to direct mode"
                    );
                }
            }
        }

        let is_direct = self.direct_v4l2_transport.load(Ordering::Acquire);

        if is_direct {
            if !self.sys.write_prop("hw.fm.init", "1") {
                log_msg!(self.log, "setup", "failed to set hw.fm.init");
                return false;
            }

            self.sys.sleep_us(200_000);
        }

        self.thread_running.store(true, Ordering::Release);

        if is_direct && !self.spawn_event_thread() {
            self.clear_direct_init_marker();
            return false;
        }

        if !self.receiver_set_state(types::FmTunerState::Rx) {
            log_msg!(self.log, "setup", "set radio state failed");
            self.clear_direct_init_marker();
            self.stop_event_thread();
            return false;
        }

        if !self.wait_for_power_on_ready() {
            return false;
        }

        if !self.receiver_set_mute_mode(types::MuteMode::MuteBoth) {
            log_msg!(self.log, "setup", "failed to mute receiver during setup");
            return false;
        }

        log_msg!(self.log, "setup", "emphasis={}", config.emphasis);

        if !self.receiver_set_emphasis(config.emphasis) {
            log_msg!(self.log, "setup", "failed to change emphasis");
            return false;
        }

        log_msg!(self.log, "setup", "spacing={}", config.spacing as i32);

        if !self.receiver_set_spacing(config.spacing) {
            log_msg!(self.log, "setup", "failed to change channel spacing");
            return false;
        }

        if !self.receiver_set_antenna(config.antenna) {
            log_msg!(self.log, "setup", "failed to change antenna");
            return false;
        }

        if !is_direct {
            if !self.spawn_event_thread() {
                return false;
            }

            let mut ready_attempt = 0;

            while ready_attempt < LEGACY_READY_WAIT_MAX_ATTEMPTS {
                if self.power_on_completed.load(Ordering::Acquire) {
                    break;
                }

                self.sys.sleep_us(10_000);
                ready_attempt += 1;
            }

            if self.power_on_completed.load(Ordering::Acquire) {
                log_msg!(
                    self.log,
                    "setup",
                    "RADIO_READY observed mode=firmware attempts={ready_attempt}"
                );
            } else {
                log_msg!(
                    self.log,
                    "setup",
                    "RADIO_READY timeout mode=firmware attempts={ready_attempt} — continuing (non-fatal)"
                );
                self.power_on_completed.store(true, Ordering::Release);
            }
        }

        true
    }

    fn wait_for_power_on_ready(&self) -> bool {
        if self.variant == QcomVariant::Rtc6226 {
            let mut tuner = v4l2::V4l2Tuner {
                index: 0,
                tuner_type: v4l2::V4L2_TUNER_RADIO,
                ..v4l2::V4l2Tuner::default()
            };
            let mut ioctl_ok = false;
            let mut last_errno = 0;
            let mut attempts = 0;

            for attempt in 0..RTC6226_TUNER_PROBE_MAX_ATTEMPTS {
                attempts = attempt + 1;

                if let Some(fd) = self.v4l2.fd() {
                    match self.v4l2.dev.get_tuner(fd, &mut tuner) {
                        Ok(()) => {
                            ioctl_ok = true;
                            break;
                        }
                        Err(err) => {
                            last_errno = err.raw_os_error().unwrap_or(0);

                            if matches!(last_errno, libc::ENOTTY | libc::EOPNOTSUPP) {
                                break;
                            }
                        }
                    }
                }

                if attempt + 1 < RTC6226_TUNER_PROBE_MAX_ATTEMPTS {
                    self.sys.sleep_us(10_000);
                }
            }

            log_msg!(
                self.log,
                "setup",
                "RTC6226 tuner probe ioctl_ok={} attempts={attempts} signal={} last_errno={last_errno}; continuing",
                i32::from(ioctl_ok),
                tuner.signal
            );
            self.storage.lock().unwrap().state = types::FmTunerState::Rx;
            self.power_on_completed.store(true, Ordering::Release);
            return true;
        }

        if self.direct_v4l2_transport.load(Ordering::Acquire) {
            let mut ready_attempt = 0;

            while ready_attempt < DIRECT_READY_WAIT_MAX_ATTEMPTS {
                if self.power_on_completed.load(Ordering::Acquire) {
                    break;
                }

                self.sys.sleep_us(10_000);
                ready_attempt += 1;
            }

            if !self.power_on_completed.load(Ordering::Acquire) {
                let state = self.storage.lock().unwrap().state as i32;
                log_msg!(
                    self.log,
                    "setup",
                    "RADIO_READY timeout mode=direct attempts={ready_attempt} state={state}"
                );
                self.clear_direct_init_marker();
                return false;
            }
        } else {
            let power_level_ok = self.v4l2.set_ctrl(
                v4l2::V4L2_CID_TUNE_POWER_LEVEL,
                DEFAULT_LEGACY_TUNE_POWER_LEVEL,
            );
            log_msg!(
                self.log,
                "setup",
                "quirk tune_power_level={DEFAULT_LEGACY_TUNE_POWER_LEVEL} ok={}",
                i32::from(power_level_ok)
            );

            let mut probe_tuner = v4l2::V4l2Tuner {
                index: 0,
                tuner_type: v4l2::V4L2_TUNER_RADIO,
                ..v4l2::V4l2Tuner::default()
            };
            let probe_ok = self
                .v4l2
                .fd()
                .is_some_and(|fd| self.v4l2.dev.get_tuner(fd, &mut probe_tuner).is_ok());
            log_msg!(
                self.log,
                "setup",
                "quirk g_tuner_probe ok={} rangelow={} rangehigh={}",
                i32::from(probe_ok),
                probe_tuner.rangelow,
                probe_tuner.rangehigh
            );
        }

        true
    }

    fn command_setup_rds(&self, system: types::RdsSystem) -> bool {
        let state_ok = self.receiver_set_rds_state(system != types::RdsSystem::None);
        let sys_ok = state_ok && self.receiver_set_rds_system(system);

        if !sys_ok {
            log_msg!(self.log, "rds", "failed to setup RDS state or system");
            return false;
        }

        log_msg!(self.log, "rds", "system={}", system as i32);

        if system != types::RdsSystem::None {
            // Set RT/PS/AF in both shifted (bits 3..5) and unshifted (bits 0..2)
            // positions: newer radio-iris kernels (e.g. Redmi 4A 4.9) check bits 0..2
            // while older drivers check bits 3..5.
            let group_proc = self
                .v4l2
                .get_ctrl(qcom_controls::V4L2_CTRL_RDS_GROUP_PROC)
                .unwrap_or(0);
            let mut rds_group_mask = group_proc as u8;
            rds_group_mask &= RDS_GROUP_PROC_PRESERVE_MASK;
            rds_group_mask |= (RDS_GROUP_PROC_OPTIONS_MASK << RDS_GROUP_PROC_OPTIONS_SHIFT)
                | RDS_GROUP_PROC_OPTIONS_MASK;

            log_msg!(self.log, "rds", "set group options=0x{rds_group_mask:x}");
            let proc_ok = self.v4l2.set_ctrl(
                qcom_controls::V4L2_CTRL_RDS_GROUP_PROC,
                rds_group_mask as i32,
            );

            if !proc_ok {
                log_msg!(self.log, "rds", "failed to change RDS group options");
                return false;
            }

            log_msg!(
                self.log,
                "rds",
                "set raw group mask=0x{:x}",
                types::V4L2_QCOM_RDS_RAW_GROUP_MASK
            );
            let mask_ok = self.v4l2.set_ctrl(
                qcom_controls::V4L2_CTRL_RDS_GROUP_MASK,
                types::V4L2_QCOM_RDS_RAW_GROUP_MASK,
            );

            if !mask_ok {
                log_msg!(self.log, "rds", "failed to change raw RDS group mask");
                return false;
            }

            log_msg!(self.log, "rds", "set raw data buffer=1");

            if !self
                .v4l2
                .set_ctrl(qcom_controls::V4L2_CTRL_RDS_DATA_BUFFER, 1)
            {
                log_msg!(self.log, "rds", "failed to change raw RDS data buffer");
                return false;
            }

            let ps_all = (V4L2_QCOM_RDS_MASK & RDS_OPTION_PS_ALL_BIT) >> RDS_OPTION_PS_ALL_SHIFT;
            log_msg!(self.log, "rds", "set ps all=0x{ps_all:x}");

            if !self.v4l2.set_ctrl(qcom_controls::V4L2_CTRL_PS_ALL, ps_all) {
                log_msg!(self.log, "rds", "failed to change ps all");
                return false;
            }
        }

        true
    }

    fn command_disable(&self) -> bool {
        log_msg!(self.log, "disable", "requested");

        if !self.power_on_completed.load(Ordering::Acquire) {
            log_msg!(self.log, "disable", "already disabled");
            return false;
        }

        log_msg!(self.log, "disable", "setting radio state off");

        if !self.receiver_set_state(types::FmTunerState::Off) {
            log_msg!(self.log, "disable", "set radio state off failed");
            return false;
        }

        if !self.direct_v4l2_transport.load(Ordering::Acquire) {
            self.sys.write_prop("ctl.stop", "fm_dl");
        } else {
            self.clear_direct_init_marker();
        }

        log_msg!(self.log, "disable", "accepted");
        true
    }

    fn rollback_enable(&self, error: &'static str) -> BackendResult {
        self.enabled.store(false, Ordering::Release);

        if !self.command_disable() {
            self.receiver_set_state(types::FmTunerState::Off);
        }

        self.stop_event_thread();
        Err(error)
    }

    fn command_tune_frequency(&self, frequency_khz: u32) -> bool {
        log_msg!(self.log, "tune", "request frequency_khz={frequency_khz}");
        self.scan_state.lock().unwrap().on_tune_requested();

        if !self.receiver_set_tuned_frequency(frequency_khz) {
            self.scan_state.lock().unwrap().tune_failed();
            log_msg!(
                self.log,
                "tune",
                "request frequency_khz={frequency_khz} failed"
            );
            return false;
        }

        log_msg!(
            self.log,
            "tune",
            "request frequency_khz={frequency_khz} accepted"
        );
        true
    }

    pub(crate) fn command_publish_metrics(&self) -> bool {
        let mut sinr_opt = None;
        let mut cleared_sinr_on_fallback = false;
        let extended = self.extended_signal_info.load(Ordering::Acquire);

        if self.variant != QcomVariant::Rtc6226 && self.sinr_supported.load(Ordering::Acquire) {
            if let Some(sinr) = self.receiver_get_sinr() {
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
        let rmssi_opt = if need_rmssi {
            self.receiver_get_rmssi()
        } else {
            None
        };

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

    pub(crate) fn command_search_busy(&self) -> bool {
        self.scan_state.lock().unwrap().busy()
    }

    fn can_request_signal_metric(&self) -> bool {
        self.enabled.load(Ordering::Acquire)
            && self.v4l2.fd().is_some()
            && !self.command_search_busy()
            && monotonic_ms() >= self.metric_resume_at_ms.load(Ordering::Acquire)
    }
}

pub struct V4l2QcomBackend {
    pub(crate) core: Arc<QcomCore>,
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
    pub(crate) fn clear_metric_settle_for_test(&self) {
        self.core.metric_resume_at_ms.store(0, Ordering::Release);
    }

    #[cfg(test)]
    pub(crate) fn is_event_thread_started(&self) -> bool {
        self.core.event_thread.lock().unwrap().is_some()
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
        if self.core.command_open() {
            Ok(())
        } else {
            Err(ERR_FAILED)
        }
    }

    fn enable(&self, config: &StartupConfig) -> BackendResult {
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

        if self.core.v4l2.fd().is_none() && !self.core.command_open() {
            return Err(ERR_FAILED);
        }

        let profile = get_region_profile(config.region);
        let cfg_data = types::FmConfigData {
            emphasis: profile.emphasis,
            spacing: types::ChannelSpace::from_khz(config.spacing_khz),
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
            i32::from(config.stereo),
            i32::from(config.soft_mute),
            config.antenna
        );

        if !self.core.command_prepare(&cfg_data) {
            return self.core.rollback_enable(ERR_FAILED);
        }

        // Driver rejects RDS_ON if the band is configured first. Keep RDS
        // setup before receiver_set_band(), then tune and unmute last.
        let rds_system = types::RdsSystem::from_vendor(profile.rds_standard);

        if !self.core.command_setup_rds(rds_system) {
            return self.core.rollback_enable(ERR_FAILED);
        }

        if !self.core.receiver_set_band(config.region) {
            return self.core.rollback_enable(ERR_CANT_SET_REGION);
        }

        if let Err(e) = self.set_stereo(config.stereo) {
            return self.core.rollback_enable(e);
        }

        if let Err(e) = self.set_auto_af(config.auto_af) {
            return self.core.rollback_enable(e);
        }

        if let Err(e) = self.set_soft_mute(config.soft_mute) {
            return self.core.rollback_enable(e);
        }

        if let Err(e) = self.set_frequency(config.frequency_khz) {
            return self.core.rollback_enable(e);
        }

        if !self.core.receiver_set_mute_mode(types::MuteMode::NoMute) {
            return self.core.rollback_enable(ERR_FAILED);
        }

        log_msg!(
            self.core.log,
            "audio",
            "set mute={} accepted",
            types::MuteMode::NoMute as i32
        );

        log_msg!(self.core.log, "enable", "accepted");
        self.core.enabled.store(true, Ordering::Release);
        Ok(())
    }

    fn disable(&self) -> BackendResult {
        if self.core.command_disable() {
            self.core.enabled.store(false, Ordering::Release);
            self.core.scan_state.lock().unwrap().reset();
            Ok(())
        } else {
            Err(ERR_FAILED)
        }
    }

    fn set_frequency(&self, frequency_khz: u32) -> BackendResult {
        if self.core.command_search_busy() {
            return Err(ERR_FAILED);
        }

        if !self.core.command_tune_frequency(frequency_khz) {
            return Err(ERR_FAILED);
        }

        self.core.metric_resume_at_ms.store(
            monotonic_ms().saturating_add(METRIC_SETTLE_MS),
            Ordering::Release,
        );
        Ok(())
    }

    fn jump(&self, direction: i32) -> BackendResult<u32> {
        if self.core.command_search_busy() {
            return Err(ERR_FAILED);
        }

        let current_khz = self.core.receiver_get_tuned_frequency();

        if current_khz == 0 {
            return Err(ERR_FAILED);
        }

        let step_khz = self.core.storage.lock().unwrap().space_type.step_khz();

        let target_khz = if direction >= 0 {
            current_khz.saturating_add(step_khz)
        } else {
            current_khz.saturating_sub(step_khz)
        };

        if !self.core.command_tune_frequency(target_khz) {
            return Err(ERR_FAILED);
        }

        self.core.metric_resume_at_ms.store(
            monotonic_ms().saturating_add(METRIC_SETTLE_MS),
            Ordering::Release,
        );
        Ok(target_khz)
    }

    fn seek(&self, direction: i32) -> BackendResult {
        if !self.core.scan_state.lock().unwrap().begin_seek() {
            log_msg!(
                self.core.log,
                "search",
                "seek rejected because another search is active"
            );
            return Err(ERR_FAILED);
        }

        let dir = if direction >= 0 { 1 } else { 0 };
        let seek_ok = self
            .core
            .receiver_search_station_seek(types::SearchMode::Seek, dir, 7);

        if seek_ok {
            let (started, completed) = self.core.scan_state.lock().unwrap().start_seek();

            if completed {
                self.core.sink.send_native_event("seek_done");
                let _ = self.core.command_publish_metrics();
            }

            return if started { Ok(()) } else { Err(ERR_FAILED) };
        }

        self.core.scan_state.lock().unwrap().seek_failed();
        Err(ERR_FAILED)
    }

    fn set_power_mode(&self, low_power: bool) -> BackendResult {
        if self.core.command_search_busy() {
            return Err(ERR_FAILED);
        }

        log_msg!(
            self.core.log,
            "setup",
            "set low_power={}",
            i32::from(low_power)
        );

        let mode = if low_power {
            types::PowerMode::Low
        } else {
            types::PowerMode::Normal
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

    fn set_stereo(&self, enabled: bool) -> BackendResult {
        log_msg!(self.core.log, "audio", "set stereo={}", i32::from(enabled));

        let mode = if enabled {
            types::StereoMode::Stereo
        } else {
            types::StereoMode::Mono
        };

        if self.core.receiver_set_stereo_mode(mode) {
            Ok(())
        } else {
            Err(ERR_FAILED)
        }
    }

    fn set_antenna(&self, antenna: i32) -> BackendResult {
        log_msg!(self.core.log, "setup", "set antenna={antenna}");

        if self.core.receiver_set_antenna(antenna as u8) {
            Ok(())
        } else {
            Err(ERR_INVALID_ANTENNA)
        }
    }

    fn set_region(&self, region: StartupRegion) -> BackendResult {
        if self.core.command_search_busy() {
            return Err(ERR_FAILED);
        }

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

        if !self.core.receiver_set_band(region) {
            return Err(ERR_CANT_SET_REGION);
        }

        if !self.core.receiver_set_emphasis(profile.emphasis) {
            return Err(ERR_FAILED);
        }

        let rds_system = types::RdsSystem::from_vendor(profile.rds_standard);

        if !self.core.receiver_set_rds_system(rds_system) {
            return Err(ERR_FAILED);
        }

        let current_freq = self.core.receiver_get_tuned_frequency();

        if current_freq == 0 {
            return Ok(());
        }

        let target = clamp_frequency_to_region(profile, current_freq);

        if target == current_freq {
            Ok(())
        } else {
            self.set_frequency(target)
        }
    }

    fn set_spacing(&self, spacing_khz: i32) -> BackendResult {
        if self.core.command_search_busy() {
            return Err(ERR_FAILED);
        }

        log_msg!(self.core.log, "setup", "set spacing_khz={spacing_khz}");
        let spacing = types::ChannelSpace::from_khz(spacing_khz);

        if self.core.receiver_set_spacing(spacing) {
            Ok(())
        } else {
            Err(ERR_FAILED)
        }
    }

    fn search(&self) -> BackendResult {
        if !self.core.scan_state.lock().unwrap().start() {
            log_msg!(
                self.core.log,
                "search",
                "scan rejected because another scan is active"
            );
            return Err(ERR_FAILED);
        }

        let region = *self.core.current_region.lock().unwrap();
        let profile = get_region_profile(region);
        // Start from upper_frequency_khz so an upward hardware scan wraps immediately
        // to lower_frequency_khz and checks the lower band edge (e.g. 87.5 MHz) first.
        log_msg!(
            self.core.log,
            "search",
            "scan start frequency_khz={}",
            profile.upper_frequency_khz
        );

        if self.core.receiver_set_mute_mode(types::MuteMode::MuteBoth) {
            self.core.scan_muted.store(true, Ordering::Release);
        }

        if !self
            .core
            .command_tune_frequency(profile.upper_frequency_khz)
        {
            self.core.scan_state.lock().unwrap().start_failed();
            self.core.unmute_after_scan();
            return Err(ERR_FAILED);
        }

        log_msg!(
            self.core.log,
            "search",
            "scan requested mode={} direction=1 dwell=0",
            types::SearchMode::Scan as i32
        );
        let scan_ok = self
            .core
            .receiver_search_station_seek(types::SearchMode::Scan, 1, 0);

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

    fn set_auto_af(&self, enabled: bool) -> BackendResult {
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
        let ok = self
            .core
            .v4l2
            .set_ctrl(qcom_controls::V4L2_CTRL_SOFT_MUTE, i32::from(enabled));

        if ok { Ok(()) } else { Err(ERR_FAILED) }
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

        self.core.command_publish_metrics()
    }

    fn shutdown(&self) {
        let disable_receiver = self.core.enabled.swap(false, Ordering::AcqRel);
        log_msg!(
            self.core.log,
            "shutdown",
            "requested disable_receiver={}",
            i32::from(disable_receiver)
        );
        self.core.scan_state.lock().unwrap().reset();

        if disable_receiver && !self.core.receiver_set_state(types::FmTunerState::Off) {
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
