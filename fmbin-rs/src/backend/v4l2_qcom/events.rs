//! V4L2 buffer transport (`VIDIOC_DQBUF` + RTC6226 FIFO `read()`) and async event loop for [`QcomCore`].

use std::io;
use std::sync::atomic::Ordering;

use crate::backend::qcom_controls::V4L2_CTRL_RDS_GROUP_MASK;
use crate::backend::v4l2_base::freq_to_khz;
use crate::backend::v4l2_qcom::protocol::{self, FmTunerState};
use crate::backend::v4l2_qcom::state::{QcomCore, QcomVariant, V4l2ScanTerminal};
use crate::log_msg;
use crate::protocol::state::RadioStatePatch;
use crate::radio::rmssi::format_frequency_list_khz;
use crate::rds::parser;
use crate::sys::signal;
use crate::sys::v4l2::{Rtc6226Fifo, V4L2_BUF_TYPE_PRIVATE, V4l2Tuner};

/// Backoff delay when `read_buffer` returns `Ok(0)` or `EAGAIN`/`EWOULDBLOCK`.
const EVENT_LOOP_RETRY_SLEEP_US: u64 = 10_000;

#[allow(unreachable_patterns)]
fn is_would_block_errno(errno: Option<i32>) -> bool {
    matches!(errno, Some(libc::EAGAIN | libc::EWOULDBLOCK))
}

#[allow(unreachable_patterns)]
fn is_transient_read_errno(errno: Option<i32>) -> bool {
    matches!(errno, Some(libc::EAGAIN | libc::EWOULDBLOCK | libc::EINTR))
}

impl QcomCore {
    /// Reads a private V4L2 buffer (`TAVARUA_BUF_*`) via `VIDIOC_DQBUF`, automatically falling
    /// back to RTC6226's FIFO-indexed `read()` transport on `ENOTTY`.
    pub(super) fn read_buffer(&self, buf: &mut [u8], index: usize) -> io::Result<usize> {
        match self.variant {
            QcomVariant::Iris => self.read_buffer_dqbuf(buf, index),
            QcomVariant::Rtc6226 => self.read_buffer_rtc6226(buf, index),
        }
    }

    fn read_buffer_dqbuf(&self, buf: &mut [u8], index: usize) -> io::Result<usize> {
        let Some(fd) = self.v4l2.fd() else {
            return Err(io::Error::from_raw_os_error(libc::EBADF));
        };

        if buf.is_empty() {
            return Err(io::Error::from_raw_os_error(libc::EINVAL));
        }

        if index == protocol::TAVARUA_BUF_EVENTS && !self.thread_running.load(Ordering::Acquire) {
            return Err(io::Error::from_raw_os_error(libc::EINTR));
        }

        let dqbuf_result = self
            .v4l2
            .dev
            .dqbuf(fd, V4L2_BUF_TYPE_PRIVATE, index as u32, buf);

        match dqbuf_result {
            Ok(bytes) => Ok(bytes),
            Err(err) => {
                if err.raw_os_error() == Some(libc::EMSGSIZE) {
                    log_msg!(
                        self.log,
                        "v4l2",
                        "DQBUF bytesused exceeds caller buffer={}",
                        buf.len()
                    );
                } else if !is_transient_read_errno(err.raw_os_error()) {
                    log_msg!(
                        self.log,
                        "v4l2",
                        "read buffer index=0x{index:x} failed, errno={:?} ({err})",
                        err.raw_os_error()
                    );
                }

                Err(err)
            }
        }
    }

