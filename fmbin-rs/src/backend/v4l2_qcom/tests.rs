use super::*;
use crate::backend::v4l2_base::{freq_to_khz, khz_to_freq};
use crate::protocol::state::RecordingEventSink;
use crate::sys::signal::ThreadHandle;
use crate::sys::v4l2::{self, V4l2Capability, V4l2Device};
use std::collections::{HashMap, VecDeque};
use std::io;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicUsize};
use std::time::Duration;

struct FakeQcomSysOps {
    mode: protocol::V4l2BootstrapMode,
    props: Mutex<HashMap<String, String>>,
    shell_rc: AtomicI32,
    shell_cmds: Mutex<Vec<String>>,
    sleep_calls: AtomicUsize,
    dev: Arc<FakeV4l2>,
}

impl FakeQcomSysOps {
    fn direct(dev: Arc<FakeV4l2>) -> Arc<Self> {
        Arc::new(Self {
            mode: protocol::V4l2BootstrapMode::Direct,
            props: Mutex::new(HashMap::new()),
            shell_rc: AtomicI32::new(0),
            shell_cmds: Mutex::new(Vec::new()),
            sleep_calls: AtomicUsize::new(0),
            dev,
        })
    }

    fn firmware(dev: Arc<FakeV4l2>, hw_fm_init: &str, shell_rc: i32) -> Arc<Self> {
        let mut props = HashMap::new();
        props.insert("hw.fm.init".into(), hw_fm_init.into());
        Arc::new(Self {
            mode: protocol::V4l2BootstrapMode::FirmwareThenDirect,
            props: Mutex::new(props),
            shell_rc: AtomicI32::new(shell_rc),
            shell_cmds: Mutex::new(Vec::new()),
            sleep_calls: AtomicUsize::new(0),
            dev,
        })
    }
}

impl QcomSysOps for FakeQcomSysOps {
    fn sleep_us(&self, usec: u64) {
        self.sleep_calls.fetch_add(1, Ordering::SeqCst);
        if usec <= 10_000 {
            thread::sleep(Duration::from_micros(200));
        }
    }

    fn read_prop(&self, name: &str) -> String {
        self.props
            .lock()
            .unwrap()
            .get(name)
            .cloned()
            .unwrap_or_default()
    }

    fn write_prop(&self, name: &str, value: &str) -> bool {
        let mut props = self.props.lock().unwrap();

        if name == "ctl.start" && value == "fm_dl" && self.shell_rc.load(Ordering::SeqCst) == 0 {
            props.insert("hw.fm.init".into(), "1".into());
        }

        props.insert(name.into(), value.into());
        true
    }

    fn file_exists(&self, _path: &str) -> bool {
        false
    }

    fn is_executable(&self, _path: &str) -> bool {
        false
    }

    fn run_shell(&self, cmd: &str) -> i32 {
        self.shell_cmds.lock().unwrap().push(cmd.into());
        self.shell_rc.load(Ordering::SeqCst)
    }

    fn select_bootstrap_mode(&self) -> protocol::V4l2BootstrapMode {
        self.mode
    }

    fn interrupt_event_thread(&self, _handle: ThreadHandle) {
        self.dev.wake_waiters();
    }
}

struct FakeV4l2 {
    tuners: Mutex<Vec<v4l2::V4l2Tuner>>,
    during_tune: Mutex<Option<Box<dyn FnOnce() + Send>>>,
    reject_tuner: AtomicBool,
    reject_region: AtomicBool,
    ctrls_written: Mutex<Vec<(u32, i32)>>,
    freq_writes_khz: Mutex<Vec<u32>>,
    freq_reads_khz: Mutex<VecDeque<u32>>,
    seeks: Mutex<Vec<v4l2::V4l2HwFreqSeek>>,
    events: Mutex<(VecDeque<io::Result<Vec<u8>>>, bool)>,
    events_cv: std::sync::Condvar,
    buffers: Mutex<HashMap<usize, VecDeque<io::Result<Vec<u8>>>>>,
    sinr_value: Mutex<Option<i32>>,
    soft: AtomicI32,
    force_soft: AtomicBool,
    reject_soft: AtomicBool,
    calls: Mutex<Vec<&'static str>>,
    tuner_signal: AtomicI32,
    tuner_rxsubchans: AtomicI32,
    fd_flags: AtomicI32,
    close_count: AtomicUsize,
    fail_get_fd_flags: AtomicBool,
    fail_set_fd_flags: AtomicBool,
    require_blocking_seek: AtomicBool,
    dqbuf_enotty: AtomicBool,
    fail_rds_on: AtomicBool,
    reject_dwell_zero: AtomicBool,
    reject_sinr_th: AtomicBool,
    auto_tune_event: AtomicBool,
    /// Simulates Qualcomm Iris kernel `radio-iris.c` cached `station_freq` + band-offset shift on `G_TUNER`.
    iris_band_shift_model: AtomicBool,
    iris_lower_khz: AtomicI32,
    iris_offset_khz: AtomicI32,
    iris_cached_freq_khz: AtomicI32,
}

impl FakeV4l2 {
    fn new() -> Arc<Self> {
        Arc::new(Self {
            tuners: Mutex::new(Vec::new()),
            during_tune: Mutex::new(None),
            reject_tuner: AtomicBool::new(false),
            reject_region: AtomicBool::new(false),
            ctrls_written: Mutex::new(Vec::new()),
            freq_writes_khz: Mutex::new(Vec::new()),
            freq_reads_khz: Mutex::new(VecDeque::new()),
            seeks: Mutex::new(Vec::new()),
            events: Mutex::new((VecDeque::new(), false)),
            events_cv: std::sync::Condvar::new(),
            buffers: Mutex::new(HashMap::new()),
            sinr_value: Mutex::new(Some(14)),
            soft: AtomicI32::new(1),
            force_soft: AtomicBool::new(false),
            reject_soft: AtomicBool::new(false),
            calls: Mutex::new(Vec::new()),
            tuner_signal: AtomicI32::new((-72i8) as u8 as i32),
            tuner_rxsubchans: AtomicI32::new(v4l2::V4L2_TUNER_SUB_STEREO as i32),
            fd_flags: AtomicI32::new(libc::O_RDWR | libc::O_NONBLOCK),
            close_count: AtomicUsize::new(0),
            fail_get_fd_flags: AtomicBool::new(false),
            fail_set_fd_flags: AtomicBool::new(false),
            require_blocking_seek: AtomicBool::new(false),
            dqbuf_enotty: AtomicBool::new(false),
            fail_rds_on: AtomicBool::new(false),
            reject_dwell_zero: AtomicBool::new(false),
            reject_sinr_th: AtomicBool::new(false),
            auto_tune_event: AtomicBool::new(false),
            iris_band_shift_model: AtomicBool::new(false),
            iris_lower_khz: AtomicI32::new(87_500),
            iris_offset_khz: AtomicI32::new(0),
            iris_cached_freq_khz: AtomicI32::new(87_500),
        })
    }

    fn push_event(&self, evt: io::Result<Vec<u8>>) {
        let mut guard = self.events.lock().unwrap();
        guard.0.push_back(evt);
        self.events_cv.notify_all();
    }

    fn push_buffer(&self, index: usize, payload: io::Result<Vec<u8>>) {
        self.buffers
            .lock()
            .unwrap()
            .entry(index)
            .or_default()
            .push_back(payload);
    }

    fn wake_waiters(&self) {
        let mut guard = self.events.lock().unwrap();
        guard.1 = true;
        self.events_cv.notify_all();
    }

    fn reset_waiters(&self) {
        let mut guard = self.events.lock().unwrap();
        guard.1 = false;
    }
}

impl V4l2Device for FakeV4l2 {
    fn open(&self, _path: &str) -> io::Result<i32> {
        self.fd_flags
            .store(libc::O_RDWR | libc::O_NONBLOCK, Ordering::SeqCst);
        self.reset_waiters();
        Ok(42)
    }

    fn close(&self, _fd: i32) {
        self.close_count.fetch_add(1, Ordering::SeqCst);
    }

    fn querycap(&self, _fd: i32) -> io::Result<V4l2Capability> {
        Ok(V4l2Capability {
            version: 0x040100,
            ..V4l2Capability::default()
        })
    }

    fn get_ctrl(&self, _fd: i32, id: u32) -> io::Result<i32> {
        if id == qcom_controls::V4L2_CTRL_SOFT_MUTE {
            let n = self.soft.load(Ordering::SeqCst);
            return if n < 0 {
                Err(io::Error::from_raw_os_error(libc::EINVAL))
            } else {
                Ok(n)
            };
        }

        if id == qcom_controls::V4L2_CTRL_IRIS_SINR {
            return self
                .sinr_value
                .lock()
                .unwrap()
                .ok_or_else(|| io::Error::from_raw_os_error(libc::EINVAL));
        }

        Ok(0)
    }

    fn set_ctrl(&self, _fd: i32, id: u32, value: i32) -> io::Result<()> {
        self.ctrls_written.lock().unwrap().push((id, value));

        match id {
            qcom_controls::V4L2_CTRL_STATE => self.calls.lock().unwrap().push("state"),
            0x009b_0971 => self.calls.lock().unwrap().push("tx"),
            v4l2::V4L2_CID_AUDIO_MUTE => {
                self.calls
                    .lock()
                    .unwrap()
                    .push(if value == 0 { "unmute" } else { "mute" });

                if self.force_soft.load(Ordering::SeqCst) {
                    self.soft.store(1, Ordering::SeqCst);
                }
            }

            qcom_controls::V4L2_CTRL_SOFT_MUTE => {
                if self.reject_soft.load(Ordering::SeqCst) {
                    return Err(io::Error::from_raw_os_error(libc::EINVAL));
                }

                self.soft.store(value, Ordering::SeqCst);
                self.calls.lock().unwrap().push("soft");
            }

            _ => {}
        }

        if id == qcom_controls::V4L2_CTRL_REGION && self.reject_region.load(Ordering::SeqCst) {
            return Err(io::Error::from_raw_os_error(libc::EIO));
        }

        if id == qcom_controls::V4L2_CTRL_RDS_ON && self.fail_rds_on.load(Ordering::SeqCst) {
            return Err(io::Error::from_raw_os_error(libc::EIO));
        }

        if id == qcom_controls::V4L2_CTRL_SCAN_DWELL
            && value == 0
            && self.reject_dwell_zero.load(Ordering::SeqCst)
        {
            return Err(io::Error::from_raw_os_error(libc::EINVAL));
        }

        if id == qcom_controls::V4L2_CTRL_SINR_THRESHOLD
            && self.reject_sinr_th.load(Ordering::SeqCst)
        {
            return Err(io::Error::from_raw_os_error(libc::EOPNOTSUPP));
        }

        Ok(())
    }

    fn get_tuner(&self, _fd: i32, tuner: &mut v4l2::V4l2Tuner) -> io::Result<()> {
        self.calls.lock().unwrap().push("probe");
        if self.iris_band_shift_model.load(Ordering::SeqCst) {
            let shifted = self.iris_lower_khz.load(Ordering::SeqCst)
                + self.iris_offset_khz.load(Ordering::SeqCst);
            self.iris_cached_freq_khz.store(shifted, Ordering::SeqCst);
        }
        tuner.signal = self.tuner_signal.load(Ordering::SeqCst);
        tuner.rxsubchans = self.tuner_rxsubchans.load(Ordering::SeqCst) as u32;
        tuner.rangelow = khz_to_freq(87_500);
        tuner.rangehigh = khz_to_freq(108_000);
        Ok(())
    }

