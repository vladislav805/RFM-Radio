use std::io::{BufRead, BufReader, Write};
use std::process::{Command, Stdio};
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

use fmbin::backend::factory::{
    classify_backend_kind, is_qualcomm_v4l2_driver_name, is_rtc6226_driver_name,
    is_samsung_s610_driver_name,
};
use fmbin::backend::v4l2_qcom::state::{V4l2ScanState, V4l2ScanTerminal};
use fmbin::backend::{Backend, BackendKind, BackendResult};
use fmbin::protocol::command::{CommandHost, route_command};
use fmbin::radio::config::{SignalThreshold, StartupConfig, StartupRegion};

#[test]
fn backend_factory_classification_matches_allowlist() {
    assert!(is_qualcomm_v4l2_driver_name("radio-iris"));
    assert!(is_qualcomm_v4l2_driver_name("radio-tavarua"));
    assert!(is_qualcomm_v4l2_driver_name("RADIO-IRIS\n"));
    assert!(!is_qualcomm_v4l2_driver_name("rtc6226"));
    assert!(!is_qualcomm_v4l2_driver_name("s610"));
    assert!(!is_qualcomm_v4l2_driver_name(""));

    assert!(is_rtc6226_driver_name("rtc6226"));
    assert!(is_rtc6226_driver_name(
        "../../../../bus/i2c/drivers/rtc6226"
    ));
    assert!(!is_rtc6226_driver_name("radio-iris"));

    assert!(is_samsung_s610_driver_name("s610-radio"));
    assert!(is_samsung_s610_driver_name("S610-RADIO\n"));
    assert!(!is_samsung_s610_driver_name("radio-iris"));

    assert_eq!(
        classify_backend_kind(Some("radio-iris"), true, false, false),
        BackendKind::V4l2Qcom
    );
    assert_eq!(
        classify_backend_kind(Some("rtc6226"), true, true, false),
        BackendKind::V4l2Rtc6226
    );
    assert_eq!(
        classify_backend_kind(Some("rtc6226"), false, true, false),
        BackendKind::HciQcom
    );
    assert_eq!(
        classify_backend_kind(Some("s610-radio"), true, true, false),
        BackendKind::V4l2Exynos
    );
    assert_eq!(
        classify_backend_kind(Some("s610-radio"), false, true, false),
        BackendKind::HciQcom
    );
    assert_eq!(
        classify_backend_kind(Some("si4709"), true, false, false),
        BackendKind::None
    );
    assert_eq!(
        classify_backend_kind(Some("si4709"), true, true, false),
        BackendKind::HciQcom
    );
    assert_eq!(
        classify_backend_kind(None, true, false, false),
        BackendKind::V4l2Qcom
    );
    assert_eq!(
        classify_backend_kind(None, false, true, false),
        BackendKind::HciQcom
    );
    assert_eq!(
        classify_backend_kind(None, false, false, false),
        BackendKind::None
    );

    assert_eq!(BackendKind::V4l2Qcom.as_str(), "v4l2_qcom");
    assert_eq!(BackendKind::V4l2Rtc6226.as_str(), "v4l2_rtc6226");
    assert_eq!(BackendKind::V4l2Exynos.as_str(), "v4l2_exynos");
    assert_eq!(BackendKind::HciQcom.as_str(), "hci_qcom");
    assert_eq!(BackendKind::None.as_str(), "none");
}

struct StubBackend {
    last_signal_threshold: Mutex<SignalThreshold>,
}

impl StubBackend {
    fn new() -> Self {
        Self {
            last_signal_threshold: Mutex::new(SignalThreshold::Weak),
        }
    }
}