    fn read_buffer_rtc6226(&self, buf: &mut [u8], index: usize) -> io::Result<usize> {
        let Some(fd) = self.v4l2.fd() else {
            return Err(io::Error::from_raw_os_error(libc::EBADF));
        };

        if buf.is_empty() {
            return Err(io::Error::from_raw_os_error(libc::EINVAL));
        }

        if index == protocol::TAVARUA_BUF_EVENTS && !self.thread_running.load(Ordering::Acquire) {
            return Err(io::Error::from_raw_os_error(libc::EINTR));
        }

        if !self.rtc6226_read_fallback.load(Ordering::Acquire) {
            match self.read_buffer_dqbuf(buf, index) {
                Ok(bytes) => return Ok(bytes),
                Err(err) if err.raw_os_error() == Some(libc::ENOTTY) => {
                    self.rtc6226_read_fallback.store(true, Ordering::Release);
                    log_msg!(
                        self.log,
                        "v4l2",
                        "VIDIOC_DQBUF returned ENOTTY; using RTC6226 FIFO read() transport"
                    );
                }
                Err(err) => return Err(err),
            }
        }

        let Some(fifo) = Rtc6226Fifo::from_index(index) else {
            log_msg!(
                self.log,
                "v4l2",
                "RTC6226 FIFO index={index} is unsupported by read() transport"
            );
            return Err(io::Error::from_raw_os_error(libc::EOPNOTSUPP));
        };

        let mut staging = [0u8; protocol::V4L2_BUFFER_SIZE];

        match self.v4l2.dev.read_rtc6226_fifo(fd, fifo, &mut staging) {
            Ok(0) => Ok(0),
            Ok(bytes) => {
                if bytes > staging.len() || bytes > buf.len() {
                    log_msg!(
                        self.log,
                        "v4l2",
                        "RTC6226 FIFO index={index} returned {bytes} bytes for caller buffer={}",
                        buf.len()
                    );
                    return Err(io::Error::from_raw_os_error(libc::EMSGSIZE));
                }

                buf[..bytes].copy_from_slice(&staging[..bytes]);
                log_msg!(
                    self.log,
                    "v4l2",
                    "RTC6226 FIFO read index={index} bytes={bytes}"
                );
                Ok(bytes)
            }
            Err(err) => {
                if !is_transient_read_errno(err.raw_os_error()) {
                    log_msg!(
                        self.log,
                        "v4l2",
                        "RTC6226 FIFO read index={index} failed, errno={:?} ({err})",
                        err.raw_os_error()
                    );
                }

                Err(err)
            }
        }
    }

    pub(super) fn on_tune_success(&self, freq: u32) {
        let (seek_completed, in_scan, refresh) = {
            let mut scan = self.scan_state.lock().unwrap();

            let refresh = self.variant == QcomVariant::Iris
                && freq > 0
                && !scan.busy()
                && !scan.tune_pending
                && scan.confirmed_khz == freq as i32;

            let completed = scan.on_tune(freq as i32);

            scan.confirmed_khz = freq as i32;

            if freq > 0 {
                self.current_frequency_khz
                    .store(freq as i32, Ordering::Release);
            }

            if !refresh {
                self.trusted_pi.store(0, Ordering::Release);
            }

            (completed, scan.is_scan_in_progress(), refresh)
        };

        log_msg!(self.log, "event", "tune frequency_khz={freq}");

        if !refresh {
            *self.sync_lost.lock().unwrap() = None;
            self.rt_plus.lock().unwrap().reset();

            if !in_scan {
                let mut patch = RadioStatePatch::station_metadata_reset();

                if freq > 0 || self.variant == QcomVariant::Rtc6226 {
                    patch.frequency_khz = Some(freq as i32);
                }

                self.sink.send_radio_state_patch(&patch);
            }
        }

        if seek_completed {
            self.sink.send_native_event("seek_done");
        }

        if !self.is_busy() {
            let _ = self.publish_metrics();
        }
    }

    pub(super) fn on_stereo_mode_event(&self, is_stereo: bool) {
        if self.variant == QcomVariant::Rtc6226 {
            log_msg!(
                self.log,
                "event",
                "RTC6226 {} mode event ignored; receive status comes from G_TUNER",
                if is_stereo { "stereo" } else { "mono" }
            );
            return;
        }

        log_msg!(self.log, "event", "stereo={}", i32::from(is_stereo));
        let mut patch = RadioStatePatch::empty();
        patch.stereo = Some(is_stereo);
        self.sink.send_radio_state_patch(&patch);
    }

