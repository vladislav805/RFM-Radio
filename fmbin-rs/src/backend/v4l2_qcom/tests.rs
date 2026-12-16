use super::*;
use crate::protocol::state::RecordingEventSink;
use crate::sys::v4l2::{V4l2Capability, V4l2Device};
use std::collections::{HashMap, VecDeque};
use std::io;

struct FakeQcomSysOps {
    mode: types::V4l2BootstrapMode,
    props: Mutex<HashMap<String, String>>,
    shell_rc: AtomicI32,
    shell_cmds: Mutex<Vec<String>>,
    dev: Arc<FakeV4l2>,
}

impl FakeQcomSysOps {
    fn direct(dev: Arc<FakeV4l2>) -> Arc<Self> {
        Arc::new(Self {
            mode: types::V4l2BootstrapMode::Direct,
            props: Mutex::new(HashMap::new()),
            shell_rc: AtomicI32::new(0),
            shell_cmds: Mutex::new(Vec::new()),
            dev,
        })
    }

    fn firmware(dev: Arc<FakeV4l2>, hw_fm_init: &str, shell_rc: i32) -> Arc<Self> {
        let mut props = HashMap::new();
        props.insert("hw.fm.init".into(), hw_fm_init.into());
        Arc::new(Self {
            mode: types::V4l2BootstrapMode::FirmwareThenDirect,
            props: Mutex::new(props),
            shell_rc: AtomicI32::new(shell_rc),
            shell_cmds: Mutex::new(Vec::new()),
            dev,
        })
    }
}

impl QcomSysOps for FakeQcomSysOps {
    fn sleep_us(&self, usec: u64) {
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
        self.props.lock().unwrap().insert(name.into(), value.into());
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

    fn select_bootstrap_mode(&self) -> types::V4l2BootstrapMode {
        self.mode
    }

    fn interrupt_event_thread(&self, _handle: ThreadHandle) {
        self.dev.wake_waiters();
    }
}

struct FakeV4l2 {
    ctrls_written: Mutex<Vec<(u32, i32)>>,
    freq_writes_khz: Mutex<Vec<u32>>,
    seeks: Mutex<Vec<v4l2::V4l2HwFreqSeek>>,
    events: Mutex<(VecDeque<io::Result<Vec<u8>>>, bool)>,
    events_cv: std::sync::Condvar,
    sinr_value: Mutex<Option<i32>>,
    tuner_signal: AtomicI32,
    tuner_rxsubchans: AtomicI32,
    dqbuf_enotty: AtomicBool,
    fail_rds_on: AtomicBool,
    reject_dwell_zero: AtomicBool,
    reject_sinr_th: AtomicBool,
}

impl FakeV4l2 {
    fn new() -> Arc<Self> {
        Arc::new(Self {
            ctrls_written: Mutex::new(Vec::new()),
            freq_writes_khz: Mutex::new(Vec::new()),
            seeks: Mutex::new(Vec::new()),
            events: Mutex::new((VecDeque::new(), false)),
            events_cv: std::sync::Condvar::new(),
            sinr_value: Mutex::new(Some(14)),
            tuner_signal: AtomicI32::new((-72i8) as u8 as i32),
            tuner_rxsubchans: AtomicI32::new(v4l2::V4L2_TUNER_SUB_STEREO as i32),
            dqbuf_enotty: AtomicBool::new(false),
            fail_rds_on: AtomicBool::new(false),
            reject_dwell_zero: AtomicBool::new(false),
            reject_sinr_th: AtomicBool::new(false),
        })
    }

    fn push_event(&self, evt: io::Result<Vec<u8>>) {
        let mut guard = self.events.lock().unwrap();
        guard.0.push_back(evt);
        self.events_cv.notify_all();
    }

    fn wake_waiters(&self) {
        let mut guard = self.events.lock().unwrap();
        guard.1 = true;
        self.events_cv.notify_all();
    }
}

impl V4l2Device for FakeV4l2 {
    fn open(&self, _path: &str) -> io::Result<i32> {
        Ok(42)
    }

    fn close(&self, _fd: i32) {}

    fn querycap(&self, _fd: i32) -> io::Result<V4l2Capability> {
        Ok(V4l2Capability {
            version: 0x040100,
            ..V4l2Capability::default()
        })
    }