impl Backend for StubBackend {
    fn kind(&self) -> BackendKind {
        BackendKind::V4l2Exynos
    }
    fn init(&self) -> BackendResult {
        Ok(())
    }
    fn enable(&self, _: &StartupConfig) -> BackendResult {
        Ok(())
    }
    fn disable(&self) -> BackendResult {
        Ok(())
    }
    fn set_frequency(&self, _: u32) -> BackendResult {
        Ok(())
    }
    fn jump(&self, direction: i32) -> BackendResult<u32> {
        assert_eq!(direction, -1);
        Ok(98_700)
    }
    fn seek(&self, _: i32) -> BackendResult {
        Ok(())
    }
    fn set_power_mode(&self, _: bool) -> BackendResult {
        Ok(())
    }
    fn set_stereo(&self, _: bool) -> BackendResult {
        Ok(())
    }
    fn set_volume(&self, volume: i32) -> BackendResult {
        if volume == 7 {
            Ok(())
        } else {
            Err("ERR_VOLUME")
        }
    }
    fn set_antenna(&self, _: i32) -> BackendResult {
        Ok(())
    }
    fn set_region(&self, _: StartupRegion) -> BackendResult {
        Ok(())
    }
    fn set_spacing(&self, _: i32) -> BackendResult {
        Ok(())
    }
    fn search(&self) -> BackendResult {
        Ok(())
    }
    fn cancel_search(&self) -> BackendResult {
        Ok(())
    }
    fn start_spectrum(&self) -> BackendResult {
        Ok(())
    }
    fn cancel_spectrum(&self) -> BackendResult {
        Ok(())
    }
    fn set_auto_af(&self, _: bool) -> BackendResult {
        Ok(())
    }
    fn set_soft_mute(&self, _: bool) -> BackendResult {
        Ok(())
    }
    fn set_notch_filter(&self, _: i32) -> BackendResult {
        Ok(())
    }
    fn set_signal_threshold(&self, threshold: SignalThreshold) -> BackendResult {
        *self.last_signal_threshold.lock().unwrap() = threshold;
        Ok(())
    }
    fn set_slimbus(&self, _: bool) -> BackendResult {
        Ok(())
    }
    fn request_signal_metric(&self) -> bool {
        false
    }
    fn shutdown(&self) {}
}

struct PanicHost {
    shutdown_count: AtomicUsize,
    allow_shutdown: bool,
}

impl CommandHost for PanicHost {
    fn backend(&self) -> Option<&dyn Backend> {
        panic!("command should not request backend");
    }

    fn shutdown_backend(&self) {
        assert!(self.allow_shutdown, "unexpected shutdown");
        self.shutdown_count.fetch_add(1, Ordering::SeqCst);
    }
}

struct MockHost<'a> {
    backend: Option<&'a StubBackend>,
}

impl CommandHost for MockHost<'_> {
    fn backend(&self) -> Option<&dyn Backend> {
        self.backend.map(|b| b as &dyn Backend)
    }

    fn shutdown_backend(&self) {
        panic!("unexpected shutdown");
    }
}

