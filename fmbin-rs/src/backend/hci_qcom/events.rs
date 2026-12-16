//! Asynchronous FM HCI event handlers for [`HciCore`].

use crate::backend::hci_qcom::ffi::HciEventHandler;
use crate::backend::hci_qcom::{HciCore, HciState, protocol};
use crate::backend::qcom_controls::log_qcom_rds_text;
use crate::log_msg;
use crate::protocol::state::{MetricPatch, RadioStatePatch};
use crate::radio::rmssi::{decode_rmssi, format_frequency_list_khz, format_hex_dump};
use crate::radio::scan::{MAX_SCAN_STATIONS, ScanAddResult};
use crate::rds::parser;

impl HciState {
    fn update_tp(&mut self, tp: bool, patch: &mut RadioStatePatch) -> bool {
        if self.last_tp == Some(tp) {
            return false;
        }

        self.last_tp = Some(tp);
        patch.tp = Some(tp);
        true
    }
}

impl HciEventHandler for HciCore {
    fn on_hci_event(&self, evt_code: u8, params: &[u8]) {
        match evt_code {
            protocol::HCI_EV_CMD_COMPLETE => self.handle_cmd_complete(params),
            protocol::HCI_EV_CMD_STATUS => self.handle_cmd_status(params),
            protocol::HCI_EV_TUNE_STATUS => self.handle_tune_status(params),
            protocol::HCI_EV_STEREO_STATUS => self.handle_stereo_status(params),
            protocol::HCI_EV_RDS_LOCK_STATUS => self.handle_rds_lock_status(params),
            protocol::HCI_EV_RDS_RX_DATA => self.handle_raw_rds(params),
            protocol::HCI_EV_PROGRAM_SERVICE => self.handle_program_service(params),
            protocol::HCI_EV_RADIO_TEXT => self.handle_radio_text(params),
            protocol::HCI_EV_AF_LIST => self.handle_af_list(params),
            protocol::HCI_EV_EXT_COUNTRY_CODE => self.handle_ext_country_code(params),
            protocol::HCI_EV_RT_PLUS_TAG => self.handle_rt_plus_tag(params),
            protocol::HCI_EV_RT_PLUS_ID => {
                // Announces the RT+ ODA group number; actual tag descriptors arrive in HCI_EV_RT_PLUS_TAG.
            }
            protocol::HCI_EV_SEARCH_COMPLETE => self.handle_search_complete(),
            protocol::HCI_EV_SEARCH_PROGRESS | protocol::HCI_EV_SERVICE_AVAILABLE => {}
            protocol::HCI_EV_HW_ERR => {
                log_msg!(self.log, "error", "controller reported HCI_EV_HW_ERR_EVENT");
            }
            _ => {}
        }
    }

    fn on_close_done(&self) {
        self.state.lock().unwrap().close_done = true;
        self.event_cond.notify_all();
    }
}

impl HciCore {
    fn handle_cmd_complete(&self, params: &[u8]) {
        if params.len() < 4 {
            return;
        }

        let opcode = u16::from_le_bytes([params[1], params[2]]);
        let status = params[3];

        if opcode == protocol::HCI_OP_GET_STATION_PARAM {
            self.handle_station_param_response(&params[3..]);
        }

        let (notify_cmd, notify_disable) = {
            let mut s = self.state.lock().unwrap();
            let mut notify_disable = false;

            if opcode == protocol::HCI_OP_DISABLE_RECV && status == protocol::FM_HC_STATUS_SUCCESS {
                let was_cleanup = s.receiver_cleanup_needed;
                s.enabled = false;
                s.disable_pending = false;
                s.receiver_cleanup_needed = false;
                s.scan_muted = false;
                notify_disable = was_cleanup;
            }

            let mut notify_cmd = false;

            if s.pending_cmd.active && s.pending_cmd.opcode == opcode {
                s.pending_cmd.status = status;
                s.pending_cmd.payload = params[4..].to_vec();
                s.pending_cmd.completed = true;
                notify_cmd = true;
            }

            (notify_cmd, notify_disable)
        };

        if notify_cmd {
            self.cmd_cond.notify_all();
        }

        if notify_disable {
            self.event_cond.notify_all();
        }
    }

