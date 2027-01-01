use super::*;
use crate::protocol::state::{EventSink, RadioStatePatch, RecordingEventSink};
use crate::sys::v4l2::V4l2Capability;
use std::collections::VecDeque;
use std::io;
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU32, AtomicUsize};
use std::sync::{Condvar, Mutex};
use std::thread;
use std::time::Duration;

type TestGate = Arc<(Mutex<(bool, bool)>, Condvar)>;

struct FakeS610Device {
    ctrls: Mutex<Vec<(u32, i32)>>,
    freq_khz: AtomicU32,
    rssi_raw: AtomicI32,
    snr_raw: AtomicI32,
    audmode: AtomicU32,
    seek_steps: Mutex<VecDeque<Result<u32, i32>>>,
    seek_requests: Mutex<Vec<(u32, u32)>>,
    freq_writes: Mutex<Vec<u32>>,
    hw_seek_calls: AtomicUsize,
    close_calls: AtomicUsize,
    fail_get_flags: AtomicBool,
    fail_set_flags: AtomicBool,
    fail_get_freq: AtomicBool,
    flags_history: Mutex<Vec<i32>>,
    rds_batches: Mutex<VecDeque<Vec<u8>>>,
    seek_gate: Mutex<Option<TestGate>>,
}

impl FakeS610Device {
    fn new() -> Arc<Self> {
        Arc::new(Self {
            ctrls: Mutex::new(Vec::new()),
            freq_khz: AtomicU32::new(87_500),
            rssi_raw: AtomicI32::new(156), // signed -100
            snr_raw: AtomicI32::new(200),  // clamped to 127
            audmode: AtomicU32::new(v4l2::V4L2_TUNER_MODE_STEREO),
            seek_steps: Mutex::new(VecDeque::new()),
            seek_requests: Mutex::new(Vec::new()),
            freq_writes: Mutex::new(Vec::new()),
            hw_seek_calls: AtomicUsize::new(0),
            close_calls: AtomicUsize::new(0),
            fail_get_flags: AtomicBool::new(false),
            fail_set_flags: AtomicBool::new(false),
            fail_get_freq: AtomicBool::new(false),
            flags_history: Mutex::new(Vec::new()),
            rds_batches: Mutex::new(VecDeque::new()),
            seek_gate: Mutex::new(None),
        })
    }
}

impl V4l2Device for FakeS610Device {
    fn open(&self, _path: &str) -> io::Result<i32> {
        Ok(7)
    }

    fn close(&self, _fd: i32) {
        self.close_calls.fetch_add(1, Ordering::SeqCst);
    }

    fn querycap(&self, _fd: i32) -> io::Result<V4l2Capability> {
        let mut cap = V4l2Capability::default();
        cap.driver[..10].copy_from_slice(b"s610-radio");
        Ok(cap)
    }

    fn get_ctrl(&self, _fd: i32, id: u32) -> io::Result<i32> {
        match id {
            protocol::S610_CID_RSSI_CURR => Ok(self.rssi_raw.load(Ordering::SeqCst)),
            protocol::S610_CID_SNR_CURR => Ok(self.snr_raw.load(Ordering::SeqCst)),
            _ => Ok(0),
        }
    }

    fn set_ctrl(&self, _fd: i32, id: u32, value: i32) -> io::Result<()> {
        self.ctrls.lock().unwrap().push((id, value));
        Ok(())
    }

    fn get_tuner(&self, _fd: i32, tuner: &mut v4l2::V4l2Tuner) -> io::Result<()> {
        tuner.audmode = self.audmode.load(Ordering::SeqCst);
        Ok(())
    }

    fn set_tuner(&self, _fd: i32, tuner: &v4l2::V4l2Tuner) -> io::Result<()> {
        self.audmode.store(tuner.audmode, Ordering::SeqCst);
        Ok(())
    }

    fn get_frequency(&self, _fd: i32, freq: &mut v4l2::V4l2Frequency) -> io::Result<()> {
        if self.fail_get_freq.load(Ordering::SeqCst) {
            return Err(io::Error::from_raw_os_error(libc::EIO));
        }

        freq.frequency = self.freq_khz.load(Ordering::SeqCst) * protocol::S610_FREQ_MULTIPLIER;
        Ok(())
    }

    fn set_frequency(&self, _fd: i32, freq: &v4l2::V4l2Frequency) -> io::Result<()> {
        let khz = freq.frequency / protocol::S610_FREQ_MULTIPLIER;
        self.freq_writes.lock().unwrap().push(khz);
        self.freq_khz.store(khz, Ordering::SeqCst);
        Ok(())
    }