    /// Currently unused by the active scan flow (`SCAN_NEXT` + `SEEK_COMPLETE`),
    /// kept as a hardware-tested parser in case search-list mode is re-enabled.
    pub(super) fn extract_search_station_list(&self) -> Vec<u32> {
        let mut buf = [0u8; protocol::V4L2_BUFFER_SIZE];
        let mut tuner = V4l2Tuner::default();
        let tuner_ok = self
            .v4l2
            .fd()
            .is_some_and(|fd| self.v4l2.dev.get_tuner(fd, &mut tuner).is_ok());

        let (mut lower_limit, mut upper_limit) = if tuner_ok {
            (freq_to_khz(tuner.rangelow), freq_to_khz(tuner.rangehigh))
        } else {
            (
                protocol::DEFAULT_LOWER_FREQUENCY_KHZ,
                protocol::DEFAULT_UPPER_FREQUENCY_KHZ,
            )
        };

        let limits_invalid = !(65_000..=protocol::DEFAULT_UPPER_FREQUENCY_KHZ)
            .contains(&lower_limit)
            || upper_limit <= lower_limit
            || upper_limit > protocol::DEFAULT_UPPER_FREQUENCY_KHZ;

        if limits_invalid {
            log_msg!(
                self.log,
                "search",
                "invalid limits {lower_limit}-{upper_limit}, fallback to {}-{}",
                protocol::DEFAULT_LOWER_FREQUENCY_KHZ,
                protocol::DEFAULT_UPPER_FREQUENCY_KHZ
            );
            lower_limit = protocol::DEFAULT_LOWER_FREQUENCY_KHZ;
            upper_limit = protocol::DEFAULT_UPPER_FREQUENCY_KHZ;
        }

        let Ok(bytes) = self.read_buffer(&mut buf, protocol::TAVARUA_BUF_SEARCH_LIST) else {
            log_msg!(self.log, "search", "read station list failed");
            return Vec::new();
        };

        if bytes < 1 {
            log_msg!(self.log, "search", "read station list failed");
            return Vec::new();
        }

        let (kind, base_khz) = match self.variant {
            QcomVariant::Rtc6226 => (
                parser::RdsSearchListKind::RelativeOffsets,
                lower_limit as i32,
            ),
            QcomVariant::Iris => (parser::RdsSearchListKind::AbsoluteChannels, 0),
        };

        let Some(stations) = parser::parse_rds_search_list_payload(&buf[..bytes], kind, base_khz)
        else {
            log_msg!(self.log, "search", "parse station list failed");
            return Vec::new();
        };

        let mut valid = Vec::new();

        for (i, &freq) in stations.frequencies_khz.iter().enumerate() {
            let f = freq as u32;

            if f < lower_limit || f > upper_limit {
                log_msg!(self.log, "search", "skip station[{i}]={f} out of range");
                continue;
            }

            valid.push(f);
        }

        valid
    }

    fn notify_disabled_once(&self) {
        if !self.disabled_notified.swap(true, Ordering::AcqRel) {
            self.sink.send_native_event("disabled");
        }
    }

    fn handle_fatal_event_read_error(&self, err: &io::Error) {
        log_msg!(
            self.log,
            "event",
            "fatal event read error, errno={:?} ({err}); disabling receiver",
            err.raw_os_error()
        );
        let was_scanning = {
            let mut scan = self.scan_state.lock().unwrap();
            let scanning = scan.is_scan_in_progress();
            scan.reset();
            scanning
        };
        self.unmute_after_scan();
        self.enabled.store(false, Ordering::Release);
        self.power_on_completed.store(false, Ordering::Release);
        self.current_frequency_khz.store(0, Ordering::Release);
        self.trusted_pi.store(0, Ordering::Release);
        self.spectrum_cancel.store(true, Ordering::Release);
        self.spectrum_tune_cond.notify_all();
        self.storage.lock().unwrap().state = FmTunerState::Off;
        self.clear_direct_init_marker();
        self.v4l2.close_device();
        self.thread_running.store(false, Ordering::Release);

        if was_scanning {
            self.sink.send_native_event("search_failed");
        }

        self.notify_disabled_once();
    }