    fn handle_cmd_status(&self, params: &[u8]) {
        if params.len() < 4 {
            return;
        }

        let status = params[0];
        let opcode = u16::from_le_bytes([params[2], params[3]]);

        if status != protocol::FM_HC_STATUS_SUCCESS {
            log_msg!(
                self.log,
                "hci",
                "CMD_STATUS error opcode=0x{opcode:04x} status={status}"
            );
        }

        let mut notify_cmd = false;
        let mut notify_event = false;
        let mut emit_search_failed = false;
        let mut emit_seek_done = false;

        if status != protocol::FM_HC_STATUS_SUCCESS {
            let mut s = self.state.lock().unwrap();

            if s.pending_cmd.active && s.pending_cmd.opcode == opcode {
                s.pending_cmd.status = status;
                s.pending_cmd.completed = true;
                notify_cmd = true;
            } else {
                match opcode {
                    protocol::HCI_OP_TUNE_STATION => {
                        s.tune_pending = false;
                        s.tune_started_at = None;
                        s.current_frequency_khz = s.confirmed_frequency_khz;

                        if s.scan_start_tune_freq_khz.is_some() {
                            s.scan_start_tune_failed = true;
                        }

                        notify_event = true;
                    }
                    protocol::HCI_OP_SEARCH_STATIONS => {
                        if s.scan_active {
                            s.reset_scan();
                            emit_search_failed = true;
                            notify_event = true;
                        } else if s.seek_active {
                            s.reset_seek();
                            emit_seek_done = true;
                            notify_event = true;
                        }
                    }
                    protocol::HCI_OP_GET_STATION_PARAM => {
                        s.metric_pending = false;
                        s.metric_started_at = None;
                    }
                    protocol::HCI_OP_DISABLE_RECV if s.disable_pending => {
                        s.disable_pending = false;
                        notify_event = true;
                    }
                    _ => {}
                }
            }
        }

        if notify_cmd {
            self.cmd_cond.notify_all();
        }

        if notify_event {
            self.event_cond.notify_all();
        }

        if emit_search_failed {
            self.set_scan_mute(false);
            self.sink.send_native_event("search_failed");
        }

        if emit_seek_done {
            self.sink.send_native_event("seek_done");
        }
    }

    fn handle_tune_status(&self, params: &[u8]) {
        let Some(st) = protocol::HciEvTuneStatus::from_bytes(params) else {
            return;
        };

        let freq_khz = st.station_freq;

        if freq_khz <= 0 {
            return;
        }

        let in_scan;
        let mut emit_seek_done = false;
        let mut stop_scan = false;
        let mut progress_count = 0usize;
        let mut suppress_ui_tune = false;

        {
            let mut s = self.state.lock().unwrap();

            if let Some(expected_khz) = s.scan_start_tune_freq_khz {
                if freq_khz == expected_khz {
                    s.confirmed_frequency_khz = freq_khz as u32;
                    s.current_frequency_khz = freq_khz as u32;
                    s.scan_start_tune_freq_khz = None;
                    s.tune_pending = false;
                    s.tune_started_at = None;
                }

                // Neither the internal band-edge scan setup tune nor a stale prior tune
                // should flash in the UI.
                suppress_ui_tune = true;
            } else if s.tune_pending && !s.scan_active && freq_khz as u32 != s.current_frequency_khz
            {
                // Intermediate confirmation from an earlier rapid jump/tune: record it as the
                // latest confirmed frequency, but keep `current_frequency_khz` and `tune_pending`
                // targeting the newest user request.
                s.confirmed_frequency_khz = freq_khz as u32;
                suppress_ui_tune = true;
            } else {
                s.confirmed_frequency_khz = freq_khz as u32;
                s.current_frequency_khz = freq_khz as u32;
                s.tune_pending = false;
                s.tune_started_at = None;
            }

            in_scan = s.scan_active;

            if in_scan {
                if s.last_scan_frequency_khz > 0 && freq_khz <= s.last_scan_frequency_khz {
                    stop_scan = true;
                } else if freq_khz >= s.lower_band_khz && freq_khz <= s.upper_band_khz {
                    s.last_scan_frequency_khz = freq_khz;

                    match s.scan_result.add(freq_khz) {
                        ScanAddResult::Added => {
                            progress_count = s.scan_result.count();

                            if progress_count >= MAX_SCAN_STATIONS {
                                stop_scan = true;
                            }
                        }
                        ScanAddResult::Full => {
                            stop_scan = true;
                        }
                        ScanAddResult::Duplicate | ScanAddResult::Invalid => {}
                    }
                }
            } else if !suppress_ui_tune {
                s.reset_rds();

                if s.seek_active {
                    s.seek_tune_received = true;

                    if s.seek_complete_received {
                        s.reset_seek();
                        emit_seek_done = true;
                    }
                }
            }
        }

        self.event_cond.notify_all();

        if suppress_ui_tune {
            return;
        }

        if in_scan {
            if progress_count > 0 {
                self.sink.send_search_progress(progress_count);
            }

            if stop_scan {
                let _ = self.send_cmd_raw(protocol::HCI_OP_CANCEL_SEARCH, &[]);
            }

            return;
        }

        log_msg!(
            self.log,
            "event",
            "tune freq={freq_khz} stereo={} rds_sync={} sinr={} rmssi={}",
            st.stereo_prg,
            st.rds_sync_status,
            st.sinr,
            st.rssi
        );

        let mut patch = RadioStatePatch::station_metadata_reset();
        patch.frequency_khz = Some(freq_khz);
        patch.stereo = Some(st.stereo_prg != 0);
        patch.sinr = MetricPatch::Value(st.sinr as i32);
        patch.rmssi = MetricPatch::Value(st.rssi as i32);
        self.sink.send_radio_state_patch(&patch);

        if emit_seek_done {
            log_msg!(self.log, "search", "seek done freq={freq_khz}");
            self.sink.send_native_event("seek_done");
        }
    }

