use std::io;
use std::sync::atomic::Ordering;

use crate::backend::qcom_controls::{V4L2_CTRL_RDS_GROUP_MASK, log_qcom_rds_text};
use crate::backend::v4l2_base::freq_to_khz;
use crate::backend::v4l2_qcom::scan_state::V4l2ScanTerminal;
use crate::backend::v4l2_qcom::types::{self, FmTunerState, StereoMode};
use crate::backend::v4l2_qcom::{QcomCore, QcomVariant};
use crate::log_msg;
use crate::protocol::state::RadioStatePatch;
use crate::radio::rmssi::{format_frequency_list_khz, format_hex_dump};
use crate::rds::parser;
use crate::sys::signal;
use crate::sys::v4l2::{Rtc6226Fifo, V4L2_BUF_TYPE_PRIVATE, V4l2Tuner};

const V4L2_BUFFER_SIZE: usize = 256;

const TAVARUA_EVT_RADIO_READY: u8 = 0;
const TAVARUA_EVT_TUNE_SUCC: u8 = 1;
const TAVARUA_EVT_SEEK_COMPLETE: u8 = 2;
const TAVARUA_EVT_SCAN_NEXT: u8 = 3;
const TAVARUA_EVT_NEW_RAW_RDS: u8 = 4;
const TAVARUA_EVT_NEW_RT_RDS: u8 = 5;
const TAVARUA_EVT_NEW_PS_RDS: u8 = 6;
const TAVARUA_EVT_ERROR: u8 = 7;
const TAVARUA_EVT_BELOW_TH: u8 = 8;
const TAVARUA_EVT_ABOVE_TH: u8 = 9;
const TAVARUA_EVT_STEREO: u8 = 10;
const TAVARUA_EVT_MONO: u8 = 11;
const TAVARUA_EVT_RDS_AVAIL: u8 = 12;
const TAVARUA_EVT_RDS_NOT_AVAIL: u8 = 13;
const TAVARUA_EVT_NEW_SRCH_LIST: u8 = 14;
const TAVARUA_EVT_NEW_AF_LIST: u8 = 15;
const TAVARUA_EVT_RADIO_DISABLED: u8 = 18;
const TAVARUA_EVT_NEW_ODA: u8 = 19;
const TAVARUA_EVT_NEW_RT_PLUS: u8 = 20;
const TAVARUA_EVT_NEW_ERT: u8 = 21;