    fn get_ctrl(&self, _fd: i32, id: u32) -> io::Result<i32> {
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
        tuner.signal = self.tuner_signal.load(Ordering::SeqCst);
        tuner.rxsubchans = self.tuner_rxsubchans.load(Ordering::SeqCst) as u32;
        tuner.rangelow = khz_to_freq(87_500);
        tuner.rangehigh = khz_to_freq(108_000);
        Ok(())
    }

    fn set_tuner(&self, _fd: i32, _tuner: &v4l2::V4l2Tuner) -> io::Result<()> {
        Ok(())
    }

    fn get_frequency(&self, _fd: i32, freq: &mut v4l2::V4l2Frequency) -> io::Result<()> {
        freq.frequency = khz_to_freq(101_100);
        Ok(())
    }

    fn set_frequency(&self, _fd: i32, freq: &v4l2::V4l2Frequency) -> io::Result<()> {
        self.freq_writes_khz
            .lock()
            .unwrap()
            .push(freq_to_khz(freq.frequency));
        Ok(())
    }

    fn hw_freq_seek(&self, _fd: i32, seek: &v4l2::V4l2HwFreqSeek) -> io::Result<()> {
        self.seeks.lock().unwrap().push(*seek);
        Ok(())
    }

    fn dqbuf(&self, _fd: i32, _buf_type: u32, _index: u32, dst: &mut [u8]) -> io::Result<usize> {
        if self.dqbuf_enotty.load(Ordering::SeqCst) {
            return Err(io::Error::from_raw_os_error(libc::ENOTTY));
        }

        let mut guard = self.events.lock().unwrap();

        while guard.0.is_empty() && !guard.1 {
            guard = self.events_cv.wait(guard).unwrap();
        }

        match guard.0.pop_front() {
            Some(Ok(bytes)) => {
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
        _fifo: v4l2::Rtc6226Fifo,
        dst: &mut [u8; 256],
    ) -> io::Result<usize> {
        let mut guard = self.events.lock().unwrap();

        while guard.0.is_empty() && !guard.1 {
            guard = self.events_cv.wait(guard).unwrap();
        }

        match guard.0.pop_front() {
            Some(Ok(bytes)) => {
                dst[..bytes.len()].copy_from_slice(&bytes);
                Ok(bytes.len())
            }
            Some(Err(e)) => Err(e),
            None => Err(io::Error::from_raw_os_error(libc::EIO)),
        }
    }

    fn get_fd_flags(&self, _fd: i32) -> io::Result<i32> {
        Ok(libc::O_NONBLOCK)
    }

    fn set_fd_flags(&self, _fd: i32, _flags: i32) -> io::Result<()> {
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
        types::V4l2BootstrapMode::Direct
    );
    assert_eq!(
        classify_v4l2_bootstrap_mode("stopped", false),
        types::V4l2BootstrapMode::FirmwareThenDirect
    );
    assert_eq!(
        classify_v4l2_bootstrap_mode("", true),
        types::V4l2BootstrapMode::FirmwareThenDirect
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
        stereo: true,
        soft_mute: true,
        antenna: 0,
        auto_af: true,
    };
    backend.enable(&cfg).unwrap();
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
        stereo: true,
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
        stereo: true,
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
        v4l2::Rtc6226Fifo::from_index(types::TAVARUA_BUF_EVENTS),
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
        .read_buffer(&mut buf, types::TAVARUA_BUF_SEARCH_LIST)
        .unwrap_err();
    assert_eq!(err_zero.raw_os_error(), Some(libc::EOPNOTSUPP));

    let err_huge = backend.core.read_buffer(&mut buf, 999).unwrap_err();
    assert_eq!(err_huge.raw_os_error(), Some(libc::EOPNOTSUPP));

    backend.shutdown();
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
        stereo: true,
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
    assert!(ctrls.contains(&(v4l2::V4L2_CID_AUDIO_MUTE, types::MuteMode::MuteBoth as i32)));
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
            .contains(&(v4l2::V4L2_CID_AUDIO_MUTE, types::MuteMode::NoMute as i32))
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
        stereo: true,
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