    fn handle_stereo_status(&self, params: &[u8]) {
        let Some(&flag) = params.first() else {
            return;
        };

        {
            let s = self.state.lock().unwrap();

            if s.scan_active || s.seek_active {
                return;
            }
        }

        let mut patch = RadioStatePatch::empty();
        patch.stereo = Some(flag != 0);
        self.sink.send_radio_state_patch(&patch);
    }

    fn handle_rds_lock_status(&self, params: &[u8]) {
        let Some(&flag) = params.first() else {
            return;
        };

        log_msg!(self.log, "event", "rds_sync={}", i32::from(flag != 0));
    }

    fn handle_program_service(&self, params: &[u8]) {
        const PS_MIN_COUNT: usize = 1;
        const PS_MAX_COUNT: usize = 12;
        const PS_HEADER_LEN: usize = 8;
        const PS_ENTRY_LEN: usize = 8;

        if params.len() < PS_HEADER_LEN + PS_ENTRY_LEN {
            return;
        }

        let ps_num = params[7] as usize;

        if !(PS_MIN_COUNT..=PS_MAX_COUNT).contains(&ps_num) {
            return;
        }

        let data_bytes = ps_num * PS_ENTRY_LEN;

        if params.len() < PS_HEADER_LEN + data_bytes {
            return;
        }

        // Repack HCI_EV_PROGRAM_SERVICE into the shared Qualcomm RDS text header:
        // [0]=ps_num, [1]=PTY, [2]=PI MSB, [3]=PI LSB, [4]=0, [5..]=PS blocks.
        let mut repacked = [0u8; parser::RDS_TEXT_HEADER_SIZE + PS_MAX_COUNT * PS_ENTRY_LEN];
        repacked[0] = ps_num as u8;
        repacked[1] = params[2];
        repacked[2] = params[1];
        repacked[3] = params[0];
        repacked[4] = 0;
        repacked[parser::RDS_TEXT_HEADER_SIZE..parser::RDS_TEXT_HEADER_SIZE + data_bytes]
            .copy_from_slice(&params[PS_HEADER_LEN..PS_HEADER_LEN + data_bytes]);

        let repacked_slice = &repacked[..parser::RDS_TEXT_HEADER_SIZE + data_bytes];
        let Some(parsed) = parser::parse_rds_text_payload(
            repacked_slice,
            parser::RdsTextPayloadKind::ProgramService,
            parser::MAX_OUTPUT_TEXT_LEN,
        ) else {
            return;
        };

        let tp = params[3] != 0;
        let ta = params[4] != 0;
        let ms = params[5] != 0;

        let mut patch = RadioStatePatch::empty();
        let log_flags = {
            let mut s = self.state.lock().unwrap();

            if !s.is_rds_event_active() {
                return;
            }

            let tp_changed = s.update_tp(tp, &mut patch);
            let mut ta_changed = false;

            if s.last_ta != Some(ta) {
                s.last_ta = Some(ta);
                patch.ta = Some(ta);
                ta_changed = true;
            }

            let mut ms_changed = false;

            if s.last_ms != Some(ms) {
                s.last_ms = Some(ms);
                patch.ms = Some(if ms { "music" } else { "speech" }.to_owned());
                ms_changed = true;
            }

            tp_changed || ta_changed || ms_changed
        };

        if log_flags {
            log_msg!(
                self.log,
                "rds",
                "flags pi={:04x} TP={} TA={} MS={}",
                parsed.pi,
                i32::from(tp),
                i32::from(ta),
                i32::from(ms)
            );
        }

        log_qcom_rds_text(self.log, "ps", repacked_slice, &parsed);
        patch.ps = Some(parsed.text);
        patch.pty = Some(parsed.pty as i32);
        patch.pi = Some(format!("{:04X}", parsed.pi));
        self.sink.send_radio_state_patch(&patch);
    }