#[test]
fn command_router_validates_and_dispatches() {
    let invalid_cases = [
        ("   ", "ERR_UNK_CMD"),
        ("unknown", "ERR_UNK_CMD"),
        ("init extra", "ERR_IVD_CFG"),
        ("disable extra", "ERR_IVD_CFG"),
        ("shutdown extra", "ERR_IVD_CFG"),
        ("exit extra", "ERR_IVD_CFG"),
        ("searchhw extra", "ERR_IVD_CFG"),
        ("search_cancel extra", "ERR_IVD_CFG"),
        ("setfreq", "ERR_IVD_FRQ"),
        ("setfreq abc", "ERR_IVD_CFG"),
        ("setfreq 0", "ERR_IVD_CFG"),
        ("setfreq 101", "ERR_IVD_CFG"),
        ("setfreq 75999", "ERR_IVD_CFG"),
        ("setfreq 108001", "ERR_IVD_CFG"),
        ("setfreq -100", "ERR_IVD_CFG"),
        ("setfreq +101100", "ERR_IVD_CFG"),
        ("setfreq 101100 extra", "ERR_IVD_CFG"),
        ("jump", "ERR_IVD_FRQ"),
        ("jump abc", "ERR_IVD_CFG"),
        ("jump 0", "ERR_IVD_CFG"),
        ("jump 2", "ERR_IVD_CFG"),
        ("jump +1", "ERR_IVD_CFG"),
        ("jump 1 extra", "ERR_IVD_CFG"),
        ("seekhw", "ERR_IVD_FRQ"),
        ("seekhw abc", "ERR_IVD_CFG"),
        ("seekhw 0", "ERR_IVD_CFG"),
        ("seekhw -2", "ERR_IVD_CFG"),
        ("seekhw 1 extra", "ERR_IVD_CFG"),
        ("power_mode", "ERR_IVD_FRQ"),
        ("power_mode invalid", "ERR_IVD_CFG"),
        ("power_mode low extra", "ERR_IVD_CFG"),
        ("set_stereo", "ERR_IVD_FRQ"),
        ("set_stereo invalid", "ERR_IVD_CFG"),
        ("set_stereo 2", "ERR_IVD_CFG"),
        ("set_stereo 1 extra", "ERR_IVD_CFG"),
        ("set_antenna", "ERR_IVD_FRQ"),
        ("set_antenna abc", "ERR_IVD_CFG"),
        ("set_antenna -1", "ERR_IVD_CFG"),
        ("set_antenna 256", "ERR_IVD_CFG"),
        ("set_antenna 0 extra", "ERR_IVD_CFG"),
        ("auto_af", "ERR_IVD_FRQ"),
        ("auto_af invalid", "ERR_IVD_CFG"),
        ("auto_af 2", "ERR_IVD_CFG"),
        ("slimbus", "ERR_IVD_FRQ"),
        ("slimbus invalid", "ERR_IVD_CFG"),
        ("set_volume", "ERR_IVD_FRQ"),
        ("set_volume abc", "ERR_IVD_CFG"),
        ("set_volume -1", "ERR_IVD_CFG"),
        ("set_volume 16", "ERR_IVD_CFG"),
        ("set_volume +5", "ERR_IVD_CFG"),
        ("set_volume 7 extra", "ERR_IVD_CFG"),
        ("set_force_use 1", "ERR_IVD_FRQ"),
        ("set_force_use abc 0", "ERR_IVD_CFG"),
        ("set_force_use 1 def", "ERR_IVD_CFG"),
        ("set_force_use -1 0", "ERR_IVD_CFG"),
        ("set_force_use 1 -1", "ERR_IVD_CFG"),
        ("set_force_use 1 0 extra", "ERR_IVD_CFG"),
        ("enable freq=98500", "ERR_IVD_CFG"),
        ("set_region xx", "ERR_IVD_CFG"),
        ("set_region eu extra", "ERR_IVD_CFG"),
        ("set_spacing 75", "ERR_IVD_CFG"),
        ("set_spacing 100 extra", "ERR_IVD_CFG"),
        ("set_soft_mute 1 extra", "ERR_IVD_CFG"),
        ("set_soft_mute invalid", "ERR_IVD_CFG"),
        ("set_notch_filter 3", "ERR_IVD_CFG"),
        ("set_signal_threshold", "ERR_IVD_CFG"),
        ("set_signal_threshold 1", "ERR_IVD_CFG"),
        ("set_signal_threshold unknown", "ERR_IVD_CFG"),
        ("set_signal_threshold weak extra", "ERR_IVD_CFG"),
    ];

    for (cmd, expected_err) in invalid_cases {
        let host = PanicHost {
            shutdown_count: AtomicUsize::new(0),
            allow_shutdown: false,
        };
        let res = route_command(cmd, &host);
        assert!(!res.ok, "expected error for `{cmd}`");
        assert_eq!(res.data, expected_err, "wrong error for `{cmd}`");
    }

    // Missing backend -> ERR_UNSUPPORTED.
    let missing = MockHost { backend: None };
    let res = route_command("init", &missing);
    assert!(!res.ok);
    assert_eq!(res.data, "ERR_UNSUPPORTED");

    // Jump, volume, booleans, power_mode, antenna, signal threshold, force_use.
    let stub = StubBackend::new();
    let host = MockHost {
        backend: Some(&stub),
    };
    let res = route_command("  jump   -1 ", &host);
    assert!(res.ok);
    assert_eq!(res.data, "98700");

    for cmd in [
        "setfreq 101100",
        "seekhw 1",
        "seekhw -1",
        "power_mode low",
        "power_mode normal",
        "set_stereo 0",
        "set_stereo 1",
        "set_stereo false",
        "set_stereo true",
        "auto_af 0",
        "auto_af 1",
        "auto_af false",
        "auto_af true",
        "slimbus 0",
        "slimbus 1",
        "slimbus false",
        "slimbus true",
        "set_soft_mute 0",
        "set_soft_mute 1",
        "set_soft_mute false",
        "set_soft_mute true",
        "extended_signal_info 0",
        "extended_signal_info 1",
        "extended_signal_info false",
        "extended_signal_info true",
        "set_antenna 0",
        "set_antenna 255",
    ] {
        let res = route_command(cmd, &host);
        assert!(res.ok, "expected ok for `{cmd}`, got {:?}", res.data);
    }

    let res = route_command("set_volume 7", &host);
    assert!(res.ok);
    assert_eq!(res.data, "ok");

    let res = route_command("set_volume 8", &host);
    assert!(!res.ok);
    assert_eq!(res.data, "ERR_VOLUME");

    let res = route_command("spectrum", &host);
    assert!(res.ok);
    assert_eq!(res.data, "ok");

    let res = route_command("spectrum_cancel", &host);
    assert!(res.ok);
    assert_eq!(res.data, "ok");

    let res = route_command("spectrum extra", &host);
    assert!(!res.ok);
    assert_eq!(res.data, "ERR_IVD_CFG");

    for (cmd, expected) in [
        ("set_signal_threshold very_weak", SignalThreshold::VeryWeak),
        ("set_signal_threshold weak", SignalThreshold::Weak),
        ("set_signal_threshold strong", SignalThreshold::Strong),
        (
            "set_signal_threshold very_strong",
            SignalThreshold::VeryStrong,
        ),
    ] {
        let res = route_command(cmd, &host);
        assert!(res.ok);
        assert_eq!(*stub.last_signal_threshold.lock().unwrap(), expected);
    }

    let no_backend = PanicHost {
        shutdown_count: AtomicUsize::new(0),
        allow_shutdown: true,
    };
    let res = route_command("set_force_use 1 0", &no_backend);
    assert!(res.ok);
    assert_eq!(res.data, "ok");

    for cmd in ["shutdown", "exit"] {
        no_backend.shutdown_count.store(0, Ordering::SeqCst);
        let res = route_command(cmd, &no_backend);
        assert!(res.ok);
        assert_eq!(no_backend.shutdown_count.load(Ordering::SeqCst), 1);
    }
}

