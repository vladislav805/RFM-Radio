use super::*;
use crate::protocol::state::RecordingEventSink;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::thread;

#[derive(Clone, Debug)]
struct RecordedCmd {
    opcode: u16,
    params: Vec<u8>,
}

struct FakeHciTransport {
    handler: Mutex<Option<Arc<dyn HciEventHandler>>>,
    cmds: Mutex<Vec<RecordedCmd>>,
    auto_complete: AtomicBool,
    reject_disable_tx: AtomicBool,
    drop_disable_complete: AtomicBool,
    antenna_status_error: AtomicBool,
    auto_station_param: AtomicBool,
    close_calls: AtomicUsize,
}

impl FakeHciTransport {
    fn new() -> Arc<Self> {
        Arc::new(Self {
            handler: Mutex::new(None),
            cmds: Mutex::new(Vec::new()),
            auto_complete: AtomicBool::new(true),
            reject_disable_tx: AtomicBool::new(false),
            drop_disable_complete: AtomicBool::new(false),
            antenna_status_error: AtomicBool::new(false),
            auto_station_param: AtomicBool::new(false),
            close_calls: AtomicUsize::new(0),
        })
    }

    fn emit_event(&self, evt_code: u8, params: &[u8]) {
        let handler = self.handler.lock().unwrap().clone();

        if let Some(h) = handler {
            h.on_hci_event(evt_code, params);
        }
    }

    fn emit_cmd_complete(&self, opcode: u16, status: u8, extra: &[u8]) {
        let mut params = Vec::with_capacity(4 + extra.len());
        params.push(1);
        params.extend_from_slice(&opcode.to_le_bytes());
        params.push(status);
        params.extend_from_slice(extra);
        self.emit_event(protocol::HCI_EV_CMD_COMPLETE, &params);
    }

    fn emit_tune_status(&self, freq_khz: i32, rssi: i8, stereo: u8, sinr: i8) {
        let st = protocol::HciEvTuneStatus {
            sub_event: 0,
            station_freq: freq_khz,
            serv_avble: 1,
            rssi,
            stereo_prg: stereo,
            rds_sync_status: 1,
            mute_mode: 0,
            sinr,
            intf_det_th: 0,
        };
        self.emit_event(protocol::HCI_EV_TUNE_STATUS, &st.to_bytes());
    }

    fn emit_program_service(&self, pi: u16, pty: u8, tp: u8, ta: u8, ms: u8, ps8: &[u8; 8]) {
        let mut params = [0u8; 16];
        params[0..2].copy_from_slice(&pi.to_le_bytes());
        params[2] = pty;
        params[3] = tp;
        params[4] = ta;
        params[5] = ms;
        params[6] = 0;
        params[7] = 1;
        params[8..16].copy_from_slice(ps8);
        self.emit_event(protocol::HCI_EV_PROGRAM_SERVICE, &params);
    }

    fn emit_radio_text(&self, pi: u16, pty: u8, tp: u8, ab_flag: u8, text: &[u8]) {
        let mut params = Vec::with_capacity(5 + text.len() + 1);
        params.extend_from_slice(&pi.to_le_bytes());
        params.push(pty);
        params.push(tp);
        params.push(ab_flag);
        params.extend_from_slice(text);
        params.push(0x0D);
        self.emit_event(protocol::HCI_EV_RADIO_TEXT, &params);
    }

    fn emit_ext_country_code(&self, pi: u16, pty: u8, tp: u8, ecc: u8) {
        let mut params = [0u8; 11];
        params[0..2].copy_from_slice(&pi.to_le_bytes());
        params[2] = pty;
        params[3] = tp;
        params[4] = 0;
        params[5] = 0;
        params[6] = 0; // variant 0 (slow labelling ECC)
        params[7] = 0;
        params[8] = ecc; // repacked[9]
        self.emit_event(protocol::HCI_EV_EXT_COUNTRY_CODE, &params);
    }

    #[allow(clippy::too_many_arguments)]
    fn emit_rt_plus_tag(
        &self,
        pi: u16,
        pty: u8,
        tp: u8,
        toggle: u8,
        running: u8,
        t1_type: u8,
        t1_start: u8,
        t1_len_minus1: u8,
        t2_type: u8,
        t2_start: u8,
        t2_len_minus1: u8,
    ) {
        let mut params = [0u8; 13];
        params[0..2].copy_from_slice(&pi.to_le_bytes());
        params[2] = pty;
        params[3] = tp;
        params[4] = 0x0C; // ODA group 12A
        params[5] = toggle;
        params[6] = running;
        params[7] = t1_type;
        params[8] = t1_start;
        params[9] = t1_len_minus1;
        params[10] = t2_type;
        params[11] = t2_start;
        params[12] = t2_len_minus1;
        self.emit_event(protocol::HCI_EV_RT_PLUS_TAG, &params);
    }

    #[allow(clippy::too_many_arguments)]
    fn emit_raw_rds_12(&self, a: u16, b: u16, c: u16, d: u16, sa: u8, sb: u8, sc: u8, sd: u8) {
        let mut params = [0u8; 13];
        params[0] = 1;
        params[1..3].copy_from_slice(&a.to_le_bytes());
        params[3..5].copy_from_slice(&b.to_le_bytes());
        params[5..7].copy_from_slice(&c.to_le_bytes());
        params[7..9].copy_from_slice(&d.to_le_bytes());
        params[9] = sa;
        params[10] = sb;
        params[11] = sc;
        params[12] = sd;
        self.emit_event(protocol::HCI_EV_RDS_RX_DATA, &params);
    }
}

impl FmHciTransport for FakeHciTransport {
    fn init(&self, handler: Arc<dyn HciEventHandler>) -> Result<(), &'static str> {
        *self.handler.lock().unwrap() = Some(handler);
        Ok(())
    }

    fn transmit(&self, opcode: u16, payload: &[u8]) -> Result<(), i32> {
        if opcode == protocol::HCI_OP_DISABLE_RECV && self.reject_disable_tx.load(Ordering::SeqCst)
        {
            return Err(-1);
        }

        self.cmds.lock().unwrap().push(RecordedCmd {
            opcode,
            params: payload.to_vec(),
        });

        if !self.auto_complete.load(Ordering::SeqCst) {
            return Ok(());
        }

        if opcode == protocol::HCI_OP_DISABLE_RECV
            && self.drop_disable_complete.load(Ordering::SeqCst)
        {
            return Ok(());
        }

        if opcode == protocol::HCI_OP_TUNE_STATION && payload.len() == 4 {
            let freq = i32::from_le_bytes([payload[0], payload[1], payload[2], payload[3]]);
            self.emit_tune_status(freq, -78, 1, 16);
            return Ok(());
        }

        if opcode == protocol::HCI_OP_GET_CH_DET_THRESHOLD {
            self.emit_cmd_complete(opcode, protocol::FM_HC_STATUS_SUCCESS, &[3, 10, 109, 115]);
            return Ok(());
        }

        if opcode == protocol::HCI_OP_GET_STATION_PARAM {
            if self.auto_station_param.load(Ordering::SeqCst) {
                // Layout after status: [0..4]=freq, [4]=serv_avble, [5]=rssi(-64),
                // [6]=stereo, [7]=rds_sync, [8]=mute, [9]=sinr(20), [10]=intf
                let mut payload = [0u8; 11];
                payload[5] = (-64i8) as u8;
                payload[9] = 20u8;
                self.emit_cmd_complete(opcode, protocol::FM_HC_STATUS_SUCCESS, &payload);
            }
            return Ok(());
        }

        if opcode == protocol::HCI_OP_SEARCH_STATIONS {
            return Ok(());
        }

        let status = if opcode == protocol::HCI_OP_SET_ANTENNA
            && self.antenna_status_error.load(Ordering::SeqCst)
        {
            18
        } else {
            protocol::FM_HC_STATUS_SUCCESS
        };

        self.emit_cmd_complete(opcode, status, &[]);
        Ok(())
    }

    fn close(&self) {
        self.close_calls.fetch_add(1, Ordering::SeqCst);
        let handler = self.handler.lock().unwrap().clone();

        if let Some(h) = handler {
            h.on_close_done();
        }
    }
}

