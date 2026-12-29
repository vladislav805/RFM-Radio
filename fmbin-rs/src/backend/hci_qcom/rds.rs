//! RDS configuration and controller-processed / raw-group RDS event decoding for [`HciCore`].

use crate::backend::BackendResult;
use crate::backend::hci_qcom::protocol;
use crate::backend::hci_qcom::state::{CMD_TIMEOUT_MS, HciCore};
use crate::backend::qcom_controls::{PiDecision, log_qcom_rds_text};
use crate::log_msg;
use crate::protocol::state::RadioStatePatch;
use crate::radio::rmssi::{format_frequency_list_khz, format_hex_dump};
use crate::rds::parser;

impl HciCore {
    /// Configures HCI event mask, raw RDS group mask (for 4A CT and 10A PTYN),
    /// and processed RDS group mask (PS/RT/AF/ECC/RT+) according to power mode and auto-AF.
    pub(super) fn apply_rds_config(&self, low_power: bool, auto_af: bool) -> BackendResult {
        let event_mask = if low_power {
            0x00
        } else {
            protocol::HCI_EVENT_MASK_NORMAL
        };

        self.send_cmd_sync_ok(
            protocol::HCI_OP_SET_EVENT_MASK,
            &[event_mask],
            "failed to set HCI event mask",
            CMD_TIMEOUT_MS,
        )?;

        let raw_req = protocol::HciFmRdsGrpReq {
            rds_grp_enable_mask: if low_power {
                0
            } else {
                protocol::HCI_RAW_RDS_GROUP_MASK_DEFAULT as i32
            },
            rds_buf_size: 1,
            en_rds_change_filter: 0,
        };

        self.send_cmd_sync_ok(
            protocol::HCI_OP_SET_RDS_GRP_MASK,
            &raw_req.to_bytes(),
            "failed to set raw RDS group mask",
            CMD_TIMEOUT_MS,
        )?;

        let mut proc_mask = if auto_af {
            protocol::HCI_RDS_PROC_AF_JUMP_BIT
        } else {
            0
        };

        if !low_power {
            proc_mask |= protocol::HCI_RDS_PROC_NORMAL_MASK;
        }

        self.send_cmd_sync_ok(
            protocol::HCI_OP_SET_RDS_GRP_PROC,
            &proc_mask.to_le_bytes(),
            "failed to set RDS group processing",
            CMD_TIMEOUT_MS,
        )
    }

    pub(super) fn handle_rds_lock_status(&self, params: &[u8]) {
        let Some(&flag) = params.first() else {
            return;
        };

        log_msg!(self.log, "event", "rds_sync={}", i32::from(flag != 0));
        let mut s = self.state.lock().unwrap();

        if flag != 0 {
            s.sync_lost = None;
        } else if s.is_rds_event_active() {
            s.sync_lost.get_or_insert_with(std::time::Instant::now);
        }
    }

    pub(super) fn handle_program_service(&self, params: &[u8]) {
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

            if s.observe_pi(parsed.pi, &mut patch) == PiDecision::Quarantine {
                log_msg!(
                    self.log,
                    "rds",
                    "quarantining unconfirmed ps pi={:04x} (trusted={:04x})",
                    parsed.pi,
                    s.pi_guard.trusted().unwrap_or(0)
                );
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
        self.sink.send_radio_state_patch(&patch);
    }

    pub(super) fn handle_radio_text(&self, params: &[u8]) {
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

        let mut patch = RadioStatePatch::empty();
        let fields = {
            let mut s = self.state.lock().unwrap();

            if !s.is_rds_event_active() {
                return;
            }

            if s.observe_pi(parsed.pi, &mut patch) == PiDecision::Quarantine {
                log_msg!(
                    self.log,
                    "rds",
                    "quarantining unconfirmed rt pi={:04x} (trusted={:04x})",
                    parsed.pi,
                    s.pi_guard.trusted().unwrap_or(0)
                );
                return;
            }

            if s.rt_plus.set_text_payload(&parsed) {
                s.last_rt_plus = None;
            }

            s.rt_plus.fields().clone()
        };

        log_qcom_rds_text(self.log, "rt", repacked_slice, &parsed);
        patch.rt = Some(parsed.text);
        patch.apply_rt_plus_fields(&fields);
        self.sink.send_radio_state_patch(&patch);
    }

    pub(super) fn handle_ext_country_code(&self, params: &[u8]) {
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

            let pi = u16::from_le_bytes([params[0], params[1]]);

            if !s.pi_guard.matches_trusted(pi) {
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

    pub(super) fn handle_rt_plus_tag(&self, params: &[u8]) {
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

            let pi = u16::from_le_bytes([params[0], params[1]]);

            if !s.pi_guard.matches_trusted(pi) || s.last_rt_plus == Some(repacked) {
                return;
            }

            s.last_rt_plus = Some(repacked);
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

    /// Decodes `blockStatus`-validated 12-byte raw RDS groups (`8 B data + 4 B status`)
    /// for 4A Clock-Time and 10A PTYN, which the controller does not deliver pre-processed.
    pub(super) fn handle_raw_rds(&self, params: &[u8]) {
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

                if a == 0 || !s.pi_guard.matches_trusted(a) {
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

    pub(super) fn handle_af_list(&self, params: &[u8]) {
        {
            let s = self.state.lock().unwrap();

            if !s.is_rds_event_active() {
                return;
            }
        }

        let Some(af) = parser::parse_rds_af_payload(params) else {
            return;
        };

        {
            let s = self.state.lock().unwrap();
            let stale_af = (af.current_frequency_khz > 0
                && af.current_frequency_khz as u32 != s.confirmed_frequency_khz)
                || s.pi_guard
                    .trusted()
                    .is_some_and(|pi| af.pi_le() != 0 && af.pi_le() != pi && af.pi_be() != pi);

            if stale_af {
                return;
            }
        }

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
}