    fn handle_radio_text(&self, params: &[u8]) {
        const RT_MAX_CHARS: usize = 64;

        if params.len() <= parser::RDS_TEXT_HEADER_SIZE {
            return;
        }

        let max_src = (params.len() - parser::RDS_TEXT_HEADER_SIZE).min(RT_MAX_CHARS);
        let text_bytes =
            &params[parser::RDS_TEXT_HEADER_SIZE..parser::RDS_TEXT_HEADER_SIZE + max_src];
        let text_len = text_bytes
            .iter()
            .position(|&b| b == 0x0D)
            .unwrap_or(max_src);

        if text_len == 0 {
            return;
        }

        // Repack HCI_EV_RADIO_TEXT into the shared Qualcomm RDS text header:
        // [0]=len, [1]=PTY, [2]=PI MSB, [3]=PI LSB, [4]=A/B flag, [5..]=RT chars.
        let mut repacked = [0u8; parser::RDS_TEXT_HEADER_SIZE + RT_MAX_CHARS];
        repacked[0] = text_len as u8;
        repacked[1] = params[2];
        repacked[2] = params[1];
        repacked[3] = params[0];
        repacked[4] = params[4];
        repacked[parser::RDS_TEXT_HEADER_SIZE..parser::RDS_TEXT_HEADER_SIZE + text_len]
            .copy_from_slice(&text_bytes[..text_len]);

        let repacked_slice = &repacked[..parser::RDS_TEXT_HEADER_SIZE + text_len];
        let Some(parsed) = parser::parse_rds_text_payload(
            repacked_slice,
            parser::RdsTextPayloadKind::RadioText,
            parser::MAX_OUTPUT_TEXT_LEN,
        )
        .filter(|p| !p.text.is_empty()) else {
            return;
        };

        let fields = {
            let mut s = self.state.lock().unwrap();

            if !s.is_rds_event_active() {
                return;
            }

            if s.rt_plus.set_text_payload(&parsed) {
                s.last_rt_plus = None;
            }

            s.rt_plus.fields().clone()
        };

        log_qcom_rds_text(self.log, "rt", repacked_slice, &parsed);
        let mut patch = RadioStatePatch::empty();
        patch.rt = Some(parsed.text);
        patch.apply_rt_plus_fields(&fields);
        self.sink.send_radio_state_patch(&patch);
    }

    fn handle_ext_country_code(&self, params: &[u8]) {
        const ECC_PAYLOAD_LEN: usize = 12;
        const ECC_MIN_EVENT_LEN: usize = 9;

        if params.len() < ECC_MIN_EVENT_LEN {
            return;
        }

        let mut repacked = [0u8; ECC_PAYLOAD_LEN];
        repacked[0] = ECC_PAYLOAD_LEN as u8;
        repacked[1] = params[2];
        repacked[2] = params[1];
        repacked[3] = params[0];
        repacked[4] = params[3];
        let tail_len = (params.len() - 4).min(ECC_PAYLOAD_LEN - parser::RDS_TEXT_HEADER_SIZE);
        repacked[parser::RDS_TEXT_HEADER_SIZE..parser::RDS_TEXT_HEADER_SIZE + tail_len]
            .copy_from_slice(&params[4..4 + tail_len]);

        let mut patch = RadioStatePatch::empty();
        let country = {
            let mut s = self.state.lock().unwrap();

            if !s.is_rds_event_active() {
                return;
            }

            if s.last_ecc == Some(repacked) {
                return;
            }

            s.last_ecc = Some(repacked);
            s.update_tp((repacked[4] & 1) != 0, &mut patch);
            parser::parse_rds_ecc_payload(&repacked)
        };

        if let Some(iso) = country {
            patch.country = Some(iso.to_owned());
        }

        if patch.country.is_some() || patch.tp.is_some() {
            self.sink.send_radio_state_patch(&patch);
        }

        let dump = format_hex_dump(&repacked, ECC_PAYLOAD_LEN);
        log_msg!(
            self.log,
            "rds",
            "ecc country={} data={dump}",
            country.unwrap_or("-")
        );
    }