fn make_enabled_hci() -> (
    HciQcomBackend,
    Arc<FakeHciTransport>,
    Arc<RecordingEventSink>,
) {
    let transport = FakeHciTransport::new();
    let sink = RecordingEventSink::new();
    let backend = HciQcomBackend::with_transport(transport.clone(), sink.clone());
    backend.init().unwrap();

    {
        let mut s = backend.core.state.lock().unwrap();
        s.enabled = true;
        s.receiver_cleanup_needed = true;
    }

    (backend, transport, sink)
}

#[test]
fn enable_configures_band_stereo_raw_rds_and_tolerates_antenna_error() {
    let transport = FakeHciTransport::new();
    transport.antenna_status_error.store(true, Ordering::SeqCst);
    let sink = RecordingEventSink::new();
    let backend = HciQcomBackend::with_transport(transport.clone(), sink);

    let cfg = StartupConfig {
        frequency_khz: 102_800,
        region: StartupRegion::Europe,
        spacing_khz: 100,
        stereo: true,
        soft_mute: true,
        antenna: 0,
        auto_af: true,
    };

    backend.enable(&cfg).unwrap();
    assert!(backend.core.state.lock().unwrap().enabled);

    let cmds = transport.cmds.lock().unwrap().clone();
    let mut saw_stereo = false;
    let mut saw_raw_mask = false;
    let mut saw_proc_mask = false;
    let mut saw_tune = false;

    for cmd in &cmds {
        if cmd.opcode == protocol::HCI_OP_SET_STEREO_MODE && cmd.params.len() == 4 {
            saw_stereo = true;
            // Helium HCI uses 0 = stereo, 1 = mono.
            assert_eq!(cmd.params[0], 0);
        } else if cmd.opcode == protocol::HCI_OP_SET_RDS_GRP_MASK && cmd.params.len() == 12 {
            saw_raw_mask = true;
            let mask =
                u32::from_le_bytes([cmd.params[0], cmd.params[1], cmd.params[2], cmd.params[3]]);
            assert_eq!(mask, protocol::HCI_RAW_RDS_GROUP_MASK_DEFAULT);
        } else if cmd.opcode == protocol::HCI_OP_SET_RDS_GRP_PROC && cmd.params.len() == 4 {
            saw_proc_mask = true;
            let proc =
                i32::from_le_bytes([cmd.params[0], cmd.params[1], cmd.params[2], cmd.params[3]]);
            assert_eq!(
                proc,
                protocol::HCI_RDS_PROC_NORMAL_MASK | protocol::HCI_RDS_PROC_AF_JUMP_BIT
            );
        } else if cmd.opcode == protocol::HCI_OP_TUNE_STATION && cmd.params.len() == 4 {
            saw_tune = true;
            let freq =
                i32::from_le_bytes([cmd.params[0], cmd.params[1], cmd.params[2], cmd.params[3]]);
            assert_eq!(freq, 102_800);
        }
    }

    assert!(saw_stereo);
    assert!(saw_raw_mask);
    assert!(saw_proc_mask);
    assert!(saw_tune);
}

#[test]
fn shutdown_waits_for_disable_completion_and_closes_transport() {
    let (backend, transport, _sink) = make_enabled_hci();
    transport
        .drop_disable_complete
        .store(true, Ordering::SeqCst);

    let t_transport = Arc::clone(&transport);
    let t = thread::spawn(move || {
        thread::sleep(Duration::from_millis(30));
        t_transport.emit_cmd_complete(
            protocol::HCI_OP_DISABLE_RECV,
            protocol::FM_HC_STATUS_SUCCESS,
            &[],
        );
    });

    assert_eq!(backend.shutdown_with_timeout(500), Ok(()));
    t.join().unwrap();
    assert!(!backend.core.state.lock().unwrap().receiver_cleanup_needed);
    assert_eq!(transport.close_calls.load(Ordering::SeqCst), 1);
}

#[test]
fn shutdown_times_out_when_disable_complete_never_arrives() {
    let (backend, transport, _sink) = make_enabled_hci();
    transport
        .drop_disable_complete
        .store(true, Ordering::SeqCst);

    assert!(backend.shutdown_with_timeout(20).is_err());
    assert!(backend.core.state.lock().unwrap().receiver_cleanup_needed);
    assert_eq!(transport.close_calls.load(Ordering::SeqCst), 0);
}