    fn hw_freq_seek(&self, _fd: i32, seek: &v4l2::V4l2HwFreqSeek) -> io::Result<()> {
        self.hw_seek_calls.fetch_add(1, Ordering::SeqCst);
        self.seek_requests
            .lock()
            .unwrap()
            .push((seek.seek_upward, seek.wrap_around));

        if let Some(gate) = self.seek_gate.lock().unwrap().clone() {
            let (lock, cv) = &*gate;
            let mut state = lock.lock().unwrap();
            state.0 = true; // entered hw_freq_seek
            cv.notify_all();

            while !state.1 {
                state = cv.wait(state).unwrap();
            }
        }

        match self.seek_steps.lock().unwrap().pop_front() {
            Some(Ok(next_freq)) => {
                self.freq_khz.store(next_freq, Ordering::SeqCst);
                Ok(())
            }
            Some(Err(code)) => Err(io::Error::from_raw_os_error(code)),
            None => Err(io::Error::from_raw_os_error(libc::EAGAIN)),
        }
    }

    fn dqbuf(&self, _fd: i32, _buf_type: u32, _index: u32, _dst: &mut [u8]) -> io::Result<usize> {
        Err(io::Error::from_raw_os_error(libc::ENOTTY))
    }

    fn read_bytes(&self, _fd: i32, dst: &mut [u8]) -> io::Result<usize> {
        if let Some(batch) = self.rds_batches.lock().unwrap().pop_front() {
            let n = batch.len().min(dst.len());
            dst[..n].copy_from_slice(&batch[..n]);
            return Ok(n);
        }

        Ok(0)
    }

    fn read_rtc6226_fifo(
        &self,
        _fd: i32,
        _fifo: v4l2::Rtc6226Fifo,
        _dst: &mut [u8; 256],
    ) -> io::Result<usize> {
        Err(io::Error::from_raw_os_error(libc::EOPNOTSUPP))
    }

    fn get_fd_flags(&self, _fd: i32) -> io::Result<i32> {
        if self.fail_get_flags.load(Ordering::SeqCst) {
            return Err(io::Error::from_raw_os_error(libc::EBADF));
        }

        Ok(libc::O_NONBLOCK)
    }

    fn set_fd_flags(&self, _fd: i32, flags: i32) -> io::Result<()> {
        if self.fail_set_flags.load(Ordering::SeqCst) {
            return Err(io::Error::from_raw_os_error(libc::EACCES));
        }

        self.flags_history.lock().unwrap().push(flags);
        Ok(())
    }

    fn poll_readable(&self, _fd: i32, _timeout_ms: i32) -> io::Result<bool> {
        if !self.rds_batches.lock().unwrap().is_empty() {
            return Ok(true);
        }

        thread::sleep(Duration::from_millis(5));
        Ok(false)
    }
}

#[test]
fn uses_fm_rx_deemphasis_on_enable_and_region_changes() {
    let dev = FakeS610Device::new();
    let backend = V4l2ExynosBackend::with_deps(dev.clone(), RecordingEventSink::new());
    let cfg = StartupConfig {
        frequency_khz: 88_100,
        region: StartupRegion::Europe,
        spacing_khz: 100,
        ..Default::default()
    };

    backend.enable(&cfg).unwrap();
    backend.set_region(StartupRegion::UnitedStates).unwrap();
    backend.set_region(StartupRegion::Japan).unwrap();
    backend.disable().unwrap();

    // Pin the Linux V4L2 control ID independently of the backend constant.
    let ctrls = dev.ctrls.lock().unwrap();
    let values: Vec<_> = ctrls
        .iter()
        .filter_map(|&(id, value)| (id == 0x00a1_0901).then_some(value))
        .collect();
    assert_eq!(values, [1, 2, 1]);
    assert!(!ctrls.iter().any(|&(id, _)| id == 0x0098_0932));
}