    fn set_tuner(&self, _fd: i32, _tuner: &v4l2::V4l2Tuner) -> io::Result<()> {
        self.tuners.lock().unwrap().push(*_tuner);

        if self.reject_tuner.load(Ordering::SeqCst) {
            return Err(io::Error::from_raw_os_error(libc::EIO));
        }

        if self.iris_band_shift_model.load(Ordering::SeqCst) {
            self.iris_lower_khz
                .store(freq_to_khz(_tuner.rangelow) as i32, Ordering::SeqCst);
        }

        Ok(())
    }

    fn get_frequency(&self, _fd: i32, freq: &mut v4l2::V4l2Frequency) -> io::Result<()> {
        if self.iris_band_shift_model.load(Ordering::SeqCst) {
            freq.frequency = khz_to_freq(self.iris_cached_freq_khz.load(Ordering::SeqCst) as u32);
            return Ok(());
        }
        freq.frequency = khz_to_freq(
            self.freq_reads_khz
                .lock()
                .unwrap()
                .pop_front()
                .unwrap_or(101_100),
        );
        Ok(())
    }

    fn set_frequency(&self, _fd: i32, freq: &v4l2::V4l2Frequency) -> io::Result<()> {
        let khz = freq_to_khz(freq.frequency);
        self.freq_writes_khz.lock().unwrap().push(khz);

        if self.iris_band_shift_model.load(Ordering::SeqCst) {
            let lower = self.iris_lower_khz.load(Ordering::SeqCst);
            self.iris_offset_khz
                .store(khz as i32 - lower, Ordering::SeqCst);
            self.iris_cached_freq_khz
                .store(khz as i32, Ordering::SeqCst);
        }

        if let Some(callback) = self.during_tune.lock().unwrap().take() {
            callback();
        }

        if self.auto_tune_event.load(Ordering::SeqCst) {
            self.push_event(Ok(vec![1])); // TAVARUA_EVT_TUNE_SUCC
        }

        Ok(())
    }

    fn hw_freq_seek(&self, _fd: i32, seek: &v4l2::V4l2HwFreqSeek) -> io::Result<()> {
        if self.require_blocking_seek.load(Ordering::SeqCst)
            && self.fd_flags.load(Ordering::SeqCst) & libc::O_NONBLOCK != 0
        {
            return Err(io::Error::from_raw_os_error(libc::EWOULDBLOCK));
        }

        self.seeks.lock().unwrap().push(*seek);
        Ok(())
    }

    fn dqbuf(&self, _fd: i32, _buf_type: u32, index: u32, dst: &mut [u8]) -> io::Result<usize> {
        if self.dqbuf_enotty.load(Ordering::SeqCst) {
            return Err(io::Error::from_raw_os_error(libc::ENOTTY));
        }

        if index as usize != protocol::TAVARUA_BUF_EVENTS {
            let next = self
                .buffers
                .lock()
                .unwrap()
                .get_mut(&(index as usize))
                .and_then(VecDeque::pop_front);
            return match next {
                Some(Ok(bytes)) => {
                    if bytes.len() > dst.len() {
                        return Err(io::Error::from_raw_os_error(libc::EMSGSIZE));
                    }
                    dst[..bytes.len()].copy_from_slice(&bytes);
                    Ok(bytes.len())
                }
                Some(Err(e)) => Err(e),
                None => Err(io::Error::from_raw_os_error(libc::EAGAIN)),
            };
        }

        let mut guard = self.events.lock().unwrap();

        while guard.0.is_empty() && !guard.1 {
            guard = self.events_cv.wait(guard).unwrap();
        }

        match guard.0.pop_front() {
            Some(Ok(bytes)) => {
                if bytes.first() == Some(&protocol::TAVARUA_EVT_RADIO_READY) {
                    self.calls.lock().unwrap().push("ready");
                }

                if bytes.len() > dst.len() {
                    return Err(io::Error::from_raw_os_error(libc::EMSGSIZE));
                }
                dst[..bytes.len()].copy_from_slice(&bytes);
                Ok(bytes.len())
            }
            Some(Err(e)) => Err(e),
            None => Err(io::Error::from_raw_os_error(libc::EINTR)),
        }
    }

    fn read_bytes(&self, _fd: i32, _dst: &mut [u8]) -> io::Result<usize> {
        Ok(0)
    }

    fn read_rtc6226_fifo(
        &self,
        _fd: i32,
        fifo: v4l2::Rtc6226Fifo,
        dst: &mut [u8; 256],
    ) -> io::Result<usize> {
        let index = fifo.as_selector();
        if index != protocol::TAVARUA_BUF_EVENTS {
            let next = self
                .buffers
                .lock()
                .unwrap()
                .get_mut(&index)
                .and_then(VecDeque::pop_front);
            return match next {
                Some(Ok(bytes)) => {
                    if bytes.len() > dst.len() {
                        return Ok(bytes.len());
                    }
                    dst[..bytes.len()].copy_from_slice(&bytes);
                    Ok(bytes.len())
                }
                Some(Err(e)) => Err(e),
                None => Err(io::Error::from_raw_os_error(libc::EAGAIN)),
            };
        }

        let mut guard = self.events.lock().unwrap();

        while guard.0.is_empty() && !guard.1 {
            guard = self.events_cv.wait(guard).unwrap();
        }

        match guard.0.pop_front() {
            Some(Ok(bytes)) => {
                if bytes.len() > dst.len() {
                    return Ok(bytes.len());
                }
                dst[..bytes.len()].copy_from_slice(&bytes);
                Ok(bytes.len())
            }
            Some(Err(e)) => Err(e),
            None => Err(io::Error::from_raw_os_error(libc::EINTR)),
        }
    }

    fn get_fd_flags(&self, _fd: i32) -> io::Result<i32> {
        if self.fail_get_fd_flags.load(Ordering::SeqCst) {
            return Err(io::Error::from_raw_os_error(libc::EIO));
        }

        Ok(self.fd_flags.load(Ordering::SeqCst))
    }

    fn set_fd_flags(&self, _fd: i32, flags: i32) -> io::Result<()> {
        if self.fail_set_fd_flags.load(Ordering::SeqCst) {
            return Err(io::Error::from_raw_os_error(libc::EINVAL));
        }

        self.fd_flags.store(flags, Ordering::SeqCst);
        Ok(())
    }

    fn poll_readable(&self, _fd: i32, _timeout_ms: i32) -> io::Result<bool> {
        Ok(false)
    }
}

#[test]
fn classifies_bootstrap_modes() {
    assert_eq!(
        classify_v4l2_bootstrap_mode("", false),
        protocol::V4l2BootstrapMode::Direct
    );
    assert_eq!(
        classify_v4l2_bootstrap_mode("stopped", false),
        protocol::V4l2BootstrapMode::FirmwareThenDirect
    );
    assert_eq!(
        classify_v4l2_bootstrap_mode("", true),
        protocol::V4l2BootstrapMode::FirmwareThenDirect
    );
}