#[test]
fn request_signal_metric_publishes_sinr_and_rmssi() {
    let (backend, transport, sink) = make_enabled_hci();

    assert!(backend.request_signal_metric());
    // In-flight metric request suppresses duplicates.
    assert!(!backend.request_signal_metric());

    let st = protocol::HciEvTuneStatus {
        sub_event: 0,
        station_freq: 106_300,
        serv_avble: 1,
        rssi: -79,
        stereo_prg: 1,
        rds_sync_status: 1,
        mute_mode: 0,
        sinr: 17,
        intf_det_th: 0,
    };
    let raw = st.to_bytes();
    transport.emit_cmd_complete(
        protocol::HCI_OP_GET_STATION_PARAM,
        protocol::FM_HC_STATUS_SUCCESS,
        &raw[1..],
    );

    let output = sink.take_lines().join("\n");
    assert!(output.contains(r#""sinr":17"#), "output={output}");
    assert!(output.contains(r#""rmssi":-79"#), "output={output}");
}

#[test]
fn processed_rds_events_decode_ps_tp_ta_ms_incremental_rt_rt_plus_and_ecc() {
    let (_backend, transport, sink) = make_enabled_hci();
    let pi: u16 = 0x7703;
    let pty: u8 = 11;

    transport.emit_program_service(pi, pty, 1, 0, 1, b"MAXIMUM ");
    transport.emit_program_service(pi, pty, 1, 1, 0, b"MAXIMUM ");
    transport.emit_ext_country_code(pi, pty, 1, 0xE0);
    // Incremental RadioText updates as segments arrive from controller firmware.
    transport.emit_radio_text(pi, pty, 1, 0, b"CAGE");
    transport.emit_radio_text(pi, pty, 1, 0, b"CAGE - MAKE");
    // RT+ tags: ARTIST [0..+4], TITLE [7..+4].
    transport.emit_rt_plus_tag(pi, pty, 1, 1, 1, 4, 0, 3, 1, 7, 3);

    let output = sink.take_lines().join("\n");
    assert!(output.contains(r#""pi":"7703""#), "output={output}");
    assert!(output.contains(r#""tp":true"#), "output={output}");
    assert!(output.contains(r#""ms":"music""#), "output={output}");
    assert!(output.contains(r#""ta":true"#), "output={output}");
    assert!(output.contains(r#""ms":"speech""#), "output={output}");
    assert!(output.contains(r#""country":"RU""#), "output={output}");
    assert!(output.contains(r#""ps":"MAXIMUM ""#), "output={output}");
    assert!(output.contains(r#""rt":"CAGE""#), "output={output}");
    assert!(output.contains(r#""rt":"CAGE - MAKE""#), "output={output}");
    assert!(
        output.contains(r#""ITEM.ARTIST":"CAGE""#),
        "output={output}"
    );
    assert!(output.contains(r#""ITEM.TITLE":"MAKE""#), "output={output}");
}

#[test]
fn raw_rds_decodes_valid_4a_ct_and_10a_ptyn_while_dropping_corrupted_blocks() {
    let (_backend, transport, sink) = make_enabled_hci();

    // Corrupted 10A seg 0 (blockStatus C=0x13) must be dropped.
    transport.emit_raw_rds_12(0x7730, 0xA130, 0x5858, 0x5858, 0x79, 0x7A, 0x13, 0x7D);
    // Clean 10A seg 0 + seg 1 -> "3BE3DA".
    transport.emit_raw_rds_12(0x7730, 0xA130, 0x3342, 0x4533, 0x79, 0x7A, 0x7B, 0x7D);
    transport.emit_raw_rds_12(0x7730, 0xA131, 0x4441, 0x0000, 0x79, 0x7A, 0x7B, 0x7D);

    // Corrupted 4A (blockStatus D=0x0D) must be dropped.
    let mjd: u32 = 61_386;
    let b4 = ((4u32 << 12) | ((mjd >> 15) & 0x03)) as u16;
    let c4 = (((mjd & 0x7FFF) << 1) | 1) as u16; // hour bit 4 = 1 (23)
    let d4_bad = (7u16 << 12) | (55u16 << 6) | 2;
    let d4_ok = (7u16 << 12) | (7u16 << 6) | 2; // 23:07 UTC + 1h
    transport.emit_raw_rds_12(0x7733, b4, c4, d4_bad, 0x79, 0x7A, 0x7B, 0x0D);
    transport.emit_raw_rds_12(0x7733, b4, c4, d4_ok, 0x79, 0x7A, 0x7B, 0x7D);

    let output = sink.take_lines().join("\n");
    assert!(output.contains(r#""ptyn":"3BE3DA""#), "output={output}");
    assert!(
        output.contains(r#""ct":"2026-12-13 00:07:00""#),
        "output={output}"
    );
    assert!(!output.contains("XXXX"), "output={output}");
    assert!(!output.contains("00:55:00"), "output={output}");
}

#[test]
fn scan_collects_unique_stations_and_stops_on_wrap() {
    let (backend, transport, sink) = make_enabled_hci();

    backend.search().unwrap();
    {
        let cmds = transport.cmds.lock().unwrap();
        let tune_cmds: Vec<i32> = cmds
            .iter()
            .filter(|c| c.opcode == protocol::HCI_OP_TUNE_STATION)
            .map(|c| i32::from_le_bytes(c.params[..4].try_into().unwrap()))
            .collect();
        assert_eq!(tune_cmds.last().copied(), Some(108_000));

        let scan_cmd = cmds
            .iter()
            .rev()
            .find(|c| c.opcode == protocol::HCI_OP_SEARCH_STATIONS)
            .unwrap();
        assert_eq!(scan_cmd.params[1], 0, "scan_time should be 0 (0s dwell)");

        let mute_cmd = cmds
            .iter()
            .rev()
            .find(|c| c.opcode == protocol::HCI_OP_SET_MUTE_MODE)
            .unwrap();
        assert_eq!(mute_cmd.params[0], 3, "scan should hard-mute audio");
    }

    transport.emit_tune_status(87_500, -68, 1, 16);
    transport.emit_tune_status(88_000, -70, 1, 15);
    transport.emit_tune_status(102_800, -75, 1, 12);
    transport.emit_tune_status(87_500, -68, 1, 16); // wrap triggers cancel
    transport.emit_event(protocol::HCI_EV_SEARCH_COMPLETE, &[]);

    let unmute_cmd = transport
        .cmds
        .lock()
        .unwrap()
        .iter()
        .rev()
        .find(|c| c.opcode == protocol::HCI_OP_SET_MUTE_MODE)
        .cloned()
        .unwrap();
    assert_eq!(unmute_cmd.params[0], 0, "scan completion must unmute audio");

    let output = sink.take_lines().join("\n");
    assert!(
        !output.contains(r#""frequency":108000"#),
        "internal scan-start tune must not flash in UI: output={output}"
    );
    assert!(
        output.contains(r#"{"type":"search_done","stations":[87500,88000,102800]}"#),
        "output={output}"
    );
}

#[test]
fn seek_waits_for_tune_status_when_search_complete_arrives_first() {
    let (backend, transport, sink) = make_enabled_hci();

    backend.seek(1).unwrap();
    // Controller reports SEARCH_COMPLETE before the final TUNE_STATUS.
    transport.emit_event(protocol::HCI_EV_SEARCH_COMPLETE, &[]);
    assert!(
        sink.take_lines().is_empty(),
        "seek_done must wait for TUNE_STATUS"
    );

    transport.emit_tune_status(104_200, -72, 1, 14);
    let output = sink.take_lines().join("\n");
    assert!(output.contains(r#""frequency":104200"#), "output={output}");
    assert!(
        output.contains(r#"{"type":"seek_done"}"#),
        "output={output}"
    );
}

#[test]
fn search_fails_closed_on_start_tune_timeout_and_ignores_stale_or_late_tune() {
    let transport = FakeHciTransport::new();
    transport.auto_complete.store(false, Ordering::SeqCst);
    let sink = RecordingEventSink::new();
    let backend = Arc::new(HciQcomBackend::with_transport_and_timeouts(
        transport.clone(),
        sink.clone(),
        40,
        40,
        40,
    ));
    backend.init().unwrap();
    backend.core.state.lock().unwrap().enabled = true;

    // Timeout waiting for band-edge tune must fail closed without starting scan.
    assert!(backend.search().is_err());
    assert!(
        !transport
            .cmds
            .lock()
            .unwrap()
            .iter()
            .any(|c| c.opcode == protocol::HCI_OP_SEARCH_STATIONS),
        "HCI_OP_SEARCH_STATIONS must not be sent after start tune timeout"
    );

    // Late tune confirmation for upper band edge must NOT emit scan progress or search_done.
    transport.emit_tune_status(108_000, -70, 1, 15);
    transport.emit_event(protocol::HCI_EV_SEARCH_COMPLETE, &[]);
    let output = sink.take_lines().join("\n");
    assert!(!output.contains("search_progress"), "output={output}");
    assert!(!output.contains("search_done"), "output={output}");

    // Retry: a stale EV_TUNE_STATUS from a previous frequency (102800) must NOT satisfy
    // the 108000 band-edge wait; only 108000 unlocks scan mode.
    let t_transport = Arc::clone(&transport);
    let driver = thread::spawn(move || {
        thread::sleep(Duration::from_millis(10));
        t_transport.emit_tune_status(102_800, -70, 1, 15); // stale prior tune
        thread::sleep(Duration::from_millis(10));
        t_transport.emit_tune_status(108_000, -70, 1, 15); // expected band-edge tune
    });

    backend.search().unwrap();
    driver.join().unwrap();

    transport.emit_tune_status(99_900, -70, 1, 15);
    transport.emit_event(protocol::HCI_EV_SEARCH_COMPLETE, &[]);
    let output = sink.take_lines().join("\n");
    assert!(
        output.contains(r#"{"type":"search_done","stations":[99900]}"#),
        "output={output}"
    );
}

#[test]
fn async_cmd_status_errors_and_missing_tune_status_recover_state_and_metrics() {
    let transport = FakeHciTransport::new();
    transport.auto_complete.store(false, Ordering::SeqCst);
    let sink = RecordingEventSink::new();
    let backend =
        HciQcomBackend::with_transport_and_timeouts(transport.clone(), sink.clone(), 40, 40, 40);
    backend.init().unwrap();
    backend.core.state.lock().unwrap().enabled = true;

    let emit_cmd_status = |opcode: u16, status: u8| {
        let op = opcode.to_le_bytes();
        transport.emit_event(protocol::HCI_EV_CMD_STATUS, &[status, 1, op[0], op[1]]);
    };

    // 1. CMD_STATUS error on TUNE_STATION clears tune_pending so metrics resume.
    backend.set_frequency(101_100).unwrap();
    assert!(!backend.request_signal_metric());
    emit_cmd_status(protocol::HCI_OP_TUNE_STATION, 18);
    assert!(backend.request_signal_metric());
    // Clear metric_pending via CMD_STATUS error on GET_STATION_PARAM.
    assert!(!backend.request_signal_metric());
    emit_cmd_status(protocol::HCI_OP_GET_STATION_PARAM, 18);
    assert!(backend.request_signal_metric());
    emit_cmd_status(protocol::HCI_OP_GET_STATION_PARAM, 18);

    // 2. Dropped TUNE_STATUS (no CMD_STATUS either) recovers after tune_pending_timeout_ms.
    backend.set_frequency(102_200).unwrap();
    assert!(!backend.request_signal_metric());
    thread::sleep(Duration::from_millis(50));
    assert!(backend.request_signal_metric());
    emit_cmd_status(protocol::HCI_OP_GET_STATION_PARAM, 18);

    // 3. CMD_STATUS error on SEEK clears seek_active, emits seek_done, and resumes metrics.
    sink.take_lines();
    backend.seek(1).unwrap();
    assert!(!backend.request_signal_metric());
    emit_cmd_status(protocol::HCI_OP_SEARCH_STATIONS, 18);
    assert!(
        sink.take_lines()
            .contains(&r#"{"type":"seek_done"}"#.to_owned())
    );
    assert!(backend.request_signal_metric());
    emit_cmd_status(protocol::HCI_OP_GET_STATION_PARAM, 18);

    // 4. CMD_STATUS error on SCAN clears scan_active, emits search_failed, and resumes metrics.
    transport.auto_complete.store(true, Ordering::SeqCst);
    backend.search().unwrap();
    assert!(!backend.request_signal_metric());
    emit_cmd_status(protocol::HCI_OP_SEARCH_STATIONS, 18);
    let lines = sink.take_lines();
    assert!(
        lines.contains(&r#"{"type":"search_failed"}"#.to_owned()),
        "lines={lines:?}"
    );
    assert!(
        !lines.iter().any(|l| l.contains("search_done")),
        "lines={lines:?}"
    );
    assert!(backend.request_signal_metric());
}

#[test]
fn malformed_and_short_hci_events_never_panic() {
    let (_backend, transport, sink) = make_enabled_hci();

    let all_events = [
        protocol::HCI_EV_CMD_COMPLETE,
        protocol::HCI_EV_CMD_STATUS,
        protocol::HCI_EV_TUNE_STATUS,
        protocol::HCI_EV_STEREO_STATUS,
        protocol::HCI_EV_RDS_LOCK_STATUS,
        protocol::HCI_EV_RDS_RX_DATA,
        protocol::HCI_EV_PROGRAM_SERVICE,
        protocol::HCI_EV_RADIO_TEXT,
        protocol::HCI_EV_AF_LIST,
        protocol::HCI_EV_EXT_COUNTRY_CODE,
        protocol::HCI_EV_RT_PLUS_TAG,
        protocol::HCI_EV_RT_PLUS_ID,
        protocol::HCI_EV_SEARCH_COMPLETE,
        protocol::HCI_EV_HW_ERR,
        0xFE,
    ];

    for &evt in &all_events {
        transport.emit_event(evt, &[]);
        transport.emit_event(evt, &[0xFF]);
        transport.emit_event(evt, &[0xFF, 0xFF, 0xFF]);
    }

    // Bogus length/count headers must be safely ignored.
    transport.emit_event(protocol::HCI_EV_PROGRAM_SERVICE, &[0u8; 16]); // ps_num = 0
    let mut bad_ps = [0xFFu8; 16];
    bad_ps[7] = 12; // claims 12 entries (96 bytes), only 8 bytes present
    transport.emit_event(protocol::HCI_EV_PROGRAM_SERVICE, &bad_ps);
    transport.emit_event(protocol::HCI_EV_RADIO_TEXT, &[0, 0, 0, 0, 0, 0x0D]); // empty RT
    transport.emit_event(protocol::HCI_EV_AF_LIST, &[0, 0, 0, 0, 0, 0, 25]); // truncated AF list
    transport.emit_event(protocol::HCI_EV_RDS_RX_DATA, &[255, 1, 2, 3, 4, 5]); // truncated raw RDS
    transport.emit_cmd_complete(protocol::HCI_OP_GET_STATION_PARAM, 0, &[1, 2, 3]); // short param rsp

    let output = sink.take_lines().join("\n");
    assert!(!output.contains(r#""ps":"#), "unexpected ps in {output}");
    assert!(!output.contains(r#""rt":"#), "unexpected rt in {output}");
    assert!(!output.contains(r#""af":"#), "unexpected af in {output}");
}

#[test]
fn rejected_tune_restores_confirmed_frequency_for_jump_while_allowing_rapid_jumps() {
    let (backend, transport, _sink) = make_enabled_hci();

    transport.emit_tune_status(95_000, -70, 1, 15);
    transport.auto_complete.store(false, Ordering::SeqCst);

    // Controller rejects 101.1 MHz via CMD_STATUS -> jump must step from confirmed 95.0 MHz.
    backend.set_frequency(101_100).unwrap();
    let op = protocol::HCI_OP_TUNE_STATION.to_le_bytes();
    transport.emit_event(protocol::HCI_EV_CMD_STATUS, &[18, 1, op[0], op[1]]);
    assert_eq!(backend.jump(1).unwrap(), 95_100);

    // Rapid consecutive jump while previous jump is still pending steps from 95.1 -> 95.2 MHz.
    assert_eq!(backend.jump(1).unwrap(), 95_200);
}

#[test]
fn stalled_seek_recovers_after_timeout_and_resumes_metrics_and_rds() {
    let transport = FakeHciTransport::new();
    transport.auto_complete.store(false, Ordering::SeqCst);
    let sink = RecordingEventSink::new();
    let backend =
        HciQcomBackend::with_transport_and_timeouts(transport.clone(), sink.clone(), 40, 40, 40);
    backend.init().unwrap();
    backend.core.state.lock().unwrap().enabled = true;

    let emit_cmd_status = |opcode: u16, status: u8| {
        let op = opcode.to_le_bytes();
        transport.emit_event(protocol::HCI_EV_CMD_STATUS, &[status, 1, op[0], op[1]]);
    };

    // Case 1: SEARCH_COMPLETE arrived, TUNE_STATUS lost -> seek watchdog clears seek_active.
    backend.seek(1).unwrap();
    transport.emit_event(protocol::HCI_EV_SEARCH_COMPLETE, &[]);
    assert!(!backend.request_signal_metric());
    thread::sleep(Duration::from_millis(50));
    assert!(backend.request_signal_metric());
    emit_cmd_status(protocol::HCI_OP_GET_STATION_PARAM, 18);

    // RDS resumes cleanly after recovery.
    sink.take_lines();
    transport.emit_program_service(0x7703, 11, 1, 0, 1, b"RECOVER ");
    assert!(
        sink.take_lines()
            .iter()
            .any(|l| l.contains(r#""ps":"RECOVER ""#))
    );

    // Case 2: TUNE_STATUS arrived, SEARCH_COMPLETE lost -> seek watchdog clears seek_active.
    backend.seek(1).unwrap();
    transport.emit_tune_status(98_500, -70, 1, 15);
    assert!(!backend.request_signal_metric());
    thread::sleep(Duration::from_millis(50));
    assert!(backend.request_signal_metric());
}

#[test]
fn late_confirmation_preserves_latest_jump_target() {
    let (backend, transport, sink) = make_enabled_hci();

    transport.emit_tune_status(95_000, -70, 1, 15);
    sink.take_lines();
    transport.auto_complete.store(false, Ordering::SeqCst);

    // Two rapid jumps -> 95.1 then 95.2; late confirmation for 95.1 must not revert target.
    assert_eq!(backend.jump(1).unwrap(), 95_100);
    assert_eq!(backend.jump(1).unwrap(), 95_200);
    transport.emit_tune_status(95_100, -70, 1, 15);
    assert!(sink.take_lines().is_empty());
    assert_eq!(backend.jump(1).unwrap(), 95_300);

    // Once latest target (95.3) confirms, tune_pending clears and AF jumps update normally.
    transport.emit_tune_status(95_300, -70, 1, 15);
    let output = sink.take_lines().join("\n");
    assert!(output.contains(r#""frequency":95300"#), "output={output}");

    // Spontaneous AF jump (tune_pending == false) updates frequency immediately.
    transport.emit_tune_status(104_000, -70, 1, 15);
    assert_eq!(backend.jump(1).unwrap(), 104_100);
}

#[test]
fn spectrum_sweeps_50khz_and_restores_spacing_and_frequency() {
    let (backend, transport, sink) = make_enabled_hci();
    backend.set_spectrum_timing_for_test(0, 0);
    backend.set_region(StartupRegion::Japan).unwrap(); // 76000..95000 kHz -> 381 points
    backend.set_frequency(82_500).unwrap();
    transport.auto_station_param.store(true, Ordering::SeqCst);
    transport.cmds.lock().unwrap().clear();
    sink.take_lines();

    backend.start_spectrum().unwrap();
    for _ in 0..400 {
        if !backend.core.state.lock().unwrap().spectrum_active {
            break;
        }
        thread::sleep(Duration::from_millis(5));
    }
    assert!(!backend.core.state.lock().unwrap().spectrum_active);

    let lines = sink.take_lines();
    let points: Vec<&String> = lines
        .iter()
        .filter(|l| l.contains(r#""type":"spectrum_point""#))
        .collect();
    assert_eq!(points.len(), 381);
    assert!(
        points[0].contains(r#""frequency":76000,"rmssi":-64,"sinr":20"#),
        "first point={}",
        points[0]
    );
    assert!(
        lines
            .iter()
            .any(|l| l.contains(r#"{"type":"spectrum_done","cancelled":false}"#))
    );

    // Spacing switched to 50 kHz and restored back to 100 kHz.
    let recv_confs: Vec<u8> = transport
        .cmds
        .lock()
        .unwrap()
        .iter()
        .filter(|c| c.opcode == protocol::HCI_OP_SET_RECV_CONF)
        .map(|c| c.params[1])
        .collect();
    assert_eq!(
        recv_confs,
        vec![protocol::HCI_SPACING_50_KHZ, protocol::HCI_SPACING_100_KHZ]
    );

    // Final tune restores saved frequency 82500 kHz and unmutes audio.
    let last_tune = transport
        .cmds
        .lock()
        .unwrap()
        .iter()
        .rev()
        .find(|c| c.opcode == protocol::HCI_OP_TUNE_STATION)
        .map(|c| i32::from_le_bytes(c.params[..4].try_into().unwrap()));
    assert_eq!(last_tune, Some(82_500));

    let last_mute = transport
        .cmds
        .lock()
        .unwrap()
        .iter()
        .rev()
        .find(|c| c.opcode == protocol::HCI_OP_SET_MUTE_MODE)
        .map(|c| c.params[0]);
    assert_eq!(last_mute, Some(0));
}

#[test]
fn same_station_refresh_keeps_rds_and_publishes_metrics() {
    let (backend, transport, sink) = make_enabled_hci();
    transport.emit_event(
        protocol::HCI_EV_TUNE_STATUS,
        &[0, 0, 0x90, 1, 0, 0, 0xc2, 0, 0, 0, 0x14, 0x56],
    );
    transport.emit_event(protocol::HCI_EV_RDS_LOCK_STATUS, &[1]);
    transport.emit_program_service(0x7895, 9, 0, 0, 1, b"  METRO ");
    transport.emit_radio_text(0x7895, 9, 0, 0, b"News");
    sink.take_lines();
    transport.emit_event(
        protocol::HCI_EV_TUNE_STATUS,
        &[4, 0, 0x90, 1, 0, 0, 0xbf, 0, 0, 0, 0x11, 0x73],
    );
    let lines = sink.take_lines().join("");
    assert!(
        lines.contains(r#""rmssi":-65"#) && !lines.contains("rds"),
        "{lines}"
    );
    backend.set_frequency(102400).unwrap();
    assert!(sink.take_lines().join("").contains(r#""ps":"""#));
    transport.emit_tune_status(96200, -68, 1, 20);
    transport.emit_program_service(0x7709, 9, 0, 0, 1, b"XtremeFM");
    transport.emit_radio_text(0x7709, 9, 0, 0, b"Song");
    transport.emit_raw_rds_12(0x7709, 0xA130, 0x3342, 0x4533, 0x79, 0x7A, 0x7B, 0x7D);
    transport.emit_raw_rds_12(0x7709, 0xA131, 0x4441, 0, 0x79, 0x7A, 0x7B, 0x7D);
    transport.emit_raw_rds_12(0x7709, 0x4001, 0xdf95, 0x71c2, 0x79, 0x7A, 0x7B, 0x7D);
    let initial = sink.take_lines().join("");
    assert!(
        initial.contains("ptyn") && initial.contains("ct"),
        "{initial}"
    );

    for (rssi, stereo, sinr) in [(-74, 0, 18), (-83, 1, 17)] {
        transport.emit_event(protocol::HCI_EV_STEREO_STATUS, &[1]);
        sink.take_lines();
        transport.emit_event(protocol::HCI_EV_RDS_LOCK_STATUS, &[0]);
        transport.emit_event(
            protocol::HCI_EV_TUNE_STATUS,
            &[4, 0xc8, 0x77, 1, 0, 0, rssi as u8, stereo, 0, 0, sinr, 0],
        );
        transport.emit_event(protocol::HCI_EV_RDS_LOCK_STATUS, &[1]);
        let lines = sink.take_lines().join("");
        assert!(
            lines.contains(&format!(r#""rmssi":{rssi}"#)) && !lines.contains("rds"),
            "{lines}"
        );
        transport.emit_program_service(0x7709, 9, 0, 0, 1, b"  remeFM");
        transport.emit_program_service(0x7709, 9, 0, 0, 1, b"XtremeFM");
        let ps = sink.take_lines().join("");
        assert!(ps.contains("remeFM") && ps.contains("XtremeFM") && !ps.contains(r#""rt":"""#));
    }

    // A single differing PI is quarantined; a second consecutive matching PI confirms and resets.
    transport.emit_program_service(0x7708, 9, 0, 0, 1, b"Changed ");
    assert!(sink.take_lines().is_empty());
    transport.emit_program_service(0x7708, 9, 0, 0, 1, b"Changed ");
    assert!(sink.take_lines().join("").contains(r#""rt":"""#));
}

#[test]
fn vendor_tags_follow_prefixes_and_reject_late_pi() {
    let (_backend, transport, sink) = make_enabled_hci();
    let tags = |pi, start| transport.emit_rt_plus_tag(pi, 10, 0, 0, 1, 4, start, 6, 1, 10, 13);
    tags(0x7709, 0);

    for text in [
        b"CASC".as_slice(),
        b"CASCADA",
        b"CASCADA - LAST CHRISTMAS",
        b"CASCADA - LAST CHRISTMAS",
    ] {
        transport.emit_radio_text(0x7709, 10, 0, 1, text);
    }

    let output = sink.take_lines().join("");
    assert!(output.contains("LAST CHRISTMAS") && output.contains(r#""ITEM.ARTIST":"CASCADA""#));
    tags(0x7709, 40);
    assert!(sink.take_lines().join("").contains(r#""ITEM.ARTIST":"""#));
    tags(0x7709, 0);
    assert!(sink.take_lines().join("").contains("CASCADA"));
    transport.emit_program_service(0x7708, 10, 0, 0, 1, b"Changed ");
    assert!(sink.take_lines().is_empty());
    transport.emit_radio_text(0x7708, 10, 0, 0, b"AVALAN - SOMETHING");
    let confirmed = sink.take_lines().join("");
    assert!(confirmed.contains(r#""ITEM.ARTIST":"""#));
    assert!(confirmed.contains("AVALAN - SOMETHING"));
    tags(0x7709, 0);
    assert!(sink.take_lines().is_empty());
}

#[test]
#[ignore = "Unversioned vendor offsets can fit both the previous and the next message"]
fn ambiguous_vendor_association() {
    let (_backend, transport, sink) = make_enabled_hci();
    transport.emit_radio_text(0x7709, 10, 0, 1, b"CASCADA - LAST CHRISTMAS");
    transport.emit_rt_plus_tag(0x7709, 10, 0, 1, 1, 1, 9, 10, 4, 0, 5);
    let old = sink.take_lines().join("");
    transport.emit_radio_text(0x7709, 10, 0, 0, b"AVAL");
    transport.emit_radio_text(0x7709, 10, 0, 0, b"AVALAN - SOMETHING");
    let mut iris = crate::rds::rt_plus::RtPlusContext::new(super::state::HCI_LOG);
    iris.set_text(b"TWOCOLORS - PRIMADONNA");
    let tags = crate::rds::parser::parse_rds_rt_plus_payload(
        &[8, 0, 4, 0, 20, 1, 23, 4],
        crate::rds::parser::RdsRtPlusKind::V4l2Qcom,
    )
    .unwrap();
    iris.set_tags(&tags, false);
    let wrong = iris.fields().get(4).to_owned();
    iris.set_text(b"CAMELPHAT*ELDERBROOK - COLA");
    assert_eq!(iris.fields().get(4), "CAMELPHAT*ELDERBROOK");
    assert!(
        !old.contains("CASCAD\"") && wrong.is_empty(),
        "{old} / {wrong}"
    );
}

#[test]
fn explicit_lock_loss_requires_persistent_loss_and_no_new_text() {
    let (backend, transport, sink) = make_enabled_hci();
    transport.auto_station_param.store(true, Ordering::SeqCst);
    transport.emit_tune_status(96200, -74, 0, 18);
    transport.emit_program_service(0x7709, 9, 0, 0, 1, b"XtremeFM");
    transport.emit_radio_text(0x7709, 9, 0, 0, b"News");
    sink.take_lines();

    for recovered in [true, false] {
        transport.emit_event(protocol::HCI_EV_RDS_LOCK_STATUS, &[0]);
        let mut state = backend.core.state.lock().unwrap();
        *state.sync_lost.as_mut().unwrap() = Instant::now() - Duration::from_secs(11);
        drop(state);

        if recovered {
            transport.emit_program_service(0x7709, 9, 0, 0, 1, b"  remeFM");
        }

        assert!(backend.request_signal_metric());
        let lines = sink.take_lines().join("");
        assert_eq!(lines.contains(r#""rt":"""#), !recovered, "{lines}");
    }
}

#[test]
fn transient_pi_mismatch_is_quarantined_and_auxiliary_packets_cannot_advance_guard() {
    let (_backend, transport, sink) = make_enabled_hci();
    transport.emit_tune_status(103400, -64, 1, 20);
    transport.emit_program_service(0x7709, 10, 0, 0, 1, b"  DFM   ");
    transport.emit_radio_text(0x7709, 10, 0, 0, b"BODYBANGERS - TRACK");
    transport.emit_ext_country_code(0x7709, 10, 0, 0xE0);
    transport.emit_rt_plus_tag(0x7709, 10, 0, 0, 1, 4, 0, 10, 1, 14, 4);
    sink.take_lines();

    // Phase 18 rolex_afon sequence: single differing PI 0x7F0D is quarantined without reset.
    transport.emit_event(protocol::HCI_EV_RDS_LOCK_STATUS, &[0]);
    transport.emit_radio_text(0x7F0D, 10, 0, 1, b"BODY");
    assert!(sink.take_lines().is_empty());
    assert!(_backend.core.state.lock().unwrap().sync_lost.is_some());

    // Auxiliary packets with mismatched PI are dropped and do not confirm 0x7F0D.
    transport.emit_ext_country_code(0x7F0D, 10, 0, 0xE1);
    transport.emit_rt_plus_tag(0x7F0D, 10, 0, 1, 1, 4, 0, 3, 0, 0, 0);
    transport.emit_raw_rds_12(0x7F0D, 0x4141, 0xDFB1, 0x4986, 0x79, 0x7A, 0x7B, 0x7D);
    transport.emit_raw_rds_12(0x7F0D, 0xA000, 0x4241, 0x4420, 0x79, 0x7A, 0x7B, 0x7D);
    transport.emit_raw_rds_12(0x7F0D, 0xA001, 0x5445, 0x5854, 0x79, 0x7A, 0x7B, 0x7D);
    assert!(sink.take_lines().is_empty());

    // Returning to 0x7709 clears pending candidate and updates RT without wiping PS/PI/country.
    transport.emit_radio_text(0x7709, 10, 0, 0, b"BODYBANG");
    let recovered = sink.take_lines().join("");
    assert!(recovered.contains("BODYBANG"));
    assert!(!recovered.contains(r#""ps":"""#));
    assert!(!recovered.contains(r#""country":"""#));

    // Alternating candidates stay quarantined; zero PI does not confirm.
    transport.emit_radio_text(0x7F0D, 10, 0, 0, b"ONE");
    transport.emit_radio_text(0x0000, 10, 0, 0, b"ZERO");
    transport.emit_radio_text(0x7F0E, 10, 0, 0, b"TWO");
    transport.emit_radio_text(0x7F0D, 10, 0, 0, b"THREE");
    let alt = sink.take_lines().join("");
    assert!(alt.contains("ZERO"));
    assert!(!alt.contains("ONE") && !alt.contains("TWO") && !alt.contains("THREE"));
    assert!(!alt.contains(r#""ps":"""#));

    // Second consecutive 0x7F0D confirms real station change and emits one reset.
    transport.emit_program_service(0x7F0D, 11, 0, 0, 1, b"NEWSTAT ");
    let changed = sink.take_lines().join("");
    assert!(changed.contains(r#""rt":"""#));
    assert!(changed.contains("NEWSTAT"));
    assert!(changed.contains(r#""pi":"7F0D""#));

    // New tune clears any pending candidate.
    transport.emit_radio_text(0x7703, 10, 0, 0, b"CAND");
    assert!(sink.take_lines().is_empty());
    transport.emit_tune_status(104200, -64, 1, 20);
    sink.take_lines();
    transport.emit_program_service(0x7703, 11, 0, 0, 1, b"MAXIMUM ");
    assert!(sink.take_lines().join("").contains("MAXIMUM"));
}

#[test]
fn same_freq_pi_guard_state_transitions() {
    use crate::backend::qcom_controls::{PiDecision, SameFreqPiGuard};

    let mut guard = SameFreqPiGuard::new();
    assert_eq!(guard.observe(0), PiDecision::Accept);
    assert_eq!(guard.trusted(), None);

    assert_eq!(guard.observe(0x7709), PiDecision::Accept);
    assert_eq!(guard.trusted(), Some(0x7709));
    assert!(guard.matches_trusted(0x7709));
    assert!(guard.matches_trusted(0));
    assert!(!guard.matches_trusted(0x7F0D));

    assert_eq!(guard.observe(0x7F0D), PiDecision::Quarantine);
    assert_eq!(guard.trusted(), Some(0x7709));
    assert_eq!(guard.observe(0x7709), PiDecision::Accept);
    assert_eq!(guard.trusted(), Some(0x7709));

    assert_eq!(guard.observe(0x7F0D), PiDecision::Quarantine);
    assert_eq!(guard.observe(0), PiDecision::Accept);
    assert_eq!(guard.trusted(), Some(0x7709));

    assert_eq!(guard.observe(0x7F0E), PiDecision::Quarantine);
    assert_eq!(guard.observe(0x7F0D), PiDecision::Quarantine);
    assert_eq!(guard.trusted(), Some(0x7709));

    assert_eq!(guard.observe(0x7F0D), PiDecision::ConfirmedChange);
    assert_eq!(guard.trusted(), Some(0x7F0D));
    assert_eq!(guard.observe(0x7F0D), PiDecision::Accept);

    guard.reset();
    assert_eq!(guard.trusted(), None);
    assert_eq!(guard.observe(0x7703), PiDecision::Accept);
}

#[test]
fn rt_first_publishes_initial_pi_and_preserves_identity_on_followups() {
    let (backend, transport, sink) = make_enabled_hci();
    transport.auto_station_param.store(true, Ordering::SeqCst);
    transport.emit_tune_status(103400, -64, 1, 20);
    sink.take_lines();

    // Fresh tune -> RT(A) only (leading zero + hex letters): PI published immediately, no reset.
    transport.emit_radio_text(0x0A1B, 10, 0, 0, b"FIRST RT ONLY");
    assert_eq!(
        backend.core.state.lock().unwrap().pi_guard.trusted(),
        Some(0x0A1B)
    );
    let first_rt = sink.take_lines();
    assert_eq!(first_rt.len(), 1, "{first_rt:?}");
    assert!(first_rt[0].contains(r#""pi":"0A1B""#), "{first_rt:?}");
    assert!(
        first_rt[0].contains(r#""rt":"FIRST RT ONLY""#),
        "{first_rt:?}"
    );
    assert!(!first_rt[0].contains(r#""ps":"""#), "{first_rt:?}");

    // Later PS(A) and repeated RT(A) preserve identity without redundant PI output.
    transport.emit_program_service(0x0A1B, 10, 0, 0, 1, b"  DFM   ");
    let later_ps = sink.take_lines();
    assert_eq!(later_ps.len(), 1, "{later_ps:?}");
    assert!(later_ps[0].contains(r#""ps":"  DFM   ""#), "{later_ps:?}");
    assert!(!later_ps[0].contains(r#""pi":"#), "{later_ps:?}");

    transport.emit_radio_text(0x0A1B, 10, 0, 0, b"FIRST RT ONLY");
    assert!(sink.take_lines().is_empty());

    // Sync-loss expiry clears PI and subsequent RT(A) re-publishes it cleanly.
    transport.emit_event(protocol::HCI_EV_RDS_LOCK_STATUS, &[0]);
    *backend
        .core
        .state
        .lock()
        .unwrap()
        .sync_lost
        .as_mut()
        .unwrap() = Instant::now() - Duration::from_secs(11);
    assert!(backend.request_signal_metric());
    let expired = sink.take_lines().join("");
    assert!(expired.contains(r#""pi":"""#), "{expired}");
    assert_eq!(backend.core.state.lock().unwrap().pi_guard.trusted(), None);

    transport.emit_radio_text(0x7709, 10, 0, 0, b"AFTER LOSS");
    let after_loss = sink.take_lines();
    assert_eq!(after_loss.len(), 1, "{after_loss:?}");
    assert!(after_loss[0].contains(r#""pi":"7709""#), "{after_loss:?}");
}

#[test]
fn zero_pi_omits_pi_update_and_guard_preserves_change_and_retune_invariants() {
    let (backend, transport, sink) = make_enabled_hci();
    transport.emit_tune_status(102800, -64, 1, 20);
    sink.take_lines();

    // 1. Fresh PS(0) leaves identity unknown (no "0000" or ""), PS text still emitted.
    transport.emit_program_service(0x0000, 11, 0, 0, 1, b"ZERO PS ");
    assert_eq!(backend.core.state.lock().unwrap().pi_guard.trusted(), None);
    let fresh_zero = sink.take_lines();
    assert_eq!(fresh_zero.len(), 1, "{fresh_zero:?}");
    assert!(
        fresh_zero[0].contains(r#""ps":"ZERO PS ""#),
        "{fresh_zero:?}"
    );
    assert!(!fresh_zero[0].contains(r#""pi":"#), "{fresh_zero:?}");

    // 2. PS(A) -> PS(0) -> RT(0) -> RT(A) retains A and never publishes "0000".
    transport.emit_program_service(0x7709, 10, 0, 0, 1, b"  DFM   ");
    let ps_a = sink.take_lines().join("");
    assert!(ps_a.contains(r#""pi":"7709""#), "{ps_a}");

    transport.emit_program_service(0x0000, 12, 1, 0, 1, b"DFM ALT ");
    assert_eq!(
        backend.core.state.lock().unwrap().pi_guard.trusted(),
        Some(0x7709)
    );
    let ps_zero = sink.take_lines();
    assert_eq!(ps_zero.len(), 1, "{ps_zero:?}");
    assert!(ps_zero[0].contains(r#""ps":"DFM ALT ""#), "{ps_zero:?}");
    assert!(ps_zero[0].contains(r#""pty":12"#), "{ps_zero:?}");
    assert!(!ps_zero[0].contains(r#""pi":"#), "{ps_zero:?}");

    transport.emit_radio_text(0x0000, 10, 0, 0, b"RT ZERO");
    let rt_zero = sink.take_lines();
    assert_eq!(rt_zero.len(), 1, "{rt_zero:?}");
    assert!(rt_zero[0].contains(r#""rt":"RT ZERO""#), "{rt_zero:?}");
    assert!(!rt_zero[0].contains(r#""pi":"#), "{rt_zero:?}");

    transport.emit_radio_text(0x7709, 10, 0, 0, b"RT BACK A");
    let rt_a = sink.take_lines();
    assert_eq!(rt_a.len(), 1, "{rt_a:?}");
    assert!(rt_a[0].contains(r#""rt":"RT BACK A""#), "{rt_a:?}");
    assert!(!rt_a[0].contains(r#""pi":"#), "{rt_a:?}");
    assert_eq!(
        backend.core.state.lock().unwrap().pi_guard.trusted(),
        Some(0x7709)
    );

    // 3. A -> conflicting RT(B) -> A keeps A and emits no candidate payload.
    transport.emit_radio_text(0x0F0D, 10, 0, 1, b"CONFLICT");
    assert!(sink.take_lines().is_empty());
    transport.emit_radio_text(0x7709, 10, 0, 0, b"STILL A");
    let still_a = sink.take_lines();
    assert_eq!(still_a.len(), 1, "{still_a:?}");
    assert!(still_a[0].contains(r#""rt":"STILL A""#), "{still_a:?}");
    assert!(!still_a[0].contains("CONFLICT"), "{still_a:?}");
    assert!(!still_a[0].contains(r#""ps":"""#), "{still_a:?}");
    assert!(!still_a[0].contains(r#""pi":"#), "{still_a:?}");

    // 4. A -> PS(B) -> RT(B) confirms B with exactly one station reset and formatted PI.
    transport.emit_program_service(0x0F0D, 11, 0, 0, 1, b"NEWSTAT ");
    assert!(sink.take_lines().is_empty());
    transport.emit_radio_text(0x0F0D, 11, 0, 0, b"NEW SONG");
    let confirmed_b = sink.take_lines();
    assert_eq!(confirmed_b.len(), 1, "{confirmed_b:?}");
    assert_eq!(
        confirmed_b[0].matches(r#""ps":"""#).count(),
        1,
        "{confirmed_b:?}"
    );
    assert!(confirmed_b[0].contains(r#""pi":"0F0D""#), "{confirmed_b:?}");
    assert!(
        confirmed_b[0].contains(r#""rt":"NEW SONG""#),
        "{confirmed_b:?}"
    );
    assert_eq!(
        backend.core.state.lock().unwrap().pi_guard.trusted(),
        Some(0x0F0D)
    );

    // 5. Preserve existing A -> B -> zero -> B policy.
    transport.emit_program_service(0x7703, 11, 0, 0, 1, b"CAND C  ");
    assert!(sink.take_lines().is_empty());
    transport.emit_radio_text(0x0000, 11, 0, 0, b"ZERO MID");
    let mid_zero = sink.take_lines();
    assert_eq!(mid_zero.len(), 1, "{mid_zero:?}");
    assert!(!mid_zero[0].contains(r#""pi":"#), "{mid_zero:?}");
    transport.emit_radio_text(0x7703, 11, 0, 0, b"CONFIRMED C");
    let confirmed_c = sink.take_lines();
    assert_eq!(confirmed_c.len(), 1, "{confirmed_c:?}");
    assert!(confirmed_c[0].contains(r#""pi":"7703""#), "{confirmed_c:?}");
    assert!(
        confirmed_c[0].contains(r#""rt":"CONFIRMED C""#),
        "{confirmed_c:?}"
    );
    assert_eq!(
        backend.core.state.lock().unwrap().pi_guard.trusted(),
        Some(0x7703)
    );

    // 6. Retune after 0x7703 -> zero PI leaves new station unknown until valid nonzero PI arrives.
    transport.emit_tune_status(104200, -64, 1, 20);
    let retune = sink.take_lines().join("");
    assert!(retune.contains(r#""pi":"""#), "{retune}");

    transport.emit_program_service(0x0000, 10, 0, 0, 1, b"ANON PS ");
    transport.emit_radio_text(0x0000, 10, 0, 0, b"ANON RT");
    let anon = sink.take_lines().join("");
    assert!(anon.contains(r#""ps":"ANON PS ""#), "{anon}");
    assert!(anon.contains(r#""rt":"ANON RT""#), "{anon}");
    assert!(!anon.contains(r#""pi":"#), "{anon}");
    assert_eq!(backend.core.state.lock().unwrap().pi_guard.trusted(), None);

    transport.emit_radio_text(0x7709, 10, 0, 0, b"KNOWN RT");
    let known = sink.take_lines();
    assert_eq!(known.len(), 1, "{known:?}");
    assert!(known[0].contains(r#""pi":"7709""#), "{known:?}");
    assert!(known[0].contains(r#""rt":"KNOWN RT""#), "{known:?}");
}

#[test]
fn raw_rds_block_status_and_pi_filtering_controls() {
    let (backend, transport, sink) = make_enabled_hci();
    transport.emit_tune_status(103400, -64, 1, 20);
    transport.emit_program_service(0x7709, 10, 0, 0, 1, b"   DFM  ");
    sink.take_lines();

    // 1. Fresh matching-PI positive control with real valid blockStatus bytes 79 7A 7B 7D:
    //    complete 4A CT and both 10A PTYN segments decode and emit.
    transport.emit_raw_rds_12(0x7709, 0x4141, 0xDFB1, 0x4986, 0x79, 0x7A, 0x7B, 0x7D);
    let match_ct = sink.take_lines().join("");
    assert!(
        match_ct.contains(r#""ct":"2026-12-26 23:38:00""#),
        "expected decoded 4A CT on matching PI: {match_ct}"
    );

    transport.emit_raw_rds_12(0x7709, 0xA000, 0x4446, 0x4D20, 0x79, 0x7A, 0x7B, 0x7D);
    transport.emit_raw_rds_12(0x7709, 0xA001, 0x4849, 0x5453, 0x79, 0x7A, 0x7B, 0x7D);
    let match_ptyn = sink.take_lines().join("");
    assert!(
        match_ptyn.contains(r#""ptyn":"DFM HITS""#),
        "expected decoded 10A PTYN on matching PI: {match_ptyn}"
    );

    // 2. Trusted A (0x7709) + quarantined B (0x7F0D): valid 79 7A 7B 7D groups carrying B with
    //    distinct payloads must not confirm B, reset metadata, update CT, or contaminate PTYN.
    transport.emit_radio_text(0x7F0D, 10, 0, 0, b"BODY");
    assert!(sink.take_lines().is_empty());

    // Begin a matching 10A PTYN (A/B=1 seg 0 = "ROCK") so any mismatched 10A reaching the
    // assembler would overwrite segment 0 or flip A/B before segment 1 arrives.
    transport.emit_raw_rds_12(0x7709, 0xA010, 0x524F, 0x434B, 0x79, 0x7A, 0x7B, 0x7D);
    assert!(sink.take_lines().is_empty());

    // Distinct 4A CT minute (23:39:00) and complete + partial 10A PTYN groups carrying B.
    transport.emit_raw_rds_12(0x7F0D, 0x4141, 0xDFB1, 0x49C6, 0x79, 0x7A, 0x7B, 0x7D);
    transport.emit_raw_rds_12(0x7F0D, 0xA010, 0x4241, 0x4420, 0x79, 0x7A, 0x7B, 0x7D);
    transport.emit_raw_rds_12(0x7F0D, 0xA011, 0x5445, 0x5854, 0x79, 0x7A, 0x7B, 0x7D);
    transport.emit_raw_rds_12(0x7F0D, 0xA000, 0x5858, 0x5858, 0x79, 0x7A, 0x7B, 0x7D);
    assert!(sink.take_lines().is_empty());

    {
        let s = backend.core.state.lock().unwrap();
        assert_eq!(s.pi_guard.trusted(), Some(0x7709));
        assert_eq!(s.last_ct, "2026-12-26 23:38:00");
    }

    // Matching groups afterwards still decode cleanly, proving no dedup masking or assembler taint.
    transport.emit_raw_rds_12(0x7709, 0x4141, 0xDFB1, 0x49C6, 0x79, 0x7A, 0x7B, 0x7D);
    transport.emit_raw_rds_12(0x7709, 0xA011, 0x2046, 0x4D20, 0x79, 0x7A, 0x7B, 0x7D);
    let after_mismatch = sink.take_lines().join("");
    assert!(
        after_mismatch.contains(r#""ct":"2026-12-26 23:39:00""#),
        "expected matching 4A CT after mismatch: {after_mismatch}"
    );
    assert!(
        after_mismatch.contains(r#""ptyn":"ROCK FM""#),
        "expected uncontaminated 10A PTYN after mismatch: {after_mismatch}"
    );

    // 3. Separate negative control: valid A/B with bad C or bad D must fail all_valid even for A.
    transport.emit_raw_rds_12(0x7709, 0x4141, 0xDFB1, 0x4A06, 0x79, 0x7A, 0x7B, 0x00);
    transport.emit_raw_rds_12(0x7709, 0xA000, 0x4A41, 0x5A5A, 0x79, 0x7A, 0x00, 0x7D);
    transport.emit_raw_rds_12(0x7709, 0xA001, 0x434C, 0x5542, 0x79, 0x7A, 0x00, 0x7D);
    assert!(sink.take_lines().is_empty());

    // The same distinct 4A CT payload with all four blocks valid emits immediately afterwards.
    transport.emit_raw_rds_12(0x7709, 0x4141, 0xDFB1, 0x4A06, 0x79, 0x7A, 0x7B, 0x7D);
    let valid_again = sink.take_lines().join("");
    assert!(
        valid_again.contains(r#""ct":"2026-12-26 23:40:00""#),
        "expected 4A CT once all four block statuses are valid: {valid_again}"
    );
}