#[test]
fn enables_clamps_metrics_and_handles_volume_and_signal_threshold() {
    let dev = FakeS610Device::new();
    let sink = RecordingEventSink::new();
    let backend = V4l2ExynosBackend::with_deps(dev.clone(), sink.clone());

    let cfg = StartupConfig {
        frequency_khz: 101_100,
        region: StartupRegion::Europe,
        spacing_khz: 100,
        stereo: StereoMode::Auto,
        soft_mute: false,
        antenna: 0,
        auto_af: false,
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

    let ctrls = dev.ctrls.lock().unwrap().clone();
    assert!(ctrls.contains(&(protocol::S610_CID_RDS_ON, protocol::S610_RDS_ENABLE_RAW)));
    assert!(ctrls.contains(&(protocol::S610_CID_AUDIO_MUTE, protocol::S610_MUTE_OFF)));

    let lines = sink.take_lines();
    let has_metrics = lines
        .iter()
        .any(|l| l.contains(r#""rmssi":-100"#) && l.contains(r#""sinr":127"#));
    assert!(
        has_metrics,
        "expected signed RSSI -100 and clamped SNR 127 in {lines:?}"
    );

    // Signal threshold Weak (-100 dBm -> 156 unsigned byte).
    backend.set_signal_threshold(SignalThreshold::Weak).unwrap();
    assert_eq!(
        dev.ctrls.lock().unwrap().last(),
        Some(&(protocol::S610_CID_RSSI_TH, 156))
    );

    // Volume clamps to 0..=15.
    backend.set_volume(99).unwrap();
    assert_eq!(
        dev.ctrls.lock().unwrap().last(),
        Some(&(protocol::S610_CID_AUDIO_VOLUME, 15))
    );

    // Japan region clamps frequency to S610 upper edge 90000 kHz.
    backend.set_region(StartupRegion::Japan).unwrap();
    assert_eq!(dev.freq_khz.load(Ordering::SeqCst), 90_000);

    backend.disable().unwrap();
    assert!(
        sink.take_lines()
            .contains(&r#"{"type":"disabled"}"#.to_owned())
    );
}

#[test]
fn bounded_scan_completes_on_einval_at_upper_edge_and_fails_mid_band() {
    let dev = FakeS610Device::new();
    let sink = RecordingEventSink::new();
    let backend = V4l2ExynosBackend::with_deps(dev.clone(), sink.clone());

    let cfg = StartupConfig {
        frequency_khz: 95_000,
        region: StartupRegion::Europe,
        spacing_khz: 100,
        stereo: StereoMode::Auto,
        soft_mute: true,
        antenna: 0,
        auto_af: false,
    };
    backend.enable(&cfg).unwrap();
    sink.take_lines();

    // Case 1: downward probe from 87600 finds lower edge 87500,
    // then bounded upward seeks from 87500 find 91000 and upper edge 108000 -> search_done.
    dev.freq_writes.lock().unwrap().clear();
    dev.seek_requests.lock().unwrap().clear();
    {
        let mut steps = dev.seek_steps.lock().unwrap();
        steps.push_back(Ok(87_500)); // downward probe hit
        steps.push_back(Ok(91_000));
        steps.push_back(Ok(108_000));
    }
    backend.search().unwrap();

    while backend.core.search_active.load(Ordering::Acquire) {
        thread::sleep(Duration::from_millis(5));
    }

    let lines = sink.take_lines();
    assert!(
        lines.contains(&r#"{"type":"search_done","stations":[87500,91000,108000]}"#.to_owned()),
        "lines={lines:?}"
    );
    assert_eq!(&dev.freq_writes.lock().unwrap()[..2], &[87_600, 87_500]);
    assert_eq!(
        *dev.seek_requests.lock().unwrap(),
        vec![(0, 0), (1, 0), (1, 0)]
    );

    // Case 2: downward probe finds nothing at 87500 (ENODATA), then EINVAL mid-band -> search_failed.
    {
        let mut steps = dev.seek_steps.lock().unwrap();
        steps.push_back(Err(libc::ENODATA)); // no station at 87500
        steps.push_back(Ok(93_000));
        steps.push_back(Err(libc::EINVAL));
    }
    backend.search().unwrap();

    while backend.core.search_active.load(Ordering::Acquire) {
        thread::sleep(Duration::from_millis(5));
    }

    let lines = sink.take_lines();
    assert!(
        lines.contains(&r#"{"type":"search_failed"}"#.to_owned()),
        "lines={lines:?}"
    );

    backend.shutdown();
}

#[test]
fn bounded_scan_fails_on_persistent_eagain_and_fd_flag_errors_and_restores_nonblock() {
    let dev = FakeS610Device::new();
    let sink = RecordingEventSink::new();
    let backend = V4l2ExynosBackend::with_deps(dev.clone(), sink.clone());

    let cfg = StartupConfig {
        frequency_khz: 95_000,
        region: StartupRegion::Europe,
        spacing_khz: 100,
        stereo: StereoMode::Auto,
        soft_mute: true,
        antenna: 0,
        auto_af: false,
    };
    backend.enable(&cfg).unwrap();
    sink.take_lines();

    // Case 1: persistent EAGAIN on the very first step -> strictly one search_failed, no search_done.
    dev.flags_history.lock().unwrap().clear();
    dev.seek_steps.lock().unwrap().push_back(Err(libc::EAGAIN));
    backend.search().unwrap();

    while backend.core.search_active.load(Ordering::Acquire) {
        thread::sleep(Duration::from_millis(5));
    }

    let lines = sink.take_lines();
    assert_eq!(
        lines
            .iter()
            .filter(|l| l.as_str() == r#"{"type":"search_failed"}"#)
            .count(),
        1,
        "lines={lines:?}"
    );
    assert!(
        !lines.iter().any(|l| l.contains("search_done")),
        "lines={lines:?}"
    );
    // O_NONBLOCK was cleared (0) and restored (O_NONBLOCK) around seek.
    let flags = dev.flags_history.lock().unwrap().clone();
    assert!(flags.len() >= 2 && flags[0] == 0 && flags[1] == libc::O_NONBLOCK);

    // Case 2: mid-band persistent EAGAIN after lower-edge probe and finding 93000 -> search_failed, no search_done.
    {
        let mut steps = dev.seek_steps.lock().unwrap();
        steps.push_back(Err(libc::ENODATA)); // no station at 87500
        steps.push_back(Ok(93_000));
        steps.push_back(Err(libc::EAGAIN));
    }
    backend.search().unwrap();

    while backend.core.search_active.load(Ordering::Acquire) {
        thread::sleep(Duration::from_millis(5));
    }

    let lines = sink.take_lines();
    assert!(
        lines.contains(&r#"{"type":"search_progress","count":1}"#.to_owned()),
        "lines={lines:?}"
    );
    assert_eq!(
        lines
            .iter()
            .filter(|l| l.as_str() == r#"{"type":"search_failed"}"#)
            .count(),
        1,
        "lines={lines:?}"
    );
    assert!(
        !lines.iter().any(|l| l.contains("search_done")),
        "lines={lines:?}"
    );

    // Case 3: set_fd_flags failure aborts before invoking hw_freq_seek and emits search_failed.
    dev.hw_seek_calls.store(0, Ordering::SeqCst);
    dev.fail_set_flags.store(true, Ordering::SeqCst);
    backend.search().unwrap();

    while backend.core.search_active.load(Ordering::Acquire) {
        thread::sleep(Duration::from_millis(5));
    }

    dev.fail_set_flags.store(false, Ordering::SeqCst);
    assert_eq!(dev.hw_seek_calls.load(Ordering::SeqCst), 0);
    let lines = sink.take_lines();
    assert_eq!(
        lines
            .iter()
            .filter(|l| l.as_str() == r#"{"type":"search_failed"}"#)
            .count(),
        1,
        "lines={lines:?}"
    );
    assert!(
        !lines.iter().any(|l| l.contains("search_done")),
        "lines={lines:?}"
    );

    backend.shutdown();
}

fn encode_s610_group(a: u16, b: u16, c: u16, d: u16) -> Vec<u8> {
    let mut out = Vec::with_capacity(12);
    for (word, blk_type) in [(a, 0u8), (b, 1u8), (c, 2u8), (d, 3u8)] {
        let le = word.to_le_bytes();
        out.push(le[0]);
        out.push(le[1]);
        out.push(blk_type); // errors = 0
    }
    out
}

#[test]
fn rds_worker_cannot_publish_stale_ps_after_station_reset() {
    struct GatedSink {
        inner: Arc<RecordingEventSink>,
        gate_on_ps: Mutex<Option<TestGate>>,
    }

    impl EventSink for GatedSink {
        fn send_radio_state_patch(&self, patch: &RadioStatePatch) -> bool {
            let is_old_ps = patch.ps.as_deref() == Some("OLDPS");
            let sent = self.inner.send_radio_state_patch(patch);
            let gate = is_old_ps
                .then(|| self.gate_on_ps.lock().unwrap().take())
                .flatten();

            if let Some(gate) = gate {
                let (lock, cv) = &*gate;
                let mut st = lock.lock().unwrap();
                st.0 = true;
                cv.notify_all();

                while !st.1 {
                    st = cv.wait(st).unwrap();
                }
            }

            sent
        }

        fn send_native_event(&self, event_type: &str) -> bool {
            self.inner.send_native_event(event_type)
        }

        fn send_search_progress(&self, count: usize) -> bool {
            self.inner.send_search_progress(count)
        }

        fn send_search_done(&self, stations: &[i32]) -> bool {
            self.inner.send_search_done(stations)
        }

        fn send_spectrum_point(
            &self,
            frequency_khz: i32,
            rmssi: Option<i32>,
            sinr: Option<i32>,
        ) -> bool {
            self.inner.send_spectrum_point(frequency_khz, rmssi, sinr)
        }

        fn send_spectrum_done(&self, cancelled: bool) -> bool {
            self.inner.send_spectrum_done(cancelled)
        }
    }

    let dev = FakeS610Device::new();
    let gate = Arc::new((Mutex::new((false, false)), Condvar::new()));
    let sink = Arc::new(GatedSink {
        inner: RecordingEventSink::new(),
        gate_on_ps: Mutex::new(Some(Arc::clone(&gate))),
    });
    let backend = Arc::new(V4l2ExynosBackend::with_deps(dev.clone(), sink.clone()));

    let cfg = StartupConfig {
        frequency_khz: 101_100,
        region: StartupRegion::Europe,
        spacing_khz: 100,
        stereo: StereoMode::Auto,
        soft_mute: false,
        antenna: 0,
        auto_af: false,
    };
    backend.enable(&cfg).unwrap();
    sink.inner.take_lines();

    // Feed 3 full cycles of 0A groups for PS="OLDPS   " (1st group seeds PI, then 2 confirmed PS cycles).
    let mut rds = Vec::new();
    for _ in 0..3 {
        rds.extend(encode_s610_group(
            0x7251,
            0x0520,
            0xE000,
            u16::from_be_bytes(*b"OL"),
        ));
        rds.extend(encode_s610_group(
            0x7251,
            0x0521,
            0xE000,
            u16::from_be_bytes(*b"DP"),
        ));
        rds.extend(encode_s610_group(
            0x7251,
            0x0522,
            0xE000,
            u16::from_be_bytes(*b"S "),
        ));
        rds.extend(encode_s610_group(
            0x7251,
            0x0523,
            0xE000,
            u16::from_be_bytes(*b"  "),
        ));
    }
    dev.rds_batches.lock().unwrap().push_back(rds);

    // Wait until rds_worker publishes OLDPS and pauses inside send_radio_state_patch (holding rds_decoder).
    {
        let (lock, cv) = &*gate;
        let mut st = lock.lock().unwrap();
        while !st.0 {
            st = cv.wait(st).unwrap();
        }
    }

    // Trigger retune/reset on another thread — it must block on rds_decoder until OLDPS finishes,
    // guaranteeing the reset patch is ALWAYS ordered after OLDPS (never before it).
    let b_retune = Arc::clone(&backend);
    let retune_thread = thread::spawn(move || {
        b_retune.set_frequency(104_500).unwrap();
    });

    thread::sleep(Duration::from_millis(20));

    {
        let (lock, cv) = &*gate;
        let mut st = lock.lock().unwrap();
        st.1 = true;
        cv.notify_all();
    }

    retune_thread.join().unwrap();
    backend.shutdown();

    let lines = sink.inner.take_lines();
    let old_ps_idx = lines
        .iter()
        .position(|l| l.contains(r#""ps":"OLDPS""#))
        .expect("expected OLDPS publication");
    let reset_idx = lines
        .iter()
        .position(|l| l.contains(r#""ps":"""#))
        .expect("expected reset publication");
    assert!(
        old_ps_idx < reset_idx,
        "stale OLDPS appeared after reset: {lines:?}"
    );
    assert!(
        !lines[reset_idx + 1..]
            .iter()
            .any(|l| l.contains(r#""ps":"OLDPS""#)),
        "stale OLDPS leaked after reset: {lines:?}"
    );
}

#[test]
fn hung_seek_ioctl_respects_stop_timeout_and_prevents_fd_close_or_overlap() {
    let dev = FakeS610Device::new();
    let gate = Arc::new((Mutex::new((false, false)), Condvar::new()));
    *dev.seek_gate.lock().unwrap() = Some(Arc::clone(&gate));

    let sink = RecordingEventSink::new();
    let backend = V4l2ExynosBackend::with_deps_and_stop_timeout(dev.clone(), sink, 40);

    let cfg = StartupConfig {
        frequency_khz: 95_000,
        region: StartupRegion::Europe,
        spacing_khz: 100,
        stereo: StereoMode::Auto,
        soft_mute: false,
        antenna: 0,
        auto_af: false,
    };
    backend.enable(&cfg).unwrap();
    backend.search().unwrap();

    // Wait until search_worker enters the blocked hw_freq_seek ioctl.
    {
        let (lock, cv) = &*gate;
        let mut st = lock.lock().unwrap();
        while !st.0 {
            st = cv.wait(st).unwrap();
        }
    }

    // cancel_search must return Err within the bounded timeout instead of hanging.
    assert!(backend.cancel_search().is_err());
    // Overlapping seek/search/enable must be rejected while the hung worker owns fd.
    assert!(backend.search().is_err());
    assert!(backend.seek(1).is_err());
    assert!(backend.enable(&cfg).is_err());
    // disable must not deadlock on ioctl_lock and must not close fd while worker is running.
    assert!(backend.disable().is_err());
    assert_eq!(dev.close_calls.load(Ordering::SeqCst), 0);

    // Release the hung ioctl so the background worker exits cleanly before test teardown.
    {
        let (lock, cv) = &*gate;
        let mut st = lock.lock().unwrap();
        st.1 = true;
        cv.notify_all();
    }

    while backend.core.is_search_worker_running() {
        thread::sleep(Duration::from_millis(5));
    }

    backend.shutdown();
    assert_eq!(dev.close_calls.load(Ordering::SeqCst), 1);
}

#[test]
fn seek_does_not_emit_done_when_get_frequency_fails() {
    let dev = FakeS610Device::new();
    let sink = RecordingEventSink::new();
    let backend = V4l2ExynosBackend::with_deps(dev.clone(), sink.clone());

    let cfg = StartupConfig {
        frequency_khz: 95_000,
        region: StartupRegion::Europe,
        spacing_khz: 100,
        stereo: StereoMode::Auto,
        soft_mute: false,
        antenna: 0,
        auto_af: false,
    };
    backend.enable(&cfg).unwrap();
    sink.take_lines();

    dev.seek_steps.lock().unwrap().push_back(Ok(99_100));
    dev.fail_get_freq.store(true, Ordering::SeqCst);
    backend.seek(1).unwrap();

    while backend.core.is_search_worker_running() {
        thread::sleep(Duration::from_millis(5));
    }

    let lines = sink.take_lines();
    assert!(
        !lines.iter().any(|l| l.contains("seek_done")),
        "seek_done must not be emitted when get_frequency fails: {lines:?}"
    );
    assert_eq!(
        backend.core.current_frequency_khz.load(Ordering::Acquire),
        95_000
    );

    backend.shutdown();
}

#[test]
fn spectrum_sweeps_at_50khz_and_restores_spacing_and_frequency() {
    let dev = FakeS610Device::new();
    let sink = RecordingEventSink::new();
    let backend = V4l2ExynosBackend::with_deps(dev.clone(), sink.clone());

    let cfg = StartupConfig {
        frequency_khz: 82_500,
        region: StartupRegion::Japan, // 76000..90000 kHz -> 281 points
        spacing_khz: 100,
        stereo: StereoMode::Auto,
        soft_mute: false,
        antenna: 0,
        auto_af: false,
    };
    backend.enable(&cfg).unwrap();
    sink.take_lines();

    backend.start_spectrum().unwrap();
    while backend.core.is_search_worker_running() {
        thread::sleep(Duration::from_millis(5));
    }

    let lines = sink.take_lines();
    let point_count = lines
        .iter()
        .filter(|l| l.contains(r#""type":"spectrum_point""#))
        .count();
    assert_eq!(point_count, 281);
    assert!(
        lines
            .iter()
            .any(|l| l.contains(r#"{"type":"spectrum_done","cancelled":false}"#)),
        "lines={lines:?}"
    );
    // Spacing restored to 100 kHz and original frequency 82500 kHz restored.
    assert_eq!(dev.freq_khz.load(Ordering::SeqCst), 82_500);
    let spacing_writes: Vec<i32> = dev
        .ctrls
        .lock()
        .unwrap()
        .iter()
        .filter(|(id, _)| *id == protocol::S610_CID_CH_SPACING)
        .map(|(_, v)| *v)
        .collect();
    assert_eq!(
        spacing_writes.last().copied(),
        Some(protocol::S610_SPACING_100_KHZ)
    );

    backend.shutdown();
}