#[test]
fn direct_enable_preserves_rds_before_band_and_switches_sinr_to_rmssi() {
    let dev = FakeV4l2::new();
    dev.push_event(Ok(vec![0])); // RADIO_READY
    let sink = RecordingEventSink::new();
    let sys = FakeQcomSysOps::direct(dev.clone());
    let backend = V4l2QcomBackend::with_deps(QcomVariant::Iris, dev.clone(), sink.clone(), sys);

    let cfg = StartupConfig {
        frequency_khz: 101_100,
        region: StartupRegion::Europe,
        spacing_khz: 100,
        stereo: StereoMode::Auto,
        soft_mute: true,
        antenna: 0,
        auto_af: true,
    };
    assert_eq!(
        backend.enable(&StartupConfig {
            stereo: StereoMode::PreferStereo,
            ..cfg
        }),
        Err("ERR_UNSUPPORTED")
    );
    backend.enable(&cfg).unwrap();
    assert_eq!(
        backend.set_stereo(StereoMode::PreferStereo),
        Err("ERR_UNSUPPORTED")
    );
    assert!(backend.is_event_thread_started());

    // Verify RDS_ON precedes REGION and unmute (AUDIO_MUTE=0) is last.
    let ctrls = dev.ctrls_written.lock().unwrap().clone();
    let rds_pos = ctrls
        .iter()
        .position(|&(id, _)| id == qcom_controls::V4L2_CTRL_RDS_ON)
        .unwrap();
    let region_pos = ctrls
        .iter()
        .position(|&(id, _)| id == qcom_controls::V4L2_CTRL_REGION)
        .unwrap();
    assert!(
        rds_pos < region_pos,
        "RDS_ON must precede REGION: {ctrls:?}"
    );
    assert_eq!(ctrls.last(), Some(&(v4l2::V4L2_CID_AUDIO_MUTE, 0)));

    // Metric polling: normal mode polls SINR only (1 ioctl); extended mode polls SINR + RMSSI;
    // when SINR becomes unsupported, falls back to RMSSI and clears SINR.
    backend.clear_metric_settle_for_test();
    assert!(backend.request_signal_metric());
    backend.set_extended_signal_info(true);
    assert!(backend.request_signal_metric());
    *dev.sinr_value.lock().unwrap() = None;
    assert!(backend.request_signal_metric());

    let lines = sink.take_lines();
    assert!(
        lines.contains(&r#"{"type":"state","sinr":14}"#.to_owned()),
        "lines={lines:?}"
    );
    assert!(
        lines.contains(&r#"{"type":"state","rmssi":-72}"#.to_owned()),
        "lines={lines:?}"
    );
    assert!(
        lines.contains(&r#"{"type":"state","sinr":null}"#.to_owned()),
        "lines={lines:?}"
    );

    backend.shutdown();
    assert!(!backend.is_event_thread_started());
}

#[test]
fn firmware_fallback_to_direct_and_rollback_on_rds_error() {
    let dev = FakeV4l2::new();
    dev.fail_rds_on.store(true, Ordering::SeqCst);
    dev.push_event(Ok(vec![0]));
    let sink = RecordingEventSink::new();
    let sys = FakeQcomSysOps::firmware(dev.clone(), "0", 1);
    let backend = V4l2QcomBackend::with_deps(QcomVariant::Iris, dev.clone(), sink, sys);

    let cfg = StartupConfig {
        frequency_khz: 90_000,
        region: StartupRegion::Europe,
        spacing_khz: 100,
        stereo: StereoMode::Auto,
        soft_mute: true,
        antenna: 0,
        auto_af: false,
    };
    assert_eq!(backend.enable(&cfg), Err(ERR_FAILED));
    assert!(backend.core.direct_v4l2_transport.load(Ordering::Acquire));
    assert!(!backend.is_event_thread_started());
}

#[test]
fn rtc6226_switches_to_fifo_read_on_enotty_and_reports_rxsubchans_stereo() {
    let dev = FakeV4l2::new();
    dev.dqbuf_enotty.store(true, Ordering::SeqCst);
    dev.push_event(Ok(vec![0])); // RADIO_READY over FIFO read()
    let sink = RecordingEventSink::new();
    let sys = FakeQcomSysOps::direct(dev.clone());
    let backend = V4l2QcomBackend::with_deps(QcomVariant::Rtc6226, dev.clone(), sink.clone(), sys);

    let cfg = StartupConfig {
        frequency_khz: 98_500,
        region: StartupRegion::Europe,
        spacing_khz: 100,
        stereo: StereoMode::Auto,
        soft_mute: true,
        antenna: 0,
        auto_af: false,
    };
    backend.enable(&cfg).unwrap();
    backend
        .set_signal_threshold(SignalThreshold::Strong)
        .unwrap();
    assert!(
        dev.ctrls_written
            .lock()
            .unwrap()
            .contains(&(qcom_controls::V4L2_CTRL_SIGNAL_THRESHOLD, 16))
    );

    backend.clear_metric_settle_for_test();
    assert!(backend.request_signal_metric());
    dev.tuner_rxsubchans.store(0, Ordering::SeqCst);
    assert!(backend.request_signal_metric());

    let lines = sink.take_lines();
    assert!(
        lines.contains(&r#"{"type":"state","stereo":true}"#.to_owned()),
        "lines={lines:?}"
    );
    assert!(
        lines.contains(&r#"{"type":"state","rmssi":-72}"#.to_owned()),
        "lines={lines:?}"
    );
    assert!(
        lines.contains(&r#"{"type":"state","stereo":false}"#.to_owned()),
        "lines={lines:?}"
    );

    backend.shutdown();
}

#[test]
fn rtc6226_rejects_unsupported_fifo_indices_before_syscall() {
    // Closed FFI selector enum rejects invalid / out-of-range indices before reaching libc::read.
    assert_eq!(v4l2::Rtc6226Fifo::from_index(0), None);
    assert_eq!(v4l2::Rtc6226Fifo::from_index(6), None);
    assert_eq!(v4l2::Rtc6226Fifo::from_index(257), None);
    assert_eq!(v4l2::Rtc6226Fifo::from_index(usize::MAX), None);
    assert_eq!(
        v4l2::Rtc6226Fifo::from_index(protocol::TAVARUA_BUF_EVENTS),
        Some(v4l2::Rtc6226Fifo::Events)
    );

    let dev = FakeV4l2::new();
    let sink = RecordingEventSink::new();
    let sys = FakeQcomSysOps::direct(dev.clone());
    let backend = V4l2QcomBackend::with_deps(QcomVariant::Rtc6226, dev, sink, sys);
    backend.init().unwrap();
    backend
        .core
        .rtc6226_read_fallback
        .store(true, Ordering::SeqCst);

    let mut buf = [0u8; 64];
    let err_zero = backend
        .core
        .read_buffer(&mut buf, protocol::TAVARUA_BUF_SEARCH_LIST)
        .unwrap_err();
    assert_eq!(err_zero.raw_os_error(), Some(libc::EOPNOTSUPP));

    let err_huge = backend.core.read_buffer(&mut buf, 999).unwrap_err();
    assert_eq!(err_huge.raw_os_error(), Some(libc::EOPNOTSUPP));

    backend.shutdown();
}

#[test]
fn only_rtc6226_collects_a_final_unpaired_tune_at_the_lower_edge() {
    use QcomVariant::{Iris, Rtc6226};
    use StartupRegion::{Europe, JapanWide};
    use protocol::{TAVARUA_EVT_SCAN_NEXT, TAVARUA_EVT_SEEK_COMPLETE, TAVARUA_EVT_TUNE_SUCC};

    for (variant, region, first, last_tune, expected) in [
        (
            Rtc6226,
            Europe,
            Some(98_500),
            Some(87_500),
            vec![87_500, 98_500],
        ),
        (Rtc6226, Europe, Some(98_500), None, vec![98_500]),
        (Rtc6226, Europe, None, None, vec![]),
        (Rtc6226, Europe, None, Some(87_500), vec![87_500]),
        (Rtc6226, Europe, None, Some(108_000), vec![]),
        (Rtc6226, JapanWide, None, Some(76_000), vec![76_000]),
        (Iris, Europe, Some(98_500), Some(87_500), vec![98_500]),
    ] {
        let dev = FakeV4l2::new();
        dev.push_event(Ok(vec![protocol::TAVARUA_EVT_RADIO_READY]));
        let sink = RecordingEventSink::new();
        let sys = FakeQcomSysOps::direct(dev.clone());
        let backend = V4l2QcomBackend::with_deps(variant, dev.clone(), sink.clone(), sys);
        backend
            .enable(&StartupConfig {
                frequency_khz: 90_000,
                region,
                spacing_khz: 100,
                stereo: StereoMode::Auto,
                soft_mute: true,
                antenna: 0,
                auto_af: false,
            })
            .unwrap();
        backend.search().unwrap();

        // TUNE_SUCC reads the tuned frequency, SCAN_NEXT reads it again as fallback.
        let upper = get_region_profile(region).upper_frequency_khz;
        let mut events = vec![TAVARUA_EVT_TUNE_SUCC];
        let mut reads = VecDeque::from([upper]);
        if let Some(freq) = first {
            reads.extend([freq, freq]);
            events.extend([TAVARUA_EVT_TUNE_SUCC, TAVARUA_EVT_SCAN_NEXT]);
        }
        if let Some(freq) = last_tune {
            reads.push_back(freq);
            events.push(TAVARUA_EVT_TUNE_SUCC);
        }
        events.push(TAVARUA_EVT_SEEK_COMPLETE);
        *dev.freq_reads_khz.lock().unwrap() = reads;
        dev.push_event(Ok(events));

        let done = crate::protocol::json::build_search_done_json(&expected);
        for _ in 0..100 {
            if sink.lines().iter().any(|line| line.contains("search_done")) {
                break;
            }
            thread::sleep(Duration::from_millis(5));
        }
        let lines = sink.take_lines();
        backend.shutdown();
        assert!(
            lines.contains(&done),
            "{variant:?} {region:?} {last_tune:?}: {lines:?}"
        );
    }
}

#[test]
fn search_starts_from_region_upper_edge_with_wrap_around() {
    let dev = FakeV4l2::new();
    dev.push_event(Ok(vec![0])); // RADIO_READY
    let sink = RecordingEventSink::new();
    let sys = FakeQcomSysOps::direct(dev.clone());
    let backend = V4l2QcomBackend::with_deps(QcomVariant::Iris, dev.clone(), sink, sys);

    let cfg = StartupConfig {
        frequency_khz: 98_500,
        region: StartupRegion::Europe,
        spacing_khz: 100,
        stereo: StereoMode::Auto,
        soft_mute: true,
        antenna: 0,
        auto_af: false,
    };
    backend.enable(&cfg).unwrap();
    dev.ctrls_written.lock().unwrap().clear();
    dev.freq_writes_khz.lock().unwrap().clear();
    dev.seeks.lock().unwrap().clear();

    backend.search().unwrap();
    assert_eq!(*dev.freq_writes_khz.lock().unwrap(), vec![108_000]);
    let ctrls = dev.ctrls_written.lock().unwrap().clone();
    assert!(ctrls.contains(&(
        v4l2::V4L2_CID_AUDIO_MUTE,
        protocol::MuteMode::MuteBoth as i32
    )));
    assert!(ctrls.contains(&(qcom_controls::V4L2_CTRL_SCAN_DWELL, 0)));
    let seeks = dev.seeks.lock().unwrap();
    assert_eq!(seeks.len(), 1);
    assert_eq!(seeks[0].seek_upward, 1);
    assert_eq!(seeks[0].wrap_around, 1);
    drop(seeks);

    // SEEK_COMPLETE unmutes the receiver after scan finishes.
    dev.ctrls_written.lock().unwrap().clear();
    dev.push_event(Ok(vec![2])); // TAVARUA_EVT_SEEK_COMPLETE
    for _ in 0..50 {
        if !backend.core.scan_muted.load(Ordering::Acquire) {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    assert!(!backend.core.scan_muted.load(Ordering::Acquire));
    assert!(
        dev.ctrls_written
            .lock()
            .unwrap()
            .contains(&(v4l2::V4L2_CID_AUDIO_MUTE, protocol::MuteMode::NoMute as i32))
    );

    // Switch to Japan region (upper edge 95000 kHz) and verify dwell=0 -> dwell=1 fallback.
    backend.set_region(StartupRegion::Japan).unwrap();
    dev.reject_dwell_zero.store(true, Ordering::SeqCst);
    dev.ctrls_written.lock().unwrap().clear();
    dev.freq_writes_khz.lock().unwrap().clear();
    dev.seeks.lock().unwrap().clear();

    backend.search().unwrap();
    assert_eq!(*dev.freq_writes_khz.lock().unwrap(), vec![95_000]);
    let ctrls = dev.ctrls_written.lock().unwrap().clone();
    assert!(ctrls.contains(&(qcom_controls::V4L2_CTRL_SCAN_DWELL, 0)));
    assert!(ctrls.contains(&(qcom_controls::V4L2_CTRL_SCAN_DWELL, 1)));

    backend.shutdown();
}

#[test]
fn spectrum_sweeps_50khz_and_restores_spacing_and_mute() {
    let dev = FakeV4l2::new();
    dev.push_event(Ok(vec![0])); // RADIO_READY
    let sink = RecordingEventSink::new();
    let sys = FakeQcomSysOps::direct(dev.clone());
    let backend = V4l2QcomBackend::with_deps(QcomVariant::Iris, dev.clone(), sink.clone(), sys);
    backend.set_spectrum_timing_for_test(0, 0);

    let cfg = StartupConfig {
        frequency_khz: 101_100,
        region: StartupRegion::Japan, // 76000..95000 kHz -> 381 points
        spacing_khz: 100,
        stereo: StereoMode::Auto,
        soft_mute: false,
        antenna: 0,
        auto_af: false,
    };
    backend.enable(&cfg).unwrap();
    dev.force_soft.store(true, Ordering::SeqCst);
    dev.auto_tune_event.store(true, Ordering::SeqCst);
    dev.ctrls_written.lock().unwrap().clear();
    dev.freq_writes_khz.lock().unwrap().clear();
    sink.take_lines();

    backend.start_spectrum().unwrap();
    for _ in 0..400 {
        if !backend.core.spectrum_active.load(Ordering::Acquire) {
            break;
        }
        thread::sleep(Duration::from_millis(5));
    }
    assert!(!backend.core.spectrum_active.load(Ordering::Acquire));

    let lines = sink.take_lines();
    let points: Vec<&String> = lines
        .iter()
        .filter(|l| l.contains(r#""type":"spectrum_point""#))
        .collect();
    assert_eq!(points.len(), 381);
    assert!(
        points[0].contains(r#""frequency":76000,"rmssi":-72,"sinr":14"#),
        "first point={}",
        points[0]
    );
    assert!(
        lines
            .iter()
            .any(|l| l.contains(r#"{"type":"spectrum_done","cancelled":false}"#))
    );

    // Restores original frequency (101100 kHz), spacing (100 kHz), and unmute.
    assert_eq!(
        dev.freq_writes_khz.lock().unwrap().last().copied(),
        Some(101_100)
    );
    let ctrls = dev.ctrls_written.lock().unwrap().clone();
    assert!(ctrls.contains(&(
        qcom_controls::V4L2_CTRL_CHANNEL_SPACING,
        protocol::ChannelSpace::Space50Khz as i32
    )));
    assert_eq!(
        ctrls
            .iter()
            .rev()
            .find(|(id, _)| *id == qcom_controls::V4L2_CTRL_CHANNEL_SPACING)
            .map(|(_, v)| *v),
        Some(protocol::ChannelSpace::Space100Khz as i32)
    );
    assert_eq!(
        ctrls
            .iter()
            .rev()
            .find(|(id, _)| *id == v4l2::V4L2_CID_AUDIO_MUTE)
            .map(|(_, v)| *v),
        Some(protocol::MuteMode::NoMute as i32)
    );

    assert_eq!(dev.soft.load(Ordering::SeqCst), 0);
    backend.shutdown();
}

#[test]
fn rtc6226_spectrum_does_not_publish_or_mutate_stereo_state() {
    let dev = FakeV4l2::new();
    let sink = RecordingEventSink::new();
    let sys = FakeQcomSysOps::direct(dev.clone());
    let backend = V4l2QcomBackend::with_deps(QcomVariant::Rtc6226, dev.clone(), sink.clone(), sys);
    backend.set_spectrum_timing_for_test(0, 0);

    let cfg = StartupConfig {
        frequency_khz: 82_500,
        region: StartupRegion::Japan,
        spacing_khz: 100,
        stereo: StereoMode::Auto,
        soft_mute: true,
        antenna: 0,
        auto_af: false,
    };
    backend.enable(&cfg).unwrap();
    backend.clear_metric_settle_for_test();
    assert!(backend.request_signal_metric());
    assert_eq!(
        backend.core.rtc6226_reported_stereo.load(Ordering::Acquire),
        1
    );

    // Flip tuner rxsubchans to mono (no STEREO bit) during spectrum sweep; neither cache nor UI stereo may change.
    dev.tuner_rxsubchans.store(0, Ordering::SeqCst);
    dev.auto_tune_event.store(true, Ordering::SeqCst);
    sink.take_lines();

    backend.start_spectrum().unwrap();
    for _ in 0..400 {
        if !backend.core.spectrum_active.load(Ordering::Acquire) {
            break;
        }
        thread::sleep(Duration::from_millis(5));
    }
    assert!(!backend.core.spectrum_active.load(Ordering::Acquire));

    let lines = sink.take_lines();
    assert!(
        !lines.iter().any(|l| l.contains(r#""stereo""#)),
        "RTC6226 spectrum sweep must not emit stereo patches: {lines:?}"
    );
    assert_eq!(
        backend.core.rtc6226_reported_stereo.load(Ordering::Acquire),
        1
    );

    backend.shutdown();
}

#[test]
fn iris_signal_threshold_prefers_sinr_and_falls_back_to_legacy_signal_th() {
    let dev = FakeV4l2::new();
    dev.push_event(Ok(vec![0])); // RADIO_READY
    let sink = RecordingEventSink::new();
    let sys = FakeQcomSysOps::direct(dev.clone());
    let backend = V4l2QcomBackend::with_deps(QcomVariant::Iris, dev.clone(), sink, sys);

    let cfg = StartupConfig {
        frequency_khz: 98_500,
        region: StartupRegion::Europe,
        spacing_khz: 100,
        stereo: StereoMode::Auto,
        soft_mute: true,
        antenna: 0,
        auto_af: false,
    };
    backend.enable(&cfg).unwrap();
    dev.ctrls_written.lock().unwrap().clear();

    // On Iris, SINR_THRESHOLD succeeds immediately without touching legacy SIGNAL_TH.
    backend
        .set_signal_threshold(SignalThreshold::VeryStrong)
        .unwrap();
    assert_eq!(
        *dev.ctrls_written.lock().unwrap(),
        vec![(qcom_controls::V4L2_CTRL_SINR_THRESHOLD, 16)]
    );

    // On legacy Tavarua where SINR_THRESHOLD is unsupported, fall back to SIGNAL_TH.
    dev.reject_sinr_th.store(true, Ordering::SeqCst);
    dev.ctrls_written.lock().unwrap().clear();
    backend
        .set_signal_threshold(SignalThreshold::Strong)
        .unwrap();
    assert_eq!(
        *dev.ctrls_written.lock().unwrap(),
        vec![
            (qcom_controls::V4L2_CTRL_SINR_THRESHOLD, 8),
            (qcom_controls::V4L2_CTRL_SIGNAL_THRESHOLD, 2),
        ]
    );

    backend.shutdown();
}

#[test]
fn rtc6226_opens_in_blocking_mode_for_seek_and_scan() {
    let dev = FakeV4l2::new();
    dev.require_blocking_seek.store(true, Ordering::SeqCst);
    let sys = FakeQcomSysOps::direct(dev.clone());
    let sink = RecordingEventSink::new();
    let backend = V4l2QcomBackend::with_deps(QcomVariant::Rtc6226, dev.clone(), sink, sys);

    backend.init().unwrap();
    assert!(backend.core.start_hw_seek(protocol::SearchMode::Seek, 1, 7));
    assert!(backend.core.start_hw_seek(protocol::SearchMode::Scan, 1, 0));
    assert_eq!(dev.fd_flags.load(Ordering::SeqCst), libc::O_RDWR);
    backend.shutdown();
}

#[test]
fn rtc6226_open_fails_and_closes_fd_when_fd_flag_change_fails() {
    for fail_get in [true, false] {
        let dev = FakeV4l2::new();
        if fail_get {
            dev.fail_get_fd_flags.store(true, Ordering::SeqCst);
        } else {
            dev.fail_set_fd_flags.store(true, Ordering::SeqCst);
        }
        let sys = FakeQcomSysOps::direct(dev.clone());
        let sink = RecordingEventSink::new();
        let backend = V4l2QcomBackend::with_deps(QcomVariant::Rtc6226, dev.clone(), sink, sys);

        assert_eq!(backend.init(), Err(ERR_FAILED));
        assert!(backend.core.v4l2.fd().is_none());
        assert_eq!(dev.close_count.load(Ordering::SeqCst), 1);
    }
}

#[test]
fn iris_preserves_nonblocking_mode() {
    let dev = FakeV4l2::new();
    let sys = FakeQcomSysOps::direct(dev.clone());
    let sink = RecordingEventSink::new();
    let backend = V4l2QcomBackend::with_deps(QcomVariant::Iris, dev.clone(), sink, sys);

    backend.init().unwrap();
    assert_eq!(
        dev.fd_flags.load(Ordering::SeqCst),
        libc::O_RDWR | libc::O_NONBLOCK
    );
    backend.shutdown();
}

#[test]
fn rtc6226_fifo_read_accepts_full_256_byte_payload_and_rejects_overflow() {
    let dev = FakeV4l2::new();
    let sys = FakeQcomSysOps::direct(dev.clone());
    let sink = RecordingEventSink::new();
    let backend = V4l2QcomBackend::with_deps(QcomVariant::Rtc6226, dev.clone(), sink, sys);
    backend.init().unwrap();
    backend
        .core
        .rtc6226_read_fallback
        .store(true, Ordering::SeqCst);

    let full_payload: Vec<u8> = (0u8..=255).collect();
    dev.push_buffer(protocol::TAVARUA_BUF_RAW_RDS, Ok(full_payload.clone()));
    let mut dst = [0u8; protocol::V4L2_BUFFER_SIZE];
    let n = backend
        .core
        .read_buffer(&mut dst, protocol::TAVARUA_BUF_RAW_RDS)
        .unwrap();
    assert_eq!(n, 256);
    assert_eq!(&dst[..], full_payload.as_slice());

    // Caller buffer smaller than returned payload must fail with EMSGSIZE.
    dev.push_buffer(protocol::TAVARUA_BUF_RAW_RDS, Ok(vec![0xAA; 129]));
    let mut small = [0u8; 128];
    let err = backend
        .core
        .read_buffer(&mut small, protocol::TAVARUA_BUF_RAW_RDS)
        .unwrap_err();
    assert_eq!(err.raw_os_error(), Some(libc::EMSGSIZE));

    backend.shutdown();
}

#[test]
fn rtc6226_skips_unsupported_antenna_af_and_oda_controls() {
    let dev = FakeV4l2::new();
    dev.dqbuf_enotty.store(true, Ordering::SeqCst);
    dev.push_event(Ok(vec![protocol::TAVARUA_EVT_RADIO_READY]));
    let sys = FakeQcomSysOps::direct(dev.clone());
    let sink = RecordingEventSink::new();
    let backend = V4l2QcomBackend::with_deps(QcomVariant::Rtc6226, dev.clone(), sink, sys);

    let cfg = StartupConfig {
        frequency_khz: 101_100,
        region: StartupRegion::Europe,
        spacing_khz: 100,
        stereo: StereoMode::Auto,
        soft_mute: true,
        antenna: 1,
        auto_af: true,
    };
    backend.enable(&cfg).unwrap();

    let ctrls = dev.ctrls_written.lock().unwrap().clone();
    assert!(ctrls.contains(&(qcom_controls::V4L2_CTRL_RDS_ON, 1)));
    assert!(ctrls.contains(&(
        qcom_controls::V4L2_CTRL_RDS_STANDARD,
        protocol::RdsSystem::Rds as i32
    )));
    assert!(
        ctrls
            .iter()
            .any(|&(id, _)| id == qcom_controls::V4L2_CTRL_RDS_GROUP_PROC)
    );
    assert!(
        !ctrls
            .iter()
            .any(|&(id, _)| id == qcom_controls::V4L2_CTRL_ANTENNA)
    );
    assert!(
        !ctrls
            .iter()
            .any(|&(id, _)| id == qcom_controls::V4L2_CTRL_AF_JUMP)
    );
    assert!(
        !ctrls
            .iter()
            .any(|&(id, _)| id == qcom_controls::V4L2_CTRL_RDS_GROUP_MASK)
    );
    assert!(
        !ctrls
            .iter()
            .any(|&(id, _)| id == qcom_controls::V4L2_CTRL_RDS_DATA_BUFFER)
    );

    // EVT_NEW_ODA must not write Qualcomm RDS_GROUP_MASK on RTC6226.
    dev.ctrls_written.lock().unwrap().clear();
    dev.push_event(Ok(vec![
        protocol::TAVARUA_EVT_NEW_ODA,
        protocol::TAVARUA_EVT_TUNE_SUCC,
    ]));
    for _ in 0..50 {
        if backend.core.current_frequency_khz.load(Ordering::Acquire) == 101_100 {
            break;
        }
        thread::sleep(Duration::from_millis(5));
    }
    assert!(
        !dev.ctrls_written
            .lock()
            .unwrap()
            .iter()
            .any(|&(id, _)| id == qcom_controls::V4L2_CTRL_RDS_GROUP_MASK)
    );

    backend.shutdown();
}

#[test]
fn event_loop_retries_eintr_eagain_and_empty_reads_while_running() {
    for (variant, use_fifo_fallback) in [(QcomVariant::Iris, false), (QcomVariant::Rtc6226, true)] {
        let dev = FakeV4l2::new();
        dev.dqbuf_enotty.store(use_fifo_fallback, Ordering::SeqCst);
        dev.push_event(Ok(vec![protocol::TAVARUA_EVT_RADIO_READY]));
        let sys = FakeQcomSysOps::direct(dev.clone());
        let sink = RecordingEventSink::new();
        let backend = V4l2QcomBackend::with_deps(variant, dev.clone(), sink.clone(), sys.clone());

        let cfg = StartupConfig {
            frequency_khz: 101_100,
            region: StartupRegion::Europe,
            spacing_khz: 100,
            stereo: StereoMode::Auto,
            soft_mute: true,
            antenna: 0,
            auto_af: false,
        };
        backend.enable(&cfg).unwrap();
        sink.take_lines();
        let sleeps_before = sys.sleep_calls.load(Ordering::SeqCst);

        // Transient EINTR, EAGAIN, EWOULDBLOCK, and empty Ok(0) reads must not terminate the loop.
        dev.push_event(Err(io::Error::from_raw_os_error(libc::EINTR)));
        dev.push_event(Err(io::Error::from_raw_os_error(libc::EAGAIN)));
        dev.push_event(Ok(Vec::new()));
        dev.push_event(Err(io::Error::from_raw_os_error(libc::EWOULDBLOCK)));
        dev.push_event(Ok(vec![protocol::TAVARUA_EVT_TUNE_SUCC]));

        let mut saw_tune = false;
        for _ in 0..100 {
            let lines = sink.take_lines();
            if lines.iter().any(|l| l.contains(r#""frequency":101100"#)) {
                saw_tune = true;
                break;
            }
            thread::sleep(Duration::from_millis(5));
        }

        assert!(
            saw_tune,
            "variant={variant:?} should recover after transient reads"
        );
        assert!(
            sys.sleep_calls.load(Ordering::SeqCst) > sleeps_before,
            "variant={variant:?} should back off on EAGAIN/empty reads"
        );
        assert!(backend.core.enabled.load(Ordering::Acquire));

        // Normal shutdown interrupts the reader with EINTR and must not emit spurious `disabled`.
        sink.take_lines();
        backend.shutdown();
        let shutdown_lines = sink.take_lines();
        assert!(
            !shutdown_lines
                .iter()
                .any(|l| l.contains(r#""type":"disabled""#)),
            "variant={variant:?} unexpected disabled during normal shutdown: {shutdown_lines:?}"
        );
    }
}

#[test]
fn fatal_event_read_during_muted_scan_cleans_up_and_allows_reenable() {
    for (variant, use_fifo_fallback) in [(QcomVariant::Iris, false), (QcomVariant::Rtc6226, true)] {
        let dev = FakeV4l2::new();
        dev.dqbuf_enotty.store(use_fifo_fallback, Ordering::SeqCst);
        dev.push_event(Ok(vec![protocol::TAVARUA_EVT_RADIO_READY]));
        let sys = FakeQcomSysOps::direct(dev.clone());
        let sink = RecordingEventSink::new();
        let backend = V4l2QcomBackend::with_deps(variant, dev.clone(), sink.clone(), sys);

        let cfg = StartupConfig {
            frequency_khz: 98_500,
            region: StartupRegion::Europe,
            spacing_khz: 100,
            stereo: StereoMode::Auto,
            soft_mute: true,
            antenna: 0,
            auto_af: false,
        };
        backend.enable(&cfg).unwrap();
        backend.search().unwrap();
        assert!(backend.core.scan_muted.load(Ordering::Acquire));
        assert!(
            backend
                .core
                .scan_state
                .lock()
                .unwrap()
                .is_scan_in_progress()
        );
        dev.ctrls_written.lock().unwrap().clear();
        sink.take_lines();

        // Inject fatal EIO during active muted scan.
        dev.push_event(Err(io::Error::from_raw_os_error(libc::EIO)));

        for _ in 0..100 {
            if !backend.core.event_thread_running.load(Ordering::Acquire) {
                break;
            }
            thread::sleep(Duration::from_millis(5));
        }

        assert!(!backend.core.event_thread_running.load(Ordering::Acquire));
        assert!(!backend.core.enabled.load(Ordering::Acquire));
        assert!(!backend.core.scan_muted.load(Ordering::Acquire));
        assert!(!backend.core.scan_state.lock().unwrap().busy());
        assert!(backend.core.v4l2.fd().is_none());
        assert!(
            dev.ctrls_written
                .lock()
                .unwrap()
                .contains(&(v4l2::V4L2_CID_AUDIO_MUTE, protocol::MuteMode::NoMute as i32))
        );

        let lines = sink.take_lines();
        assert!(
            lines
                .iter()
                .any(|l| l.contains(r#""type":"search_failed""#)),
            "variant={variant:?} missing search_failed: {lines:?}"
        );
        let disabled_count = lines
            .iter()
            .filter(|l| l.contains(r#""type":"disabled""#))
            .count();
        assert_eq!(
            disabled_count, 1,
            "variant={variant:?} expected exactly one disabled event: {lines:?}"
        );

        // Safe restart after fatal read failure without self-join or ERR_ALREADY_ENABLED.
        dev.push_event(Ok(vec![protocol::TAVARUA_EVT_RADIO_READY]));
        backend.enable(&cfg).unwrap();
        assert!(backend.core.enabled.load(Ordering::Acquire));
        assert!(backend.is_event_thread_started());

        backend.shutdown();
    }
}

#[test]
fn disable_followed_by_reenable_succeeds_for_iris_and_rtc6226() {
    for (variant, use_fifo_fallback) in [(QcomVariant::Iris, false), (QcomVariant::Rtc6226, true)] {
        let dev = FakeV4l2::new();
        dev.dqbuf_enotty.store(use_fifo_fallback, Ordering::SeqCst);
        dev.push_event(Ok(vec![protocol::TAVARUA_EVT_RADIO_READY]));
        let sys = FakeQcomSysOps::direct(dev.clone());
        let sink = RecordingEventSink::new();
        let backend = V4l2QcomBackend::with_deps(variant, dev.clone(), sink.clone(), sys);

        let cfg = StartupConfig {
            frequency_khz: 101_100,
            region: StartupRegion::Europe,
            spacing_khz: 100,
            stereo: StereoMode::Auto,
            soft_mute: true,
            antenna: 0,
            auto_af: false,
        };
        backend.enable(&cfg).unwrap();
        sink.take_lines();

        backend.disable().unwrap();
        dev.push_event(Ok(vec![protocol::TAVARUA_EVT_RADIO_DISABLED]));
        for _ in 0..100 {
            if !backend.core.event_thread_running.load(Ordering::Acquire) {
                break;
            }
            thread::sleep(Duration::from_millis(5));
        }

        let lines = sink.take_lines();
        assert_eq!(
            lines
                .iter()
                .filter(|l| l.contains(r#""type":"disabled""#))
                .count(),
            1
        );

        dev.push_event(Ok(vec![protocol::TAVARUA_EVT_RADIO_READY]));
        backend.enable(&cfg).unwrap();
        assert!(backend.core.enabled.load(Ordering::Acquire));
        if variant == QcomVariant::Rtc6226 {
            assert_eq!(dev.fd_flags.load(Ordering::SeqCst), libc::O_RDWR);
        }

        backend.shutdown();
    }
}

#[test]
fn rtc6226_af_list_rejects_stale_and_malformed_and_clears_on_valid_empty() {
    let dev = FakeV4l2::new();
    dev.dqbuf_enotty.store(true, Ordering::SeqCst);
    dev.push_event(Ok(vec![protocol::TAVARUA_EVT_RADIO_READY]));
    let sys = FakeQcomSysOps::direct(dev.clone());
    let sink = RecordingEventSink::new();
    let backend = V4l2QcomBackend::with_deps(QcomVariant::Rtc6226, dev.clone(), sink.clone(), sys);

    let cfg = StartupConfig {
        frequency_khz: 101_100,
        region: StartupRegion::Europe,
        spacing_khz: 100,
        stereo: StereoMode::Auto,
        soft_mute: true,
        antenna: 0,
        auto_af: false,
    };
    backend.enable(&cfg).unwrap();
    sink.take_lines();

    let build_af = |freq_khz: u32, pi_le: u16, entries: &[u32]| {
        let mut buf = Vec::new();
        buf.extend_from_slice(&freq_khz.to_le_bytes());
        buf.extend_from_slice(&pi_le.to_le_bytes());
        buf.push(entries.len() as u8);
        for &f in entries {
            buf.extend_from_slice(&f.to_le_bytes());
        }
        buf
    };

    // Establish trusted PI = 0x7756 on 101.1 MHz via PS.
    let ps_raw: Vec<u8> = vec![
        1, 10, 0x77, 0x56, 0, b'R', b'A', b'D', b'I', b'O', b' ', b' ', b' ',
    ];
    dev.push_buffer(protocol::TAVARUA_BUF_PS_RDS, Ok(ps_raw));
    dev.push_event(Ok(vec![protocol::TAVARUA_EVT_NEW_PS_RDS]));

    // 1. Valid AF list matches freq and LE PI -> published.
    dev.push_buffer(
        protocol::TAVARUA_BUF_AF_LIST,
        Ok(build_af(101_100, 0x7756, &[88_500, 104_300])),
    );
    dev.push_event(Ok(vec![protocol::TAVARUA_EVT_NEW_AF_LIST]));

    // 2. Malformed (truncated) AF -> ignored (must NOT publish empty af[]).
    let mut truncated = build_af(101_100, 0x7756, &[88_500]);
    truncated.pop();
    dev.push_buffer(protocol::TAVARUA_BUF_AF_LIST, Ok(truncated));
    dev.push_event(Ok(vec![protocol::TAVARUA_EVT_NEW_AF_LIST]));

    // 3. Stale PI mismatch -> ignored.
    dev.push_buffer(
        protocol::TAVARUA_BUF_AF_LIST,
        Ok(build_af(101_100, 0x1234, &[90_100])),
    );
    dev.push_event(Ok(vec![protocol::TAVARUA_EVT_NEW_AF_LIST]));

    // 4. Out-of-band entry (stale af_info2 corruption) -> ignored.
    dev.push_buffer(
        protocol::TAVARUA_BUF_AF_LIST,
        Ok(build_af(101_100, 0x7756, &[66_000])),
    );
    dev.push_event(Ok(vec![protocol::TAVARUA_EVT_NEW_AF_LIST]));

    // Wait for valid AF to be emitted.
    let mut all_lines = Vec::new();
    for _ in 0..100 {
        all_lines.extend(sink.take_lines());
        if all_lines
            .iter()
            .any(|l| l.contains(r#""af":[88500,104300]"#))
        {
            break;
        }
        thread::sleep(Duration::from_millis(5));
    }
    // Give event thread a moment to drain the 3 rejected AF events too.
    thread::sleep(Duration::from_millis(30));
    all_lines.extend(sink.take_lines());

    assert!(
        all_lines
            .iter()
            .any(|l| l.contains(r#""af":[88500,104300]"#)),
        "expected valid AF list: {all_lines:?}"
    );
    assert!(
        !all_lines.iter().any(|l| l.contains(r#""af":[]"#)),
        "malformed/stale AF must not clear valid AF: {all_lines:?}"
    );
    assert!(!all_lines.iter().any(|l| l.contains("90100")));
    assert!(!all_lines.iter().any(|l| l.contains("66000")));

    // 5. Retune to 98.5 MHz: stale AF for 101.1 MHz is ignored, then valid empty AF for 98.5 clears.
    backend.set_frequency(98_500).unwrap();
    dev.push_buffer(
        protocol::TAVARUA_BUF_AF_LIST,
        Ok(build_af(101_100, 0x7756, &[88_500])),
    );
    dev.push_event(Ok(vec![protocol::TAVARUA_EVT_NEW_AF_LIST]));
    dev.push_buffer(
        protocol::TAVARUA_BUF_AF_LIST,
        Ok(build_af(98_500, 0x0000, &[])),
    );
    dev.push_event(Ok(vec![protocol::TAVARUA_EVT_NEW_AF_LIST]));

    let mut retune_lines = Vec::new();
    for _ in 0..100 {
        retune_lines.extend(sink.take_lines());
        if retune_lines.iter().any(|l| l.contains(r#""af":[]"#)) {
            break;
        }
        thread::sleep(Duration::from_millis(5));
    }
    assert!(
        retune_lines.iter().any(|l| l.contains(r#""af":[]"#)),
        "valid empty AF for new frequency must clear AF: {retune_lines:?}"
    );
    assert!(!retune_lines.iter().any(|l| l.contains("88500")));

    backend.shutdown();
}

#[test]
fn search_station_list_uses_offsets_on_rtc6226_and_absolute_on_iris() {
    // RTC6226 via DQBUF (FIFO 0): big-endian 50 kHz offsets from 87500 kHz.
    let dev_rtc = FakeV4l2::new();
    let backend_rtc = V4l2QcomBackend::with_deps(
        QcomVariant::Rtc6226,
        dev_rtc.clone(),
        RecordingEventSink::new(),
        FakeQcomSysOps::direct(dev_rtc.clone()),
    );
    backend_rtc.init().unwrap();
    // count=2: offset 20 -> 88500, offset 272 -> 101100.
    dev_rtc.push_buffer(
        protocol::TAVARUA_BUF_SEARCH_LIST,
        Ok(vec![2, 0x00, 20, 0x01, 0x10]),
    );
    assert_eq!(
        backend_rtc.core.extract_search_station_list(),
        vec![88_500, 101_100]
    );
    // Truncated search list must be rejected.
    dev_rtc.push_buffer(protocol::TAVARUA_BUF_SEARCH_LIST, Ok(vec![2, 0x00, 20]));
    assert!(backend_rtc.core.extract_search_station_list().is_empty());
    backend_rtc.shutdown();

    // Iris: big-endian absolute 50 kHz channels (1750 -> 87500, 2022 -> 101100).
    let dev_iris = FakeV4l2::new();
    let backend_iris = V4l2QcomBackend::with_deps(
        QcomVariant::Iris,
        dev_iris.clone(),
        RecordingEventSink::new(),
        FakeQcomSysOps::direct(dev_iris.clone()),
    );
    backend_iris.init().unwrap();
    dev_iris.push_buffer(
        protocol::TAVARUA_BUF_SEARCH_LIST,
        Ok(vec![2, 0x06, 0xD6, 0x07, 0xE6]),
    );
    assert_eq!(
        backend_iris.core.extract_search_station_list(),
        vec![87_500, 101_100]
    );
    backend_iris.shutdown();
}

#[test]
fn iris_complete_tuner_writes_preserve_policy() {
    let dev = FakeV4l2::new();
    let backend = V4l2QcomBackend::with_deps(
        QcomVariant::Iris,
        dev.clone(),
        RecordingEventSink::new(),
        FakeQcomSysOps::direct(dev.clone()),
    );
    backend.init().unwrap();
    let check = |low, high, mode| {
        let t = *dev.tuners.lock().unwrap().last().unwrap();
        assert_eq!(
            (t.index, t.tuner_type, t.rangelow, t.rangehigh, t.audmode),
            (
                0,
                v4l2::V4L2_TUNER_RADIO,
                khz_to_freq(low),
                khz_to_freq(high),
                mode
            )
        );
    };

    backend.set_stereo(StereoMode::Auto).unwrap();
    check(87500, 108000, 1);
    backend.core.on_stereo_mode_event(false);
    backend.set_region(StartupRegion::Europe).unwrap();
    check(87500, 108000, 1);
    backend.set_stereo(StereoMode::Mono).unwrap();
    backend.core.on_stereo_mode_event(true);
    backend.set_region(StartupRegion::Japan).unwrap();
    check(76000, 95000, 0);
    dev.reject_tuner.store(true, Ordering::SeqCst);
    assert!(backend.set_stereo(StereoMode::Auto).is_err());
    dev.reject_tuner.store(false, Ordering::SeqCst);
    dev.reject_region.store(true, Ordering::SeqCst);
    assert!(backend.set_region(StartupRegion::Europe).is_err());
    check(76000, 95000, 0);
    backend.set_stereo(StereoMode::Auto).unwrap();
    check(76000, 95000, 1);
}

#[test]
fn iris_refresh_preserves_identity_but_explicit_tune_resets() {
    let dev = FakeV4l2::new();
    let sink = RecordingEventSink::new();
    let backend = V4l2QcomBackend::with_deps(
        QcomVariant::Iris,
        dev.clone(),
        sink.clone(),
        FakeQcomSysOps::direct(dev),
    );
    backend.init().unwrap();
    let core = &backend.core;
    core.on_tune_success(102400);

    for (explicit, freq) in [(false, 102400), (true, 102400), (false, 100900), (false, 0)] {
        let mut patch = core.patch_for_pi(0x7895).unwrap();
        patch.ps = Some("  METRO ".into());
        patch.rt = Some("News".into());
        patch.pi = Some("7895".into());
        core.sink.send_radio_state_patch(&patch);
        sink.take_lines();

        if explicit {
            backend.set_frequency(freq).unwrap();
        }

        core.on_tune_success(freq);
        let lines = sink.take_lines().join("");
        let reset = explicit || freq != 102400;
        assert_eq!(lines.contains(r#""ps":"""#), reset, "{lines}");
        assert_eq!(core.trusted_pi.load(Ordering::Acquire) == 0, reset);
    }
}

#[test]
fn legacy_rx_probes_before_mute_and_consumes_ready_without_tx() {
    for ready in [true, false] {
        let dev = FakeV4l2::new();
        let sys = FakeQcomSysOps::firmware(dev.clone(), "1", 0);
        let backend = V4l2QcomBackend::with_deps(
            QcomVariant::Iris,
            dev.clone(),
            RecordingEventSink::new(),
            sys.clone(),
        );

        if ready {
            dev.push_event(Ok(vec![protocol::TAVARUA_EVT_RADIO_READY]));
        }

        backend
            .enable(&StartupConfig {
                frequency_khz: 102400,
                region: StartupRegion::Europe,
                spacing_khz: 100,
                stereo: StereoMode::Auto,
                soft_mute: true,
                antenna: 0,
                auto_af: false,
            })
            .unwrap();
        let calls = dev.calls.lock().unwrap().clone();
        assert!(!calls.contains(&"tx"), "{calls:?}");
        assert_eq!(&calls[..3], &["state", "probe", "mute"]);
        assert_eq!(calls.contains(&"ready"), ready);
        assert_eq!(sys.sleep_calls.load(Ordering::SeqCst) >= 100, !ready);
        backend.disable().unwrap();
    }
}

#[test]
fn iris_soft_mute_reconciles_after_unmute_only_when_needed() {
    for desired in [false, true] {
        for forces_on in [false, true] {
            let dev = FakeV4l2::new();
            dev.force_soft.store(forces_on, Ordering::SeqCst);
            dev.push_event(Ok(vec![0]));
            let backend = V4l2QcomBackend::with_deps(
                QcomVariant::Iris,
                dev.clone(),
                RecordingEventSink::new(),
                FakeQcomSysOps::direct(dev.clone()),
            );
            backend
                .enable(&StartupConfig {
                    frequency_khz: 102400,
                    region: StartupRegion::Europe,
                    spacing_khz: 100,
                    stereo: StereoMode::Auto,
                    soft_mute: desired,
                    antenna: 0,
                    auto_af: false,
                })
                .unwrap();
            assert_eq!(dev.soft.load(Ordering::SeqCst), i32::from(desired));

            for read in [i32::from(desired), -1, 2] {
                dev.calls.lock().unwrap().clear();
                backend.core.apply_mute(true);
                backend.core.scan_muted.store(true, Ordering::Release);
                dev.soft.store(read, Ordering::SeqCst);
                backend.core.unmute_after_scan();
                backend.core.unmute_after_scan();
                let calls = dev.calls.lock().unwrap().clone();
                let restore = !desired && (forces_on || read != 0);
                assert_eq!(
                    calls,
                    if restore {
                        vec!["mute", "unmute", "soft"]
                    } else {
                        vec!["mute", "unmute"]
                    }
                );
            }

            dev.reject_soft.store(true, Ordering::SeqCst);
            dev.soft.store(i32::from(desired), Ordering::SeqCst);
            assert!(backend.set_soft_mute(!desired).is_err());
            backend.disable().unwrap();
        }
    }
}

#[test]
fn iris_inline_confirmation_keeps_new_pi_and_expires_only_persistent_loss() {
    let dev = FakeV4l2::new();
    let sink = RecordingEventSink::new();
    let backend = V4l2QcomBackend::with_deps(
        QcomVariant::Iris,
        dev.clone(),
        sink.clone(),
        FakeQcomSysOps::direct(dev.clone()),
    );
    backend.init().unwrap();
    let core = backend.core.clone();
    *dev.during_tune.lock().unwrap() = Some(Box::new(move || {
        core.on_tune_success(102400);
        let mut patch = core.patch_for_pi(0x7895).unwrap();
        patch.ps = Some("  METRO ".into());
        core.sink.send_radio_state_patch(&patch);
    }));
    backend.set_frequency(102400).unwrap();
    sink.take_lines();
    backend.core.on_tune_success(102400);
    assert_eq!(backend.core.trusted_pi.load(Ordering::Acquire), 0x7895);
    assert!(!sink.take_lines().join("").contains("rds"));
    *backend.core.sync_lost.lock().unwrap() =
        Some(std::time::Instant::now() - Duration::from_secs(11));
    backend.core.expire_lost_sync();
    assert!(sink.take_lines().join("").contains(r#""ps":"""#));
}

#[test]
fn iris_region_round_trip_preserves_legal_station_and_reanchors_shifted_band() {
    for stereo in [true, false] {
        let dev = FakeV4l2::new();
        dev.iris_band_shift_model.store(true, Ordering::SeqCst);
        dev.auto_tune_event.store(true, Ordering::SeqCst);
        dev.push_event(Ok(vec![protocol::TAVARUA_EVT_RADIO_READY]));
        let sink = RecordingEventSink::new();
        let backend = V4l2QcomBackend::with_deps(
            QcomVariant::Iris,
            dev.clone(),
            sink.clone(),
            FakeQcomSysOps::direct(dev.clone()),
        );

        let cfg = StartupConfig {
            frequency_khz: 88_400,
            region: StartupRegion::Europe,
            spacing_khz: 100,
            stereo: if stereo {
                StereoMode::Auto
            } else {
                StereoMode::Mono
            },
            soft_mute: true,
            antenna: 0,
            auto_af: false,
        };
        backend.enable(&cfg).unwrap();
        sync_iris_events(&backend, &dev, vec![]);

        // Establish RDS on 88.4 MHz.
        dev.push_buffer(
            protocol::TAVARUA_BUF_PS_RDS,
            Ok(build_iris_ps_payload(0x7261, 9, b"* ABTO *")),
        );
        sync_iris_events(&backend, &dev, vec![protocol::TAVARUA_EVT_NEW_PS_RDS]);
        sink.take_lines();
        dev.freq_writes_khz.lock().unwrap().clear();

        // 1. EU 88.4 -> JP (76.0..95.0): legal in both bands. Must stay on 88400 with no RDS wipe,
        //    and firmware's shifted channel offset (76900) must be re-anchored back to 88400.
        backend.set_region(StartupRegion::Japan).unwrap();
        sync_iris_events(&backend, &dev, vec![]);

        // Simulate metric poll (GET_STATION_PARAM via G_TUNER) while in JP.
        let _ = backend.core.read_rmssi_raw();
        assert_eq!(
            backend.core.read_frequency_khz(),
            88_400,
            "stereo={stereo}: G_FREQUENCY in JP must stay anchored at 88400, not 76900"
        );
        let jp_lines = sink.take_lines().join("");
        assert!(
            !jp_lines.contains(r#""ps":"""#),
            "stereo={stereo}: {jp_lines}"
        );
        assert!(!jp_lines.contains("76900"), "stereo={stereo}: {jp_lines}");
        assert!(!jp_lines.contains("87500"), "stereo={stereo}: {jp_lines}");

        // 2. JP 88.4 -> EU (87.5..108.0): MUST keep 88400, NEVER clamp to 87500, and keep RDS.
        backend.set_region(StartupRegion::Europe).unwrap();
        sync_iris_events(&backend, &dev, vec![]);
        let _ = backend.core.read_rmssi_raw();
        assert_eq!(backend.core.read_frequency_khz(), 88_400);
        let eu_lines = sink.take_lines().join("");
        assert!(
            !eu_lines.contains("87500"),
            "stereo={stereo}: jumped to 87500! {eu_lines}"
        );
        assert!(
            !eu_lines.contains(r#""ps":"""#),
            "stereo={stereo}: wiped RDS! {eu_lines}"
        );

        // 3. EU 88.4 -> US (same lower band 87500): ZERO S_FREQUENCY writes!
        dev.freq_writes_khz.lock().unwrap().clear();
        backend.set_region(StartupRegion::UnitedStates).unwrap();
        assert!(
            dev.freq_writes_khz.lock().unwrap().is_empty(),
            "stereo={stereo}: same-lower-band EU->US should not issue S_FREQUENCY"
        );
        backend.set_region(StartupRegion::Europe).unwrap();

        // 4. Repeat cycle EU -> JP -> EU stays on 88400 and jump +1 goes to 88500.
        backend.set_region(StartupRegion::Japan).unwrap();
        sync_iris_events(&backend, &dev, vec![]);
        let _ = backend.core.read_rmssi_raw();
        backend.set_region(StartupRegion::Europe).unwrap();
        sync_iris_events(&backend, &dev, vec![]);
        assert_eq!(backend.core.read_frequency_khz(), 88_400);

        // 5. Failed REGION control leaves frequency & region untouched.
        dev.reject_region.store(true, Ordering::SeqCst);
        assert_eq!(
            backend.set_region(StartupRegion::Japan),
            Err(ERR_CANT_SET_REGION)
        );
        dev.reject_region.store(false, Ordering::SeqCst);
        assert_eq!(
            *backend.core.current_region.lock().unwrap(),
            StartupRegion::Europe
        );
        assert_eq!(backend.core.read_frequency_khz(), 88_400);

        // 6. Out-of-range control: JP 80.0 -> EU MUST clamp and tune to 87500 with RDS reset.
        backend.set_region(StartupRegion::Japan).unwrap();
        sync_iris_events(&backend, &dev, vec![]);
        backend.set_frequency(80_000).unwrap();
        sync_iris_events(&backend, &dev, vec![]);
        sink.take_lines();

        backend.set_region(StartupRegion::Europe).unwrap();
        sync_iris_events(&backend, &dev, vec![]);
        let oor_lines = sink.take_lines().join("");
        assert!(
            oor_lines.contains(r#""frequency":87500"#),
            "stereo={stereo}: JP 80.0 -> EU must clamp to 87500: {oor_lines}"
        );
        assert_eq!(backend.core.read_frequency_khz(), 87_500);

        backend.shutdown();
    }
}

#[test]
fn iris_quarantines_single_transient_pi_and_confirms_two_consecutive_changes() {
    let dev = FakeV4l2::new();
    let sink = RecordingEventSink::new();
    let backend = V4l2QcomBackend::with_deps(
        QcomVariant::Iris,
        dev.clone(),
        sink.clone(),
        FakeQcomSysOps::direct(dev.clone()),
    );
    backend.init().unwrap();
    let core = &backend.core;
    core.on_tune_success(103400);

    // Initial PS 0x7709 establishes trusted PI immediately.
    let mut initial = core.patch_for_pi(0x7709).unwrap();
    initial.ps = Some("  DFM   ".into());
    initial.pi = Some("7709".into());
    core.sink.send_radio_state_patch(&initial);
    sink.take_lines();

    // Phase 18 rolex_afon sequence: single differing PI 0x7F0D is quarantined without reset
    // and without clearing sync_lost.
    *core.sync_lost.lock().unwrap() = Some(std::time::Instant::now());
    assert!(core.patch_for_pi(0x7F0D).is_none());
    assert_eq!(core.trusted_pi.load(Ordering::Acquire), 0x7709);
    assert!(core.sync_lost.lock().unwrap().is_some());

    // Returning to 0x7709 clears pending candidate without emitting a metadata reset.
    let back = core.patch_for_pi(0x7709).unwrap();
    assert!(back.ps.is_none());
    assert!(core.sync_lost.lock().unwrap().is_none());

    // Zero PI does not reset or confirm a candidate; alternating candidates stay quarantined.
    assert!(core.patch_for_pi(0x7F0D).is_none());
    assert!(core.patch_for_pi(0).is_some());
    assert!(core.patch_for_pi(0x7F0E).is_none());
    assert!(core.patch_for_pi(0x7F0D).is_none());
    assert_eq!(core.trusted_pi.load(Ordering::Acquire), 0x7709);

    // Second consecutive matching 0x7F0D confirms change and produces one metadata reset.
    let confirmed = core.patch_for_pi(0x7F0D).unwrap();
    assert_eq!(confirmed.ps.as_deref(), Some(""));
    assert_eq!(confirmed.pi.as_deref(), Some("7f0d"));
    assert_eq!(core.trusted_pi.load(Ordering::Acquire), 0x7F0D);

    // RTC6226 keeps its legacy non-quarantining PI behavior.
    let rtc_dev = FakeV4l2::new();
    let rtc = V4l2QcomBackend::with_deps(
        QcomVariant::Rtc6226,
        rtc_dev.clone(),
        RecordingEventSink::new(),
        FakeQcomSysOps::direct(rtc_dev),
    );
    rtc.init().unwrap();
    assert!(rtc.core.patch_for_pi(0x7709).is_some());
    assert!(rtc.core.patch_for_pi(0x7F0D).is_some());
    assert_eq!(rtc.core.trusted_pi.load(Ordering::Acquire), 0x7F0D);
}

fn build_iris_ps_payload(pi: u16, pty: u8, ps8: &[u8; 8]) -> Vec<u8> {
    let mut buf = vec![1, pty, (pi >> 8) as u8, (pi & 0xFF) as u8, 0];
    buf.extend_from_slice(ps8);
    buf
}

fn build_iris_rt_payload(pi: u16, pty: u8, ab_flag: u8, text: &[u8]) -> Vec<u8> {
    let mut buf = vec![
        text.len() as u8,
        pty,
        (pi >> 8) as u8,
        (pi & 0xFF) as u8,
        ab_flag,
    ];
    buf.extend_from_slice(text);
    buf
}

fn sync_iris_events(backend: &V4l2QcomBackend, dev: &FakeV4l2, mut events: Vec<u8>) {
    backend
        .core
        .power_on_completed
        .store(false, Ordering::Release);
    events.push(protocol::TAVARUA_EVT_RADIO_READY);
    dev.push_event(Ok(events));

    for _ in 0..500 {
        if backend.core.power_on_completed.load(Ordering::Acquire) {
            return;
        }

        thread::sleep(Duration::from_millis(1));
    }

    panic!("timed out waiting for Iris event thread barrier");
}

#[test]
fn iris_rt_first_publishes_initial_pi_and_preserves_identity_on_followups() {
    let dev = FakeV4l2::new();
    dev.push_event(Ok(vec![protocol::TAVARUA_EVT_RADIO_READY]));
    let sink = RecordingEventSink::new();
    let backend = V4l2QcomBackend::with_deps(
        QcomVariant::Iris,
        dev.clone(),
        sink.clone(),
        FakeQcomSysOps::direct(dev.clone()),
    );

    let cfg = StartupConfig {
        frequency_khz: 103_400,
        region: StartupRegion::Europe,
        spacing_khz: 100,
        stereo: StereoMode::Auto,
        soft_mute: true,
        antenna: 0,
        auto_af: false,
    };
    backend.enable(&cfg).unwrap();

    dev.freq_reads_khz.lock().unwrap().push_back(103_400);
    sync_iris_events(&backend, &dev, vec![protocol::TAVARUA_EVT_TUNE_SUCC]);
    sink.take_lines();

    // Fresh tune -> RT(A) only (leading zero + hex letters): PI published immediately in Iris hex.
    dev.push_buffer(
        protocol::TAVARUA_BUF_RT_RDS,
        Ok(build_iris_rt_payload(0x0A1B, 10, 0, b"FIRST RT ONLY")),
    );
    sync_iris_events(&backend, &dev, vec![protocol::TAVARUA_EVT_NEW_RT_RDS]);
    assert_eq!(backend.core.trusted_pi.load(Ordering::Acquire), 0x0A1B);
    let first_rt = sink.take_lines();
    assert_eq!(first_rt.len(), 1, "{first_rt:?}");
    assert!(first_rt[0].contains(r#""pi":"a1b""#), "{first_rt:?}");
    assert!(
        first_rt[0].contains(r#""rt":"FIRST RT ONLY""#),
        "{first_rt:?}"
    );
    assert!(!first_rt[0].contains(r#""ps":"""#), "{first_rt:?}");

    // Later PS(A) and repeated RT(A) preserve identity without redundant PI output.
    dev.push_buffer(
        protocol::TAVARUA_BUF_PS_RDS,
        Ok(build_iris_ps_payload(0x0A1B, 10, b"  DFM   ")),
    );
    sync_iris_events(&backend, &dev, vec![protocol::TAVARUA_EVT_NEW_PS_RDS]);
    let later_ps = sink.take_lines();
    assert_eq!(later_ps.len(), 1, "{later_ps:?}");
    assert!(later_ps[0].contains(r#""ps":"  DFM   ""#), "{later_ps:?}");
    assert!(!later_ps[0].contains(r#""pi":"#), "{later_ps:?}");

    dev.push_buffer(
        protocol::TAVARUA_BUF_RT_RDS,
        Ok(build_iris_rt_payload(0x0A1B, 10, 0, b"FIRST RT ONLY")),
    );
    sync_iris_events(&backend, &dev, vec![protocol::TAVARUA_EVT_NEW_RT_RDS]);
    assert!(sink.take_lines().is_empty());

    // Sync-loss expiry clears PI and subsequent RT(A) re-publishes it cleanly.
    *backend.core.sync_lost.lock().unwrap() =
        Some(std::time::Instant::now() - Duration::from_secs(11));
    backend.core.expire_lost_sync();
    let expired = sink.take_lines().join("");
    assert!(expired.contains(r#""pi":"""#), "{expired}");
    assert_eq!(backend.core.trusted_pi.load(Ordering::Acquire), 0);

    dev.push_buffer(
        protocol::TAVARUA_BUF_RT_RDS,
        Ok(build_iris_rt_payload(0x7709, 10, 0, b"AFTER LOSS")),
    );
    sync_iris_events(&backend, &dev, vec![protocol::TAVARUA_EVT_NEW_RT_RDS]);
    let after_loss = sink.take_lines();
    assert_eq!(after_loss.len(), 1, "{after_loss:?}");
    assert!(after_loss[0].contains(r#""pi":"7709""#), "{after_loss:?}");

    backend.shutdown();
}

#[test]
fn iris_zero_pi_omits_pi_update_and_guard_preserves_change_and_retune_invariants() {
    let dev = FakeV4l2::new();
    dev.push_event(Ok(vec![protocol::TAVARUA_EVT_RADIO_READY]));
    let sink = RecordingEventSink::new();
    let backend = V4l2QcomBackend::with_deps(
        QcomVariant::Iris,
        dev.clone(),
        sink.clone(),
        FakeQcomSysOps::direct(dev.clone()),
    );

    let cfg = StartupConfig {
        frequency_khz: 102_800,
        region: StartupRegion::Europe,
        spacing_khz: 100,
        stereo: StereoMode::Auto,
        soft_mute: true,
        antenna: 0,
        auto_af: false,
    };
    backend.enable(&cfg).unwrap();

    dev.freq_reads_khz.lock().unwrap().push_back(102_800);
    sync_iris_events(&backend, &dev, vec![protocol::TAVARUA_EVT_TUNE_SUCC]);
    sink.take_lines();

    // 1. Fresh PS(0) leaves identity unknown (no "0" or ""), PS text still emitted.
    dev.push_buffer(
        protocol::TAVARUA_BUF_PS_RDS,
        Ok(build_iris_ps_payload(0x0000, 11, b"ZERO PS ")),
    );
    sync_iris_events(&backend, &dev, vec![protocol::TAVARUA_EVT_NEW_PS_RDS]);
    assert_eq!(backend.core.trusted_pi.load(Ordering::Acquire), 0);
    let fresh_zero = sink.take_lines();
    assert_eq!(fresh_zero.len(), 1, "{fresh_zero:?}");
    assert!(
        fresh_zero[0].contains(r#""ps":"ZERO PS ""#),
        "{fresh_zero:?}"
    );
    assert!(!fresh_zero[0].contains(r#""pi":"#), "{fresh_zero:?}");

    // 2. PS(A) -> PS(0) -> RT(0) -> RT(A) retains A and never publishes "0".
    dev.push_buffer(
        protocol::TAVARUA_BUF_PS_RDS,
        Ok(build_iris_ps_payload(0x7709, 10, b"  DFM   ")),
    );
    sync_iris_events(&backend, &dev, vec![protocol::TAVARUA_EVT_NEW_PS_RDS]);
    let ps_a = sink.take_lines().join("");
    assert!(ps_a.contains(r#""pi":"7709""#), "{ps_a}");

    dev.push_buffer(
        protocol::TAVARUA_BUF_PS_RDS,
        Ok(build_iris_ps_payload(0x0000, 12, b"DFM ALT ")),
    );
    sync_iris_events(&backend, &dev, vec![protocol::TAVARUA_EVT_NEW_PS_RDS]);
    assert_eq!(backend.core.trusted_pi.load(Ordering::Acquire), 0x7709);
    let ps_zero = sink.take_lines();
    assert_eq!(ps_zero.len(), 1, "{ps_zero:?}");
    assert!(ps_zero[0].contains(r#""ps":"DFM ALT ""#), "{ps_zero:?}");
    assert!(ps_zero[0].contains(r#""pty":12"#), "{ps_zero:?}");
    assert!(!ps_zero[0].contains(r#""pi":"#), "{ps_zero:?}");

    dev.push_buffer(
        protocol::TAVARUA_BUF_RT_RDS,
        Ok(build_iris_rt_payload(0x0000, 10, 0, b"RT ZERO")),
    );
    sync_iris_events(&backend, &dev, vec![protocol::TAVARUA_EVT_NEW_RT_RDS]);
    let rt_zero = sink.take_lines();
    assert_eq!(rt_zero.len(), 1, "{rt_zero:?}");
    assert!(rt_zero[0].contains(r#""rt":"RT ZERO""#), "{rt_zero:?}");
    assert!(!rt_zero[0].contains(r#""pi":"#), "{rt_zero:?}");

    dev.push_buffer(
        protocol::TAVARUA_BUF_RT_RDS,
        Ok(build_iris_rt_payload(0x7709, 10, 0, b"RT BACK A")),
    );
    sync_iris_events(&backend, &dev, vec![protocol::TAVARUA_EVT_NEW_RT_RDS]);
    let rt_a = sink.take_lines();
    assert_eq!(rt_a.len(), 1, "{rt_a:?}");
    assert!(rt_a[0].contains(r#""rt":"RT BACK A""#), "{rt_a:?}");
    assert!(!rt_a[0].contains(r#""pi":"#), "{rt_a:?}");
    assert_eq!(backend.core.trusted_pi.load(Ordering::Acquire), 0x7709);

    // 3. A -> conflicting RT(B) -> A keeps A and emits no candidate payload.
    dev.push_buffer(
        protocol::TAVARUA_BUF_RT_RDS,
        Ok(build_iris_rt_payload(0x0F0D, 10, 1, b"CONFLICT")),
    );
    sync_iris_events(&backend, &dev, vec![protocol::TAVARUA_EVT_NEW_RT_RDS]);
    assert!(sink.take_lines().is_empty());

    dev.push_buffer(
        protocol::TAVARUA_BUF_RT_RDS,
        Ok(build_iris_rt_payload(0x7709, 10, 0, b"STILL A")),
    );
    sync_iris_events(&backend, &dev, vec![protocol::TAVARUA_EVT_NEW_RT_RDS]);
    let still_a = sink.take_lines();
    assert_eq!(still_a.len(), 1, "{still_a:?}");
    assert!(still_a[0].contains(r#""rt":"STILL A""#), "{still_a:?}");
    assert!(!still_a[0].contains("CONFLICT"), "{still_a:?}");
    assert!(!still_a[0].contains(r#""ps":"""#), "{still_a:?}");
    assert!(!still_a[0].contains(r#""pi":"#), "{still_a:?}");

    // 4. A -> PS(B) -> RT(B) confirms B with exactly one station reset and lowercase hex PI.
    dev.push_buffer(
        protocol::TAVARUA_BUF_PS_RDS,
        Ok(build_iris_ps_payload(0x0F0D, 11, b"NEWSTAT ")),
    );
    sync_iris_events(&backend, &dev, vec![protocol::TAVARUA_EVT_NEW_PS_RDS]);
    assert!(sink.take_lines().is_empty());

    dev.push_buffer(
        protocol::TAVARUA_BUF_RT_RDS,
        Ok(build_iris_rt_payload(0x0F0D, 11, 0, b"NEW SONG")),
    );
    sync_iris_events(&backend, &dev, vec![protocol::TAVARUA_EVT_NEW_RT_RDS]);
    let confirmed_b = sink.take_lines();
    assert_eq!(confirmed_b.len(), 1, "{confirmed_b:?}");
    assert_eq!(
        confirmed_b[0].matches(r#""ps":"""#).count(),
        1,
        "{confirmed_b:?}"
    );
    assert!(confirmed_b[0].contains(r#""pi":"f0d""#), "{confirmed_b:?}");
    assert!(
        confirmed_b[0].contains(r#""rt":"NEW SONG""#),
        "{confirmed_b:?}"
    );
    assert_eq!(backend.core.trusted_pi.load(Ordering::Acquire), 0x0F0D);

    // 5. Preserve existing A -> B -> zero -> B policy.
    dev.push_buffer(
        protocol::TAVARUA_BUF_PS_RDS,
        Ok(build_iris_ps_payload(0x7703, 11, b"CAND C  ")),
    );
    sync_iris_events(&backend, &dev, vec![protocol::TAVARUA_EVT_NEW_PS_RDS]);
    assert!(sink.take_lines().is_empty());

    dev.push_buffer(
        protocol::TAVARUA_BUF_RT_RDS,
        Ok(build_iris_rt_payload(0x0000, 11, 0, b"ZERO MID")),
    );
    sync_iris_events(&backend, &dev, vec![protocol::TAVARUA_EVT_NEW_RT_RDS]);
    let mid_zero = sink.take_lines();
    assert_eq!(mid_zero.len(), 1, "{mid_zero:?}");
    assert!(!mid_zero[0].contains(r#""pi":"#), "{mid_zero:?}");

    dev.push_buffer(
        protocol::TAVARUA_BUF_RT_RDS,
        Ok(build_iris_rt_payload(0x7703, 11, 0, b"CONFIRMED C")),
    );
    sync_iris_events(&backend, &dev, vec![protocol::TAVARUA_EVT_NEW_RT_RDS]);
    let confirmed_c = sink.take_lines();
    assert_eq!(confirmed_c.len(), 1, "{confirmed_c:?}");
    assert!(confirmed_c[0].contains(r#""pi":"7703""#), "{confirmed_c:?}");
    assert!(
        confirmed_c[0].contains(r#""rt":"CONFIRMED C""#),
        "{confirmed_c:?}"
    );
    assert_eq!(backend.core.trusted_pi.load(Ordering::Acquire), 0x7703);

    // 6. Retune after 0x7703 -> zero PI leaves new station unknown until valid nonzero PI arrives.
    dev.freq_reads_khz.lock().unwrap().push_back(104_200);
    sync_iris_events(&backend, &dev, vec![protocol::TAVARUA_EVT_TUNE_SUCC]);
    let retune = sink.take_lines().join("");
    assert!(retune.contains(r#""pi":"""#), "{retune}");

    dev.push_buffer(
        protocol::TAVARUA_BUF_PS_RDS,
        Ok(build_iris_ps_payload(0x0000, 10, b"ANON PS ")),
    );
    dev.push_buffer(
        protocol::TAVARUA_BUF_RT_RDS,
        Ok(build_iris_rt_payload(0x0000, 10, 0, b"ANON RT")),
    );
    sync_iris_events(
        &backend,
        &dev,
        vec![
            protocol::TAVARUA_EVT_NEW_PS_RDS,
            protocol::TAVARUA_EVT_NEW_RT_RDS,
        ],
    );
    let anon = sink.take_lines().join("");
    assert!(anon.contains(r#""ps":"ANON PS ""#), "{anon}");
    assert!(anon.contains(r#""rt":"ANON RT""#), "{anon}");
    assert!(!anon.contains(r#""pi":"#), "{anon}");
    assert_eq!(backend.core.trusted_pi.load(Ordering::Acquire), 0);

    dev.push_buffer(
        protocol::TAVARUA_BUF_RT_RDS,
        Ok(build_iris_rt_payload(0x7709, 10, 0, b"KNOWN RT")),
    );
    sync_iris_events(&backend, &dev, vec![protocol::TAVARUA_EVT_NEW_RT_RDS]);
    let known = sink.take_lines();
    assert_eq!(known.len(), 1, "{known:?}");
    assert!(known[0].contains(r#""pi":"7709""#), "{known:?}");
    assert!(known[0].contains(r#""rt":"KNOWN RT""#), "{known:?}");

    backend.shutdown();
}