    /// Background loop draining `TAVARUA_BUF_EVENTS` and dispatching tune, seek/scan,
    /// stereo, RDS, and disable notifications.
    pub(super) fn event_thread_loop(&self) {
        signal::install_event_interrupt_handler();
        signal::unblock_event_interrupt_signal();
        *self.event_thread_id.lock().unwrap() = Some(signal::current_thread_handle());

        log_msg!(self.log, "event", "interrupt thread started");
        let mut buf = [0u8; protocol::V4L2_BUFFER_SIZE];

        while self.thread_running.load(Ordering::Acquire) {
            let bytes = match self.read_buffer(&mut buf, protocol::TAVARUA_BUF_EVENTS) {
                Ok(0) => {
                    if !self.thread_running.load(Ordering::Acquire) {
                        break;
                    }

                    self.sys.sleep_us(EVENT_LOOP_RETRY_SLEEP_US);
                    continue;
                }
                Ok(n) => n,
                Err(err) if err.raw_os_error() == Some(libc::EINTR) => {
                    if self.thread_running.load(Ordering::Acquire) {
                        continue;
                    }

                    break;
                }
                Err(err) if is_would_block_errno(err.raw_os_error()) => {
                    if !self.thread_running.load(Ordering::Acquire) {
                        break;
                    }

                    self.sys.sleep_us(EVENT_LOOP_RETRY_SLEEP_US);
                    continue;
                }
                Err(err) => {
                    if self.thread_running.load(Ordering::Acquire) {
                        self.handle_fatal_event_read_error(&err);
                    } else {
                        self.scan_state.lock().unwrap().reset();
                    }

                    break;
                }
            };

            let mut stop_loop = false;

            for &event_code in &buf[..bytes] {
                if self.spectrum_active.load(Ordering::Acquire)
                    && event_code != protocol::TAVARUA_EVT_RADIO_READY
                    && event_code != protocol::TAVARUA_EVT_RADIO_DISABLED
                    && event_code != protocol::TAVARUA_EVT_TUNE_SUCC
                {
                    continue;
                }

                match event_code {
                    protocol::TAVARUA_EVT_RADIO_READY => {
                        log_msg!(self.log, "event", "FM enabled");
                        self.storage.lock().unwrap().state = FmTunerState::Rx;
                        self.power_on_completed.store(true, Ordering::Release);
                    }
                    protocol::TAVARUA_EVT_RADIO_DISABLED => {
                        let ignore_premature = self.variant == QcomVariant::Rtc6226
                            && !self.power_on_completed.load(Ordering::Acquire);

                        if ignore_premature {
                            log_msg!(
                                self.log,
                                "event",
                                "ignoring premature RADIO_DISABLED before initial RADIO_READY"
                            );
                            continue;
                        }

                        log_msg!(self.log, "event", "FM disabled");
                        self.scan_state.lock().unwrap().reset();
                        self.scan_muted.store(false, Ordering::Release);
                        self.enabled.store(false, Ordering::Release);
                        self.current_frequency_khz.store(0, Ordering::Release);
                        self.trusted_pi.store(0, Ordering::Release);
                        self.spectrum_cancel.store(true, Ordering::Release);
                        self.spectrum_tune_cond.notify_all();
                        self.storage.lock().unwrap().state = FmTunerState::Off;
                        self.power_on_completed.store(false, Ordering::Release);
                        self.clear_direct_init_marker();
                        self.v4l2.close_device();
                        self.notify_disabled_once();
                        stop_loop = true;
                        break;
                    }
                    protocol::TAVARUA_EVT_TUNE_SUCC => {
                        if self.spectrum_active.load(Ordering::Acquire) {
                            *self.spectrum_tune_seq.lock().unwrap() += 1;
                            self.spectrum_tune_cond.notify_all();
                            continue;
                        }

                        self.on_tune_success(self.read_frequency_khz());
                    }
                    protocol::TAVARUA_EVT_SEEK_COMPLETE => {
                        let terminal = self.finish_seek_or_scan();

                        match terminal {
                            V4l2ScanTerminal::Completed(freqs) => {
                                self.unmute_after_scan();
                                let formatted = format_frequency_list_khz(&freqs);
                                log_msg!(
                                    self.log,
                                    "search",
                                    "scan complete count={} frequencies_khz={formatted}",
                                    freqs.len()
                                );
                                self.sink.send_search_done(&freqs);
                            }
                            V4l2ScanTerminal::Cancelled => {
                                self.unmute_after_scan();
                                log_msg!(self.log, "search", "scan cancel complete");
                            }
                            V4l2ScanTerminal::None => {
                                log_msg!(
                                    self.log,
                                    "event",
                                    "seek operation complete, waiting for tune event"
                                );
                            }
                        }
                    }
                    protocol::TAVARUA_EVT_SCAN_NEXT => {
                        let current_freq = self.read_frequency_khz() as i32;
                        let (collected, progress) = {
                            let mut scan = self.scan_state.lock().unwrap();
                            let before = scan.station_count();
                            let collected = scan.on_scan_next(current_freq);
                            let after = scan.station_count();
                            (collected, (after > before).then_some(after))
                        };
                        log_msg!(
                            self.log,
                            "search",
                            "scan next frequency_khz={current_freq} collected_frequency_khz={collected}"
                        );

                        if let Some(count) = progress {
                            self.sink.send_search_progress(count);
                        }
                    }
                    protocol::TAVARUA_EVT_NEW_RAW_RDS => {
                        log_msg!(self.log, "event", "raw_rds_available=1");
                        self.extract_raw_rds();
                    }
                    protocol::TAVARUA_EVT_NEW_RT_RDS => {
                        if let Some(patch) = self.extract_radio_text() {
                            self.sink.send_radio_state_patch(&patch);
                        } else {
                            log_msg!(self.log, "rds", "failed to extract RT");
                        }
                    }
                    protocol::TAVARUA_EVT_NEW_PS_RDS => {
                        if let Some((pi, pty, ps)) = self.extract_program_service() {
                            let mut patch = self.patch_for_pi(pi);
                            patch.ps = Some(ps);
                            patch.pi = Some(format!("{pi:x}"));
                            patch.pty = Some(pty as i32);
                            self.sink.send_radio_state_patch(&patch);
                        } else {
                            log_msg!(self.log, "rds", "failed to extract PS");
                        }
                    }
                    protocol::TAVARUA_EVT_ERROR => {
                        log_msg!(self.log, "event", "driver error");
                        self.scan_state.lock().unwrap().reset();
                        self.unmute_after_scan();
                    }
                    protocol::TAVARUA_EVT_BELOW_TH => {
                        log_msg!(self.log, "event", "signal below threshold");
                    }
                    protocol::TAVARUA_EVT_ABOVE_TH => {
                        log_msg!(self.log, "event", "signal above threshold");
                    }
                    protocol::TAVARUA_EVT_STEREO => self.on_stereo_mode_event(true),
                    protocol::TAVARUA_EVT_MONO => self.on_stereo_mode_event(false),
                    protocol::TAVARUA_EVT_NEW_SRCH_LIST => {
                        log_msg!(self.log, "event", "search_list_available=1");
                        let list = self.extract_search_station_list();
                        let formatted = format_frequency_list_khz(&list);
                        log_msg!(
                            self.log,
                            "search",
                            "unexpected station-list result count={} frequencies_khz={formatted}",
                            list.len()
                        );
                    }
                    protocol::TAVARUA_EVT_NEW_AF_LIST => {
                        if let Some(list) = self.extract_rds_af_list() {
                            let formatted = format_frequency_list_khz(&list);
                            log_msg!(
                                self.log,
                                "af",
                                "result count={} frequencies_khz={formatted}",
                                list.len()
                            );
                            let mut patch = RadioStatePatch::empty();
                            patch.af_khz = Some(list);
                            self.sink.send_radio_state_patch(&patch);
                        }
                    }

                    protocol::TAVARUA_EVT_RDS_AVAIL => {
                        *self.sync_lost.lock().unwrap() = None;
                        log_msg!(self.log, "event", "rds_sync=1");
                    }

                    protocol::TAVARUA_EVT_RDS_NOT_AVAIL => {
                        if self.variant == QcomVariant::Iris && !self.is_busy() {
                            self.sync_lost
                                .lock()
                                .unwrap()
                                .get_or_insert_with(std::time::Instant::now);
                        }

                        log_msg!(self.log, "event", "rds_sync=0")
                    }
                    protocol::TAVARUA_EVT_NEW_ODA => {
                        log_msg!(self.log, "event", "oda_available=1");
                        if self.variant != QcomVariant::Rtc6226 {
                            self.v4l2.set_ctrl(
                                V4L2_CTRL_RDS_GROUP_MASK,
                                protocol::V4L2_QCOM_RDS_1A_GROUP_MASK,
                            );
                        }
                    }
                    protocol::TAVARUA_EVT_NEW_RT_PLUS => {
                        log_msg!(self.log, "event", "rt_plus_available=1");
                        self.extract_rt_plus();
                    }
                    protocol::TAVARUA_EVT_NEW_ERT => {
                        log_msg!(self.log, "event", "ert_available=1");
                        self.extract_ert();
                    }
                    other => log_msg!(self.log, "event", "unknown event={other}"),
                }
            }

            if stop_loop {
                self.thread_running.store(false, Ordering::Release);
                break;
            }
        }

        self.v4l2.close_device();
        self.event_thread_running.store(false, Ordering::Release);
        log_msg!(self.log, "event", "interrupt thread exited");
    }
}
