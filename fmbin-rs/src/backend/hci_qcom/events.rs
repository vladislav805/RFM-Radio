//! Asynchronous FM HCI event dispatch and non-RDS event handlers for [`HciCore`].

use crate::backend::hci_qcom::ffi::HciEventHandler;
use crate::backend::hci_qcom::protocol;
use crate::backend::hci_qcom::state::{CancelKind, HciCore};
use crate::log_msg;
use crate::protocol::state::{MetricPatch, RadioStatePatch};
use crate::radio::rmssi::decode_rmssi;
use crate::radio::scan::{MAX_SCAN_STATIONS, ScanAddResult};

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

        if opcode == protocol::HCI_OP_SEARCH_STATIONS && status == protocol::FM_HC_STATUS_SUCCESS {
            let mut s = self.state.lock().unwrap();

            if s.seek_active || s.scan_active {
                s.search_status_seen = true;
                s.awaiting_search_status = false;
            }

            return;
        }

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
        let mut reconcile_khz: Option<i32> = None;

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

                        if s.spectrum_tune_target_khz.is_some() {
                            s.spectrum_tune_failed = true;
                        }

                        let should_reconcile = s.scan_start_tune_freq_khz.is_none()
                            && s.spectrum_tune_target_khz.is_none()
                            && !s.is_busy()
                            && s.confirmed_frequency_khz > 0
                            && s.published_frequency_khz != Some(s.confirmed_frequency_khz);

                        if should_reconcile {
                            let confirmed = s.confirmed_frequency_khz;
                            s.published_frequency_khz = Some(confirmed);
                            s.reset_rds();
                            reconcile_khz = Some(confirmed as i32);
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
                        } else {
                            s.awaiting_search_status = false;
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
            self.apply_mute(false);
            self.sink.send_native_event("search_failed");
        }

        if emit_seek_done {
            self.sink.send_native_event("seek_done");
        }

        if let Some(freq) = reconcile_khz {
            let mut patch = RadioStatePatch::station_metadata_reset();
            patch.frequency_khz = Some(freq);
            self.sink.send_radio_state_patch(&patch);
        }
    }

    /// Handles `EV_TUNE_STATUS` across normal tunes, rapid jump coalescing, scan setup/collection,
    /// single-seek completion (paired with `EV_SEARCH_COMPLETE`), and spectrum sweep points.
    fn handle_tune_status(&self, params: &[u8]) {
        let Some(st) = protocol::HciEvTuneStatus::from_bytes(params) else {
            return;
        };

        let freq_khz = st.station_freq;

        if freq_khz <= 0 {
            return;
        }

        let in_scan;
        let refresh;
        let mut emit_seek_done = false;
        let mut stop_scan = false;
        let mut progress_count = 0usize;
        let mut suppress_ui_tune = false;

        {
            let mut s = self.state.lock().unwrap();

            if s.spectrum_active {
                if s.spectrum_tune_target_khz == Some(freq_khz) {
                    s.confirmed_frequency_khz = freq_khz as u32;
                    s.current_frequency_khz = freq_khz as u32;
                    s.spectrum_tune_target_khz = None;
                    s.spectrum_tune_rssi = Some(st.rssi as i32);
                    s.spectrum_tune_sinr = Some(st.sinr as i32);
                }

                drop(s);
                self.event_cond.notify_all();
                return;
            }

            if s.awaiting_search_status && (s.seek_active || s.scan_active) {
                return;
            }

            if let Some(cancel) = s.cancel.as_mut() {
                let limit_ms = cancel.timeout_ms(self.scan_tune_timeout_ms);
                let cancel_expired =
                    cancel.started.elapsed() >= std::time::Duration::from_millis(limit_ms);

                if cancel_expired {
                    s.cancel = None;
                } else {
                    match cancel.kind {
                        CancelKind::LateSeekTune => {
                            s.confirmed_frequency_khz = freq_khz as u32;

                            if !s.tune_pending {
                                s.current_frequency_khz = freq_khz as u32;
                            }

                            s.cancel = None;
                            let publish = !s.is_busy() && !s.tune_pending;
                            let is_refresh = s.published_frequency_khz == Some(freq_khz as u32);

                            if publish && !is_refresh {
                                s.published_frequency_khz = Some(freq_khz as u32);
                                s.reset_rds();
                            }

                            drop(s);
                            self.event_cond.notify_all();

                            if publish {
                                self.publish_tune_patch(&st, freq_khz, is_refresh);
                            }

                            return;
                        }
                        CancelKind::Seek => {
                            if st.sub_event != 0 && st.sub_event != 2 {
                                return;
                            }

                            cancel.restore_khz = Some(freq_khz);
                            let terminal = cancel.terminal;
                            s.confirmed_frequency_khz = freq_khz as u32;

                            if !s.tune_pending {
                                s.current_frequency_khz = freq_khz as u32;
                            }

                            if !terminal {
                                return;
                            }

                            s.cancel = None;
                            let publish = !s.is_busy() && !s.tune_pending;
                            let is_refresh = s.published_frequency_khz == Some(freq_khz as u32);

                            if publish && !is_refresh {
                                s.published_frequency_khz = Some(freq_khz as u32);
                                s.reset_rds();
                            }

                            drop(s);
                            self.event_cond.notify_all();

                            if publish {
                                self.publish_tune_patch(&st, freq_khz, is_refresh);
                            }

                            return;
                        }
                        CancelKind::Scan => {
                            let restore_complete = cancel.terminal
                                && st.sub_event == 4
                                && cancel.restore_khz == Some(freq_khz);

                            if st.sub_event == 2 {
                                cancel.restore_khz = Some(freq_khz);
                                s.confirmed_frequency_khz = freq_khz as u32;

                                if !s.tune_pending {
                                    s.current_frequency_khz = freq_khz as u32;
                                }

                                return;
                            }

                            if !restore_complete {
                                return;
                            }

                            s.confirmed_frequency_khz = freq_khz as u32;

                            if !s.tune_pending {
                                s.current_frequency_khz = freq_khz as u32;
                            }

                            s.cancel = None;
                            let publish = !s.is_busy() && !s.tune_pending;
                            let is_refresh = s.published_frequency_khz == Some(freq_khz as u32);

                            if publish && !is_refresh {
                                s.published_frequency_khz = Some(freq_khz as u32);
                                s.reset_rds();
                            }

                            drop(s);
                            self.event_cond.notify_all();

                            if publish {
                                self.publish_tune_patch(&st, freq_khz, is_refresh);
                            }

                            return;
                        }
                    }
                }
            }

            // A stray cancel-restore tune (sub_event 2) arriving after an explicit tune
            // has already confirmed must not overwrite the settled station.
            let stale_cancel_restore = !s.is_busy()
                && !s.tune_pending
                && st.sub_event == 2
                && s.published_frequency_khz
                    .is_some_and(|pub_f| pub_f != freq_khz as u32);

            if stale_cancel_restore {
                return;
            }

            if st.rds_sync_status != 0 {
                s.sync_lost = None;
            }

            refresh = !s.is_busy()
                && !s.tune_pending
                && s.confirmed_frequency_khz == freq_khz as u32
                && s.published_frequency_khz == Some(freq_khz as u32);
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
                            s.scan_activity = Some(std::time::Instant::now());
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
            } else if !suppress_ui_tune && !refresh {
                s.published_frequency_khz = Some(freq_khz as u32);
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

        self.publish_tune_patch(&st, freq_khz, refresh);

        if emit_seek_done {
            log_msg!(self.log, "search", "seek done freq={freq_khz}");
            self.sink.send_native_event("seek_done");
        }
    }

    fn publish_tune_patch(&self, st: &protocol::HciEvTuneStatus, freq_khz: i32, refresh: bool) {
        log_msg!(
            self.log,
            "event",
            "tune freq={freq_khz} stereo={} rds_sync={} sinr={} rmssi={}",
            st.stereo_prg,
            st.rds_sync_status,
            st.sinr,
            st.rssi
        );

        let mut patch = if refresh {
            RadioStatePatch::empty()
        } else {
            RadioStatePatch::station_metadata_reset()
        };

        patch.frequency_khz = Some(freq_khz);
        patch.stereo = Some(st.stereo_prg != 0);
        patch.sinr = MetricPatch::Value(st.sinr as i32);
        patch.rmssi = MetricPatch::Value(st.rssi as i32);
        self.sink.send_radio_state_patch(&patch);
    }

    fn handle_stereo_status(&self, params: &[u8]) {
        let Some(&flag) = params.first() else {
            return;
        };

        {
            let s = self.state.lock().unwrap();

            if s.is_busy() {
                return;
            }
        }

        let mut patch = RadioStatePatch::empty();
        patch.stereo = Some(flag != 0);
        self.sink.send_radio_state_patch(&patch);
    }

    /// Completes a full-band scan (`search_done`) or pairs with `EV_TUNE_STATUS`
    /// to emit `seek_done` (controller may deliver `SEARCH_COMPLETE` and `TUNE_STATUS` in either order).
    fn handle_search_complete(&self) {
        let mut scan_result: Option<Vec<i32>> = None;
        let mut emit_seek_done = false;
        let current_freq: u32;

        {
            let mut s = self.state.lock().unwrap();

            if let Some(cancel) = &mut s.cancel {
                cancel.terminal = true;

                if cancel.kind == CancelKind::Seek
                    && let Some(freq_khz) = cancel.restore_khz
                {
                    s.cancel = None;
                    let publish = !s.is_busy()
                        && !s.tune_pending
                        && s.published_frequency_khz != Some(freq_khz as u32);

                    if publish {
                        s.published_frequency_khz = Some(freq_khz as u32);
                        s.reset_rds();
                    }

                    drop(s);
                    self.event_cond.notify_all();

                    if publish {
                        let mut patch = RadioStatePatch::station_metadata_reset();
                        patch.frequency_khz = Some(freq_khz);
                        self.sink.send_radio_state_patch(&patch);
                    }
                }

                return;
            }

            if s.awaiting_search_status && (s.seek_active || s.scan_active) {
                return;
            }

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
            self.apply_mute(false);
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

        {
            let mut s = self.state.lock().unwrap();

            if !s.is_rds_event_active() {
                return;
            }

            let has_sync = params[8] != 0;
            let sync_loss_expired = !has_sync
                && s.sync_lost.is_some_and(|at| {
                    at.elapsed() >= crate::backend::qcom_controls::RDS_LOSS_GRACE
                });

            if has_sync {
                s.sync_lost = None;
            } else if sync_loss_expired {
                s.reset_rds();
                patch = RadioStatePatch::station_metadata_reset();
            }
        }

        patch.sinr = MetricPatch::Value(sinr);
        patch.rmssi = MetricPatch::Value(rmssi);
        self.sink.send_radio_state_patch(&patch);
    }
}