    fn handle_rt_plus_tag(&self, params: &[u8]) {
        const RT_PLUS_PAYLOAD_LEN: usize = 15;
        // Controller HCI_EV_RADIO_TEXT_PLUS_TAG carries 13 bytes ([0..12]); the 15th
        // byte in Qualcomm's legacy HAL buffer is trailing zero padding.
        const RT_PLUS_MIN_EVENT_LEN: usize = 13;

        if params.len() < RT_PLUS_MIN_EVENT_LEN {
            return;
        }

        let mut repacked = [0u8; RT_PLUS_PAYLOAD_LEN];
        repacked[0] = RT_PLUS_PAYLOAD_LEN as u8;
        repacked[1] = params[2];
        repacked[2] = params[1];
        repacked[3] = params[0];
        repacked[4] = params[3];
        let tail_len = (params.len() - 4).min(RT_PLUS_PAYLOAD_LEN - parser::RDS_TEXT_HEADER_SIZE);
        repacked[parser::RDS_TEXT_HEADER_SIZE..parser::RDS_TEXT_HEADER_SIZE + tail_len]
            .copy_from_slice(&params[4..4 + tail_len]);

        {
            let mut s = self.state.lock().unwrap();

            if !s.is_rds_event_active() {
                return;
            }

            if s.last_rt_plus == Some(repacked) {
                return;
            }

            s.last_rt_plus = Some(repacked);
        }

        let Some(parsed) =
            parser::parse_rds_rt_plus_payload(&repacked, parser::RdsRtPlusKind::Helium)
        else {
            return;
        };

        let mut patch = RadioStatePatch::empty();
        let fields = {
            let mut s = self.state.lock().unwrap();

            if !s.is_rds_event_active() {
                return;
            }

            s.rt_plus.set_tags(&parsed, false);
            s.update_tp((repacked[4] & 1) != 0, &mut patch);
            s.rt_plus.fields().clone()
        };

        let dump = format_hex_dump(&repacked, RT_PLUS_PAYLOAD_LEN);
        let pi = parser::rds_read_be16(&repacked, parser::RDS_TEXT_PI_OFFSET).unwrap_or(0);
        log_msg!(
            self.log,
            "rds",
            "rt+ pi={pi:04x} toggle={} running={} tags={} data={dump}",
            i32::from(parsed.toggle),
            i32::from(parsed.running),
            parsed.tags.len()
        );

        patch.apply_rt_plus_fields(&fields);
        self.sink.send_radio_state_patch(&patch);
    }

