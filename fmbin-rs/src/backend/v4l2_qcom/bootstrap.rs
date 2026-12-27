//! Firmware bootstrap (`fm_dl`, `fm_qsoc_patches`, `radio-iris-transport.ko`), direct V4L2
//! fallback, event thread lifecycle, and receiver enable/disable orchestration for [`QcomCore`].

use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::thread;

use crate::backend::BackendResult;
use crate::backend::v4l2_qcom::protocol;
use crate::backend::v4l2_qcom::state::{QcomCore, QcomVariant};
use crate::log_msg;
use crate::sys::signal;
use crate::sys::v4l2;

const IRIS_TRANSPORT_MODULE_PATH: &str = "/system/lib/modules/radio-iris-transport.ko";
const FIRMWARE_POLL_MAX_ATTEMPTS: usize = 600;
const DIRECT_READY_WAIT_MAX_ATTEMPTS: usize = 300;
const LEGACY_READY_WAIT_MAX_ATTEMPTS: usize = 100;
const RTC6226_TUNER_PROBE_MAX_ATTEMPTS: usize = 10;
const EVENT_THREAD_STOP_MAX_ATTEMPTS: usize = 100;
const EVENT_THREAD_STOP_POLL_US: u64 = 10_000;

/// Classifies the Qualcomm V4L2 bootstrap mode from pure probe inputs.
pub fn classify_v4l2_bootstrap_mode(
    fm_dl_service_state: &str,
    has_patch_downloader: bool,
) -> protocol::V4l2BootstrapMode {
    if fm_dl_service_state.is_empty() && !has_patch_downloader {
        protocol::V4l2BootstrapMode::Direct
    } else {
        protocol::V4l2BootstrapMode::FirmwareThenDirect
    }
}

impl QcomCore {
    pub(super) fn clear_direct_init_marker(&self) {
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

    fn start_event_thread(self: &Arc<Self>) -> bool {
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

    /// Interrupts blocking `VIDIOC_DQBUF` via `SIGUSR1` (`pthread_kill`), joins the event thread
    /// within a bounded wait, and closes `/dev/radio0`.
    pub(super) fn stop_event_thread(&self) -> bool {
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

    /// Selects direct vs. `fm_dl` firmware bootstrap (with automatic fallback to direct mode
    /// on timeout) and opens `/dev/radio0`.
    pub(super) fn open_device(&self) -> bool {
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

            if mode == protocol::V4l2BootstrapMode::Direct {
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

        // RTC6226 rejects VIDIOC_S_HW_FREQ_SEEK with EWOULDBLOCK on a
        // nonblocking fd. Clear O_NONBLOCK once before the event reader starts.
        if self.variant == QcomVariant::Rtc6226 {
            let Some(fd) = self.v4l2.fd() else {
                self.v4l2.close_device();
                return false;
            };
            let dev = &self.v4l2.dev;
            let result = dev.get_fd_flags(fd).and_then(|flags| {
                if flags & libc::O_NONBLOCK != 0 {
                    dev.set_fd_flags(fd, flags & !libc::O_NONBLOCK)?;
                }
                Ok(())
            });

            if let Err(err) = result {
                log_msg!(self.log, "open", "RTC6226 blocking mode failed {err}");
                self.v4l2.close_device();
                return false;
            }
        }

        self.sys.sleep_us(700_000);
        true
    }

    /// Queries `VIDIOC_QUERYCAP`, records `hw.fm.version` / `fm_qsoc_patches`, and brings up
    /// the receiver in RX state.
    pub(super) fn prepare_receiver(self: &Arc<Self>, config: &protocol::FmConfigData) -> bool {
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
        self.setup_receiver(config)
    }

    fn setup_receiver(self: &Arc<Self>, config: &protocol::FmConfigData) -> bool {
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

        self.disabled_notified.store(false, Ordering::Release);
        self.scan_muted.store(false, Ordering::Release);
        self.current_frequency_khz.store(0, Ordering::Release);
        self.trusted_pi.store(0, Ordering::Release);
        self.thread_running.store(true, Ordering::Release);

        if is_direct && !self.start_event_thread() {
            self.clear_direct_init_marker();
            return false;
        }

        if !self.apply_tuner_state(protocol::FmTunerState::Rx) {
            log_msg!(self.log, "setup", "set radio state failed");
            self.clear_direct_init_marker();
            self.stop_event_thread();
            return false;
        }

        if !self.wait_for_power_on_ready() {
            return false;
        }

        if !self.apply_mute(true) {
            log_msg!(self.log, "setup", "failed to mute receiver during setup");
            return false;
        }

        log_msg!(self.log, "setup", "emphasis={}", config.emphasis);

        if !self.apply_emphasis(config.emphasis) {
            log_msg!(self.log, "setup", "failed to change emphasis");
            return false;
        }

        log_msg!(self.log, "setup", "spacing={}", config.spacing as i32);

        if !self.apply_spacing(config.spacing) {
            log_msg!(self.log, "setup", "failed to change channel spacing");
            return false;
        }

        if !self.apply_antenna(config.antenna) {
            log_msg!(self.log, "setup", "failed to change antenna");
            return false;
        }

        if !is_direct {
            if !self.start_event_thread() {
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
            self.storage.lock().unwrap().state = protocol::FmTunerState::Rx;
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

    pub(super) fn disable_receiver(&self) -> bool {
        log_msg!(self.log, "disable", "requested");

        if !self.power_on_completed.load(Ordering::Acquire) {
            log_msg!(self.log, "disable", "already disabled");
            return false;
        }

        log_msg!(self.log, "disable", "setting radio state off");

        if !self.apply_tuner_state(protocol::FmTunerState::Off) {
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

    /// Tears down partial receiver state after any failure during `Backend::enable()`.
    pub(super) fn rollback_enable(&self, error: &'static str) -> BackendResult {
        self.enabled.store(false, Ordering::Release);

        if !self.disable_receiver() {
            self.apply_tuner_state(protocol::FmTunerState::Off);
        }

        self.stop_event_thread();
        Err(error)
    }
}