impl QcomCore {
    pub(crate) fn read_buffer(&self, buf: &mut [u8], index: usize) -> io::Result<usize> {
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

        if index == types::TAVARUA_BUF_EVENTS && !self.thread_running.load(Ordering::Acquire) {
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
                } else {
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

        if index == types::TAVARUA_BUF_EVENTS && !self.thread_running.load(Ordering::Acquire) {
            return Err(io::Error::from_raw_os_error(libc::EINTR));
        }

        let Some(fifo) = Rtc6226Fifo::from_index(index) else {
            log_msg!(
                self.log,
                "v4l2",
                "RTC6226 FIFO index={index} is unsupported by read() transport"
            );
            return Err(io::Error::from_raw_os_error(libc::EOPNOTSUPP));
        };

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

        let mut staging = [0u8; V4L2_BUFFER_SIZE];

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
                #[allow(unreachable_patterns)]
                if matches!(
                    err.raw_os_error(),
                    Some(libc::EAGAIN | libc::EWOULDBLOCK | libc::EINTR)
                ) {
                    return Ok(0);
                }

                log_msg!(
                    self.log,
                    "v4l2",
                    "RTC6226 FIFO read index={index} failed, errno={:?} ({err})",
                    err.raw_os_error()
                );
                Err(err)
            }
        }
    }

    fn on_stereo_mode_event(&self, is_stereo: bool) {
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
        self.storage.lock().unwrap().stereo_type = if is_stereo {
            StereoMode::Stereo
        } else {
            StereoMode::Mono
        };
        let mut patch = RadioStatePatch::empty();
        patch.stereo = Some(is_stereo);
        self.sink.send_radio_state_patch(&patch);
    }

    fn extract_program_service(&self) -> Option<(u16, u8, String)> {
        let mut buf = [0u8; V4L2_BUFFER_SIZE];
        let bytes = self.read_buffer(&mut buf, types::TAVARUA_BUF_PS_RDS).ok()?;

        if bytes < parser::RDS_TEXT_HEADER_SIZE {
            return None;
        }

        let parsed = parser::parse_rds_text_payload(
            &buf[..bytes],
            parser::RdsTextPayloadKind::ProgramService,
            parser::MAX_OUTPUT_TEXT_LEN,
        )?;
        log_qcom_rds_text(self.log, "ps", &buf[..bytes], &parsed);
        Some((parsed.pi, parsed.pty, parsed.text))
    }

    fn extract_radio_text(&self) -> Option<RadioStatePatch> {
        let mut buf = [0u8; V4L2_BUFFER_SIZE];
        let bytes = self.read_buffer(&mut buf, types::TAVARUA_BUF_RT_RDS).ok()?;

        if bytes < parser::RDS_TEXT_HEADER_SIZE {
            return None;
        }

        let parsed = parser::parse_rds_text_payload(
            &buf[..bytes],
            parser::RdsTextPayloadKind::RadioText,
            parser::MAX_OUTPUT_TEXT_LEN,
        )?;
        log_qcom_rds_text(self.log, "rt", &buf[..bytes], &parsed);

        let mut patch = RadioStatePatch::empty();
        let mut rt_plus = self.rt_plus.lock().unwrap();
        rt_plus.set_text_payload(&parsed);
        patch.apply_rt_plus_fields(rt_plus.fields());
        patch.rt = Some(parsed.text);
        Some(patch)
    }

    fn extract_raw_rds(&self) {
        let mut buf = [0u8; V4L2_BUFFER_SIZE];

        let Ok(bytes) = self.read_buffer(&mut buf, types::TAVARUA_BUF_RAW_RDS) else {
            log_msg!(self.log, "rds", "raw read failed");
            return;
        };

        if bytes == 0 {
            log_msg!(self.log, "rds", "raw read failed bytes=0");
            return;
        }

        let dump = format_hex_dump(&buf[..bytes], 32);
        log_msg!(
            self.log,
            "rds",
            "raw len={bytes} data={dump}{}",
            if bytes > 32 { " ..." } else { "" }
        );

        if let Some(country) = parser::parse_v4l2_raw_rds_ecc(&buf[..bytes]) {
            log_msg!(self.log, "rds", "ecc country={country}");
            let mut patch = RadioStatePatch::empty();
            patch.country = Some(country.to_owned());
            self.sink.send_radio_state_patch(&patch);
        }
    }

    fn extract_rt_plus(&self) {
        let mut buf = [0u8; V4L2_BUFFER_SIZE];

        let Ok(bytes) = self.read_buffer(&mut buf, types::TAVARUA_BUF_RT_PLUS) else {
            log_msg!(self.log, "rds", "rt+ read failed");
            return;
        };

        if bytes <= 1 {
            log_msg!(self.log, "rds", "rt+ read failed bytes={bytes}");
            return;
        }

        let dump = format_hex_dump(&buf[..bytes], 32);
        let payload_len = (buf[0] as usize).min(bytes);
        let rt_ert_flag = buf[1];
        log_msg!(
            self.log,
            "rds",
            "rt+ len={payload_len} rt_ert={rt_ert_flag} data={dump}{}",
            if bytes > 32 { " ..." } else { "" }
        );

        let parsed =
            parser::parse_rds_rt_plus_payload(&buf[..payload_len], parser::RdsRtPlusKind::V4l2Qcom);

        if let Some(parsed) = parsed {
            let mut rt_plus = self.rt_plus.lock().unwrap();
            let mut patch = RadioStatePatch::empty();

            if parsed.ert {
                log_msg!(
                    self.log,
                    "rds",
                    "rt+ tags belong to eRT (unsupported), ignoring ordinary RT slicing"
                );
                rt_plus.clear_tags();
            } else {
                rt_plus.set_tags(&parsed, false);
            }

            patch.apply_rt_plus_fields(rt_plus.fields());
            drop(rt_plus);
            self.sink.send_radio_state_patch(&patch);
        }
    }

    fn extract_ert(&self) {
        let mut buf = [0u8; V4L2_BUFFER_SIZE];

        let Ok(bytes) = self.read_buffer(&mut buf, types::TAVARUA_BUF_ERT) else {
            log_msg!(self.log, "rds", "ert read failed");
            return;
        };

        if bytes <= 3 {
            log_msg!(self.log, "rds", "ert read failed bytes={bytes}");
            return;
        }

        let dump = format_hex_dump(&buf[..bytes], 32);
        let text_len = (buf[0] as usize).min(bytes - 3);
        let text = String::from_utf8_lossy(&buf[3..3 + text_len]);
        log_msg!(
            self.log,
            "rds",
            "ert len={text_len} utf8={} formatting={} text=`{text}` data={dump}{}",
            buf[1],
            buf[2],
            if bytes > 32 { " ..." } else { "" }
        );
    }

    fn extract_rds_af_list(&self) -> Vec<i32> {
        let mut buf = [0u8; V4L2_BUFFER_SIZE];

        let Ok(bytes) = self.read_buffer(&mut buf, types::TAVARUA_BUF_AF_LIST) else {
            return Vec::new();
        };

        if bytes < 7 {
            return Vec::new();
        }

        let Some(af) = parser::parse_rds_af_payload(&buf[..bytes]) else {
            log_msg!(
                self.log,
                "af",
                "invalid list marker={} count={}",
                buf[4],
                buf[4]
            );
            return Vec::new();
        };

        log_msg!(
            self.log,
            "af",
            "parsed {} frequencies",
            af.frequencies_khz.len()
        );
        af.frequencies_khz
    }

    /// Currently unused by the active scan flow (`SCAN_NEXT` + `SEEK_COMPLETE`),
    /// kept as a hardware-tested parser in case search-list mode is re-enabled.
    fn extract_search_station_list(&self) -> Vec<u32> {
        let mut buf = [0u8; 100];
        let mut tuner = V4l2Tuner::default();
        let tuner_ok = self
            .v4l2
            .fd()
            .is_some_and(|fd| self.v4l2.dev.get_tuner(fd, &mut tuner).is_ok());

        let (mut lower_limit, mut upper_limit) = if tuner_ok {
            (freq_to_khz(tuner.rangelow), freq_to_khz(tuner.rangehigh))
        } else {
            (
                types::DEFAULT_LOWER_FREQUENCY_KHZ,
                types::DEFAULT_UPPER_FREQUENCY_KHZ,
            )
        };

        let limits_invalid = !(65_000..=types::DEFAULT_UPPER_FREQUENCY_KHZ).contains(&lower_limit)
            || upper_limit <= lower_limit
            || upper_limit > types::DEFAULT_UPPER_FREQUENCY_KHZ;

        if limits_invalid {
            log_msg!(
                self.log,
                "search",
                "invalid limits {lower_limit}-{upper_limit}, fallback to {}-{}",
                types::DEFAULT_LOWER_FREQUENCY_KHZ,
                types::DEFAULT_UPPER_FREQUENCY_KHZ
            );
            lower_limit = types::DEFAULT_LOWER_FREQUENCY_KHZ;
            upper_limit = types::DEFAULT_UPPER_FREQUENCY_KHZ;
        }

        let Ok(bytes) = self.read_buffer(&mut buf, types::TAVARUA_BUF_SEARCH_LIST) else {
            log_msg!(self.log, "search", "read station list failed");
            return Vec::new();
        };

        if bytes < 1 {
            log_msg!(self.log, "search", "read station list failed");
            return Vec::new();
        }

        let Some(stations) = parser::parse_rds_search_list_payload(
            &buf[..bytes],
            parser::RdsSearchListKind::AbsoluteChannels,
            0,
        ) else {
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

    pub(crate) fn event_thread_loop(&self) {
        signal::install_event_interrupt_handler();
        signal::unblock_event_interrupt_signal();
        *self.event_thread_id.lock().unwrap() = Some(signal::current_thread_handle());

        log_msg!(self.log, "event", "interrupt thread started");
        let mut buf = [0u8; V4L2_BUFFER_SIZE];

        while self.thread_running.load(Ordering::Acquire) {
            let bytes = match self.read_buffer(&mut buf, types::TAVARUA_BUF_EVENTS) {
                Ok(n) => n,
                Err(_) => {
                    self.scan_state.lock().unwrap().reset();
                    break;
                }
            };

            let mut stop_loop = false;

            for &event_code in &buf[..bytes] {
                match event_code {
                    TAVARUA_EVT_RADIO_READY => {
                        log_msg!(self.log, "event", "FM enabled");
                        self.storage.lock().unwrap().state = FmTunerState::Rx;
                        self.power_on_completed.store(true, Ordering::Release);
                    }
                    TAVARUA_EVT_RADIO_DISABLED => {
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
                        self.storage.lock().unwrap().state = FmTunerState::Off;
                        self.power_on_completed.store(false, Ordering::Release);
                        self.clear_direct_init_marker();
                        self.v4l2.close_device();
                        self.sink.send_native_event("disabled");
                        stop_loop = true;
                        break;
                    }
                    TAVARUA_EVT_TUNE_SUCC => {
                        let freq = self.receiver_get_tuned_frequency();
                        let (seek_completed, in_scan) = {
                            let mut scan = self.scan_state.lock().unwrap();
                            let completed = scan.on_tune(freq as i32);
                            (completed, scan.is_scan_in_progress())
                        };
                        self.rt_plus.lock().unwrap().reset();

                        log_msg!(self.log, "event", "tune frequency_khz={freq}");

                        if !in_scan {
                            let mut patch = RadioStatePatch::station_metadata_reset();
                            patch.frequency_khz = Some(freq as i32);
                            self.sink.send_radio_state_patch(&patch);
                        }

                        if seek_completed {
                            self.sink.send_native_event("seek_done");
                        }

                        if !self.command_search_busy() {
                            let _ = self.command_publish_metrics();
                        }
                    }
                    TAVARUA_EVT_SEEK_COMPLETE => {
                        let terminal = self.scan_state.lock().unwrap().on_seek_complete();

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
                    TAVARUA_EVT_SCAN_NEXT => {
                        let current_freq = self.receiver_get_tuned_frequency() as i32;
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
                    TAVARUA_EVT_NEW_RAW_RDS => {
                        log_msg!(self.log, "event", "raw_rds_available=1");
                        self.extract_raw_rds();
                    }
                    TAVARUA_EVT_NEW_RT_RDS => {
                        if let Some(patch) = self.extract_radio_text() {
                            self.sink.send_radio_state_patch(&patch);
                        } else {
                            log_msg!(self.log, "rds", "failed to extract RT");
                        }
                    }
                    TAVARUA_EVT_NEW_PS_RDS => {
                        if let Some((pi, pty, ps)) = self.extract_program_service() {
                            let mut patch = RadioStatePatch::empty();
                            patch.ps = Some(ps);
                            patch.pi = Some(format!("{pi:x}"));
                            patch.pty = Some(pty as i32);
                            self.sink.send_radio_state_patch(&patch);
                        } else {
                            log_msg!(self.log, "rds", "failed to extract PS");
                        }
                    }
                    TAVARUA_EVT_ERROR => {
                        log_msg!(self.log, "event", "driver error");
                        self.scan_state.lock().unwrap().reset();
                        self.unmute_after_scan();
                    }
                    TAVARUA_EVT_BELOW_TH => {
                        log_msg!(self.log, "event", "signal below threshold");
                    }
                    TAVARUA_EVT_ABOVE_TH => {
                        log_msg!(self.log, "event", "signal above threshold");
                    }
                    TAVARUA_EVT_STEREO => self.on_stereo_mode_event(true),
                    TAVARUA_EVT_MONO => self.on_stereo_mode_event(false),
                    TAVARUA_EVT_NEW_SRCH_LIST => {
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
                    TAVARUA_EVT_NEW_AF_LIST => {
                        let list = self.extract_rds_af_list();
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
                    TAVARUA_EVT_RDS_AVAIL => log_msg!(self.log, "event", "rds_sync=1"),
                    TAVARUA_EVT_RDS_NOT_AVAIL => log_msg!(self.log, "event", "rds_sync=0"),
                    TAVARUA_EVT_NEW_ODA => {
                        log_msg!(self.log, "event", "oda_available=1");
                        self.v4l2
                            .set_ctrl(V4L2_CTRL_RDS_GROUP_MASK, types::V4L2_QCOM_RDS_1A_GROUP_MASK);
                    }
                    TAVARUA_EVT_NEW_RT_PLUS => {
                        log_msg!(self.log, "event", "rt_plus_available=1");
                        self.extract_rt_plus();
                    }
                    TAVARUA_EVT_NEW_ERT => {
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