    fn handle_raw_rds(&self, params: &[u8]) {
        if params.len() < 1 + protocol::HCI_RAW_RDS_GROUP_BYTES_WITH_STATUS {
            return;
        }

        let available = (params.len() - 1) / protocol::HCI_RAW_RDS_GROUP_BYTES_WITH_STATUS;
        let reported = params[0] as usize;
        let num_groups = if reported == 0 || reported > available {
            available
        } else {
            reported
        };

        let mut ct_out: Option<(u16, String)> = None;
        let mut ptyn_out: Option<(u16, String)> = None;

        {
            let mut s = self.state.lock().unwrap();

            if !s.is_rds_event_active() {
                return;
            }

            for i in 0..num_groups {
                let offset = 1 + i * protocol::HCI_RAW_RDS_GROUP_BYTES_WITH_STATUS;
                let group = &params[offset..offset + protocol::HCI_RAW_RDS_GROUP_BYTES_WITH_STATUS];

                let all_valid = group[8..12].iter().all(|&status| {
                    (status & protocol::HCI_RAW_RDS_BLOCK_STATUS_MASK)
                        == protocol::HCI_RAW_RDS_BLOCK_STATUS_VALID
                });

                if !all_valid {
                    continue;
                }

                let a = u16::from_le_bytes([group[0], group[1]]);
                let b = u16::from_le_bytes([group[2], group[3]]);
                let c = u16::from_le_bytes([group[4], group[5]]);
                let d = u16::from_le_bytes([group[6], group[7]]);

                if a == 0 {
                    continue;
                }

                let group_type = ((b >> 12) & 0x0F) as u8;
                let version_b = ((b >> 11) & 0x01) != 0;

                if group_type == 4 && !version_b {
                    let next_ct = parser::decode_rds_clock_time(b, c, d)
                        .filter(|decoded| s.last_ct != *decoded);

                    if let Some(decoded) = next_ct {
                        s.last_ct = decoded.clone();
                        ct_out = Some((a, decoded));
                    }
                } else if group_type == 10 && !version_b {
                    let next_ptyn = s.ptyn_assembler.feed(b, c, d);

                    if let Some(decoded) = next_ptyn {
                        ptyn_out = Some((a, decoded));
                    }
                }
            }
        }

        if ct_out.is_some() || ptyn_out.is_some() {
            let mut patch = RadioStatePatch::empty();

            if let Some((pi, ct)) = ct_out {
                log_msg!(self.log, "rds", "ct pi={pi:04x} time={ct}");
                patch.ct = Some(ct);
            }

            if let Some((pi, ptyn)) = ptyn_out {
                log_msg!(self.log, "rds", "ptyn pi={pi:04x} text=`{ptyn}`");
                patch.ptyn = Some(ptyn);
            }

            self.sink.send_radio_state_patch(&patch);
        }
    }

    fn handle_af_list(&self, params: &[u8]) {
        {
            let s = self.state.lock().unwrap();

            if !s.is_rds_event_active() {
                return;
            }
        }

        let Some(af) = parser::parse_rds_af_payload(params) else {
            return;
        };

        let frequencies = format_frequency_list_khz(&af.frequencies_khz);
        log_msg!(
            self.log,
            "af",
            "result count={} frequencies_khz={frequencies}",
            af.frequencies_khz.len()
        );

        let mut patch = RadioStatePatch::empty();
        patch.af_khz = Some(af.frequencies_khz);
        self.sink.send_radio_state_patch(&patch);
    }

    fn handle_search_complete(&self) {
        let mut scan_result: Option<Vec<i32>> = None;
        let mut emit_seek_done = false;
        let current_freq: u32;

        {
            let mut s = self.state.lock().unwrap();
            current_freq = s.current_frequency_khz;

            if s.scan_active {
                scan_result = Some(s.scan_result.sorted());
                s.reset_scan();
                s.reset_rds();
            } else if s.seek_active {
                s.seek_complete_received = true;

                if s.seek_tune_received {
                    s.reset_seek();
                    emit_seek_done = true;
                }
            }
        }

        if let Some(stations) = scan_result {
            self.set_scan_mute(false);
            log_msg!(self.log, "search", "scan done count={}", stations.len());
            self.sink.send_search_done(&stations);
            return;
        }

        if emit_seek_done {
            log_msg!(self.log, "search", "seek done freq={current_freq}");
            self.sink.send_native_event("seek_done");
        }
    }

    fn handle_station_param_response(&self, params: &[u8]) {
        {
            let mut s = self.state.lock().unwrap();
            let expected = s.metric_pending;
            s.metric_pending = false;
            let active = expected && s.is_rds_event_active();

            if !active {
                return;
            }
        }

        // Response layout: [0]=status, [1..11]=hci_ev_tune_status without sub_event.
        if params.len() < 12 {
            return;
        }

        let status = params[0];

        if status != protocol::FM_HC_STATUS_SUCCESS {
            log_msg!(self.log, "metric", "station param status={status}");
            return;
        }

        let sinr = (params[10] as i8) as i32;
        let rmssi = decode_rmssi(params[6] as i32);
        log_msg!(self.log, "metric", "sinr={sinr} rmssi={rmssi}");

        let mut patch = RadioStatePatch::empty();
        patch.sinr = MetricPatch::Value(sinr);
        patch.rmssi = MetricPatch::Value(rmssi);
        self.sink.send_radio_state_patch(&patch);
    }
}