#[test]
fn v4l2_scan_state_tracks_seek_scan_and_cancel() {
    let mut s = V4l2ScanState::new();
    assert!(!s.busy());

    // Early tune arriving while seek is starting completes when start_seek runs.
    s.on_tune_requested();
    assert!(s.begin_seek());
    assert!(!s.on_tune(90_000)); // consumes pending tune
    assert!(!s.on_tune(95_000)); // records seek_tune_seen
    assert_eq!(s.start_seek(), (true, true));
    assert!(!s.busy());

    // Full scan collects deduplicated sorted stations.
    assert!(s.start());
    assert!(s.busy());
    assert!(!s.on_tune(101_100));
    assert_eq!(s.on_scan_next(0), 101_100);
    assert_eq!(s.on_scan_next(88_500), 88_500);
    assert_eq!(s.station_count(), 2);
    assert_eq!(
        s.on_seek_complete(),
        V4l2ScanTerminal::Completed(vec![88_500, 101_100])
    );
    assert!(!s.busy());

    // Cancel path.
    assert!(s.start());
    assert!(s.begin_cancel());
    assert_eq!(s.on_seek_complete(), V4l2ScanTerminal::Cancelled);
    assert!(!s.busy());
}

#[test]
fn fmbin_subprocess_probe_and_stdio_protocol() {
    let bin = env!("CARGO_BIN_EXE_fmbin");

    let probe = Command::new(bin).arg("--probe").output().unwrap();
    assert!(probe.status.success());
    let kind = String::from_utf8(probe.stdout).unwrap();
    assert!(
        [
            "v4l2_qcom",
            "v4l2_rtc6226",
            "v4l2_exynos",
            "hci_qcom",
            "none"
        ]
        .contains(&kind.trim()),
        "unexpected --probe output: {kind:?}"
    );

    // Spawn interactive process: verify ready handshake, invalid frame tolerance, and exit.
    let mut child = Command::new(bin)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();

    let mut stdin = child.stdin.take().unwrap();
    let mut reader = BufReader::new(child.stdout.take().unwrap());

    let mut ready_line = String::new();
    reader.read_line(&mut ready_line).unwrap();
    let ready: serde_json::Value = serde_json::from_str(&ready_line).unwrap();
    assert_eq!(ready["type"], "ready");
    assert!(ready["pid"].as_i64().unwrap() > 0);
    assert!(ready["backend"].as_str().is_some());

    writeln!(stdin, "bad frame without tab").unwrap();
    writeln!(stdin, "1\tunknown_cmd").unwrap();
    writeln!(stdin, "2\textended_signal_info 1").unwrap();
    writeln!(stdin, "3\textended_signal_info 2").unwrap();
    writeln!(stdin, "4\texit").unwrap();
    stdin.flush().unwrap();

    let mut line1 = String::new();
    reader.read_line(&mut line1).unwrap();
    let resp1: serde_json::Value = serde_json::from_str(&line1).unwrap();
    assert_eq!(
        resp1,
        serde_json::json!({"type": "response", "id": 1, "ok": false, "data": "ERR_UNK_CMD"})
    );

    let mut line2 = String::new();
    reader.read_line(&mut line2).unwrap();
    let resp2: serde_json::Value = serde_json::from_str(&line2).unwrap();
    assert_eq!(
        resp2,
        serde_json::json!({"type": "response", "id": 2, "ok": true, "data": "ok"})
    );

    let mut line3 = String::new();
    reader.read_line(&mut line3).unwrap();
    let resp3: serde_json::Value = serde_json::from_str(&line3).unwrap();
    assert_eq!(
        resp3,
        serde_json::json!({"type": "response", "id": 3, "ok": false, "data": "ERR_IVD_CFG"})
    );

    let mut line4 = String::new();
    reader.read_line(&mut line4).unwrap();
    let resp4: serde_json::Value = serde_json::from_str(&line4).unwrap();
    assert_eq!(
        resp4,
        serde_json::json!({"type": "response", "id": 4, "ok": true, "data": "ok"})
    );

    let status = child.wait().unwrap();
    assert!(status.success());
}

#[test]
fn mediatek_precedes_only_weak_guesses() {
    for (name, kind) in [
        ("iris", BackendKind::V4l2Qcom),
        ("rtc6226", BackendKind::V4l2Rtc6226),
        ("S610", BackendKind::V4l2Exynos),
    ] {
        assert_eq!(classify_backend_kind(Some(name), true, true, true), kind);
        assert_eq!(
            classify_backend_kind(Some(name), false, true, true),
            BackendKind::MediaTek
        );
    }
    assert_eq!(
        classify_backend_kind(None, true, true, true),
        BackendKind::MediaTek
    );
    assert_eq!(
        classify_backend_kind(Some("unknown"), true, true, true),
        BackendKind::MediaTek
    );
    assert_eq!(
        classify_backend_kind(None, false, false, false),
        BackendKind::None
    );
    assert_eq!(
        classify_backend_kind(None, false, true, false),
        BackendKind::HciQcom
    );
}
