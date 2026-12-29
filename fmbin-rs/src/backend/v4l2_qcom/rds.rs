//! RDS setup controls and V4L2 buffer extraction (PS, RT, AF, raw ECC, RT+, eRT) for [`QcomCore`].

use std::sync::atomic::Ordering;

use crate::backend::qcom_controls::{self, PiDecision, log_qcom_rds_text};
use crate::backend::v4l2_qcom::protocol;
use crate::backend::v4l2_qcom::state::{QcomCore, QcomVariant};
use crate::log_msg;
use crate::protocol::state::RadioStatePatch;
use crate::radio::region::get_region_profile;
use crate::radio::rmssi::format_hex_dump;
use crate::rds::parser;

impl QcomCore {
    pub(super) fn apply_rds_state(&self, enable: bool) -> bool {
        self.v4l2
            .set_ctrl(qcom_controls::V4L2_CTRL_RDS_ON, i32::from(enable))
    }

    pub(super) fn apply_rds_system(&self, system: protocol::RdsSystem) -> bool {
        self.v4l2
            .set_ctrl(qcom_controls::V4L2_CTRL_RDS_STANDARD, system as i32)
    }

    /// Enables RDS and configures group processing, raw 3A/1A group mask, buffer count, and PS_ALL.
    /// Must be called *before* `apply_band()` during enable (driver rejects `RDS_ON` after band setup).
    pub(super) fn apply_rds_config(&self, system: protocol::RdsSystem) -> bool {
        let state_ok = self.apply_rds_state(system != protocol::RdsSystem::None);
        let sys_ok = state_ok && self.apply_rds_system(system);

        if !sys_ok {
            log_msg!(self.log, "rds", "failed to setup RDS state or system");
            return false;
        }

        log_msg!(self.log, "rds", "system={}", system as i32);

        if system != protocol::RdsSystem::None {
            // Set RT/PS/AF in both shifted (bits 3..5) and unshifted (bits 0..2)
            // positions: newer radio-iris kernels (e.g. Redmi 4A 4.9) check bits 0..2
            // while older drivers check bits 3..5.
            let group_proc = self
                .v4l2
                .get_ctrl(qcom_controls::V4L2_CTRL_RDS_GROUP_PROC)
                .unwrap_or(0);
            let mut rds_group_mask = group_proc as u8;
            rds_group_mask &= protocol::RDS_GROUP_PROC_PRESERVE_MASK;
            rds_group_mask |= (protocol::RDS_GROUP_PROC_OPTIONS_MASK
                << protocol::RDS_GROUP_PROC_OPTIONS_SHIFT)
                | protocol::RDS_GROUP_PROC_OPTIONS_MASK;

            log_msg!(self.log, "rds", "set group options=0x{rds_group_mask:x}");
            let proc_ok = self.v4l2.set_ctrl(
                qcom_controls::V4L2_CTRL_RDS_GROUP_PROC,
                rds_group_mask as i32,
            );

            if !proc_ok {
                log_msg!(self.log, "rds", "failed to change RDS group options");
                return false;
            }

            if self.variant != QcomVariant::Rtc6226 {
                log_msg!(
                    self.log,
                    "rds",
                    "set raw group mask=0x{:x}",
                    protocol::V4L2_QCOM_RDS_RAW_GROUP_MASK
                );
                let mask_ok = self.v4l2.set_ctrl(
                    qcom_controls::V4L2_CTRL_RDS_GROUP_MASK,
                    protocol::V4L2_QCOM_RDS_RAW_GROUP_MASK,
                );

                if !mask_ok {
                    log_msg!(self.log, "rds", "failed to change raw RDS group mask");
                    return false;
                }

                log_msg!(self.log, "rds", "set raw data buffer=1");

                if !self
                    .v4l2
                    .set_ctrl(qcom_controls::V4L2_CTRL_RDS_DATA_BUFFER, 1)
                {
                    log_msg!(self.log, "rds", "failed to change raw RDS data buffer");
                    return false;
                }
            }

            let ps_all = (protocol::V4L2_QCOM_RDS_MASK & protocol::RDS_OPTION_PS_ALL_BIT)
                >> protocol::RDS_OPTION_PS_ALL_SHIFT;
            log_msg!(self.log, "rds", "set ps all=0x{ps_all:x}");

            if !self.v4l2.set_ctrl(qcom_controls::V4L2_CTRL_PS_ALL, ps_all) {
                log_msg!(self.log, "rds", "failed to change ps all");
                return false;
            }
        }

        true
    }

    pub(super) fn extract_program_service(&self) -> Option<(u16, u8, String)> {
        let mut buf = [0u8; protocol::V4L2_BUFFER_SIZE];
        let bytes = self
            .read_buffer(&mut buf, protocol::TAVARUA_BUF_PS_RDS)
            .ok()?;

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

    pub(super) fn expire_lost_sync(&self) {
        let mut lost = self.sync_lost.lock().unwrap();

        if lost.is_some_and(|at| at.elapsed() >= qcom_controls::RDS_LOSS_GRACE) {
            *lost = None;
            self.reset_pi_state();
            self.rt_plus.lock().unwrap().reset();
            self.sink
                .send_radio_state_patch(&RadioStatePatch::station_metadata_reset());
        }
    }

    pub(super) fn patch_for_pi(&self, pi: u16) -> Option<RadioStatePatch> {
        if self.variant != QcomVariant::Iris {
            *self.sync_lost.lock().unwrap() = None;

            if pi != 0 {
                self.trusted_pi.store(pi as i32, Ordering::Release);
            }

            return Some(RadioStatePatch::empty());
        }

        let (previous_trusted, decision) = {
            let mut guard = self.pi_guard.lock().unwrap();
            let previous_trusted = guard.trusted();
            (previous_trusted, guard.observe(pi))
        };

        match decision {
            PiDecision::Quarantine => {
                let trusted = self.trusted_pi.load(Ordering::Acquire);
                log_msg!(
                    self.log,
                    "rds",
                    "quarantining unconfirmed pi={pi:04x} (trusted={trusted:04x})"
                );
                None
            }
            PiDecision::ConfirmedChange => {
                self.trusted_pi.store(pi as i32, Ordering::Release);
                *self.sync_lost.lock().unwrap() = None;
                self.rt_plus.lock().unwrap().reset();
                let mut patch = RadioStatePatch::station_metadata_reset();
                patch.pi = Some(format!("{pi:x}"));
                Some(patch)
            }
            PiDecision::Accept => {
                let mut patch = RadioStatePatch::empty();

                if pi != 0 {
                    self.trusted_pi.store(pi as i32, Ordering::Release);

                    if previous_trusted != Some(pi) {
                        patch.pi = Some(format!("{pi:x}"));
                    }
                }

                *self.sync_lost.lock().unwrap() = None;
                Some(patch)
            }
        }
    }

    pub(super) fn extract_radio_text(&self) -> Option<RadioStatePatch> {
        let mut buf = [0u8; protocol::V4L2_BUFFER_SIZE];
        let bytes = self
            .read_buffer(&mut buf, protocol::TAVARUA_BUF_RT_RDS)
            .ok()?;

        if bytes < parser::RDS_TEXT_HEADER_SIZE {
            return None;
        }

        let parsed = parser::parse_rds_text_payload(
            &buf[..bytes],
            parser::RdsTextPayloadKind::RadioText,
            parser::MAX_OUTPUT_TEXT_LEN,
        )?;
        log_qcom_rds_text(self.log, "rt", &buf[..bytes], &parsed);

        let mut patch = self.patch_for_pi(parsed.pi)?;
        let mut rt_plus = self.rt_plus.lock().unwrap();
        rt_plus.set_text_payload(&parsed);
        patch.apply_rt_plus_fields(rt_plus.fields());
        patch.rt = Some(parsed.text);
        Some(patch)
    }

    pub(super) fn extract_raw_rds(&self) {
        let mut buf = [0u8; protocol::V4L2_BUFFER_SIZE];

        let Ok(bytes) = self.read_buffer(&mut buf, protocol::TAVARUA_BUF_RAW_RDS) else {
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

        if let Some((pi, country)) = parser::parse_v4l2_raw_rds_ecc_with_pi(&buf[..bytes]) {
            if self.variant == QcomVariant::Iris
                && !self.pi_guard.lock().unwrap().matches_trusted(pi)
            {
                log_msg!(
                    self.log,
                    "rds",
                    "ignoring mismatched raw ECC pi={pi:04x} country={country}"
                );
                return;
            }

            log_msg!(self.log, "rds", "ecc country={country}");
            let mut patch = RadioStatePatch::empty();
            patch.country = Some(country.to_owned());
            self.sink.send_radio_state_patch(&patch);
        }
    }

    pub(super) fn extract_rt_plus(&self) {
        let mut buf = [0u8; protocol::V4L2_BUFFER_SIZE];

        let Ok(bytes) = self.read_buffer(&mut buf, protocol::TAVARUA_BUF_RT_PLUS) else {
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

    pub(super) fn extract_ert(&self) {
        let mut buf = [0u8; protocol::V4L2_BUFFER_SIZE];

        let Ok(bytes) = self.read_buffer(&mut buf, protocol::TAVARUA_BUF_ERT) else {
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

    pub(super) fn extract_rds_af_list(&self) -> Option<Vec<i32>> {
        let mut buf = [0u8; protocol::V4L2_BUFFER_SIZE];

        let Ok(bytes) = self.read_buffer(&mut buf, protocol::TAVARUA_BUF_AF_LIST) else {
            return None;
        };

        if bytes < 7 {
            log_msg!(self.log, "af", "ignoring short AF payload bytes={bytes}");
            return None;
        }

        let Some(af) = parser::parse_rds_af_payload(&buf[..bytes]) else {
            log_msg!(
                self.log,
                "af",
                "ignoring malformed AF payload bytes={bytes} count={}",
                buf[6]
            );
            return None;
        };

        if af.current_frequency_khz <= 0 && !af.frequencies_khz.is_empty() {
            log_msg!(
                self.log,
                "af",
                "ignoring AF list with invalid current_freq={}",
                af.current_frequency_khz
            );
            return None;
        }

        let expected_freq = self.current_frequency_khz.load(Ordering::Acquire);

        if expected_freq > 0 && af.current_frequency_khz != expected_freq {
            log_msg!(
                self.log,
                "af",
                "ignoring stale AF list for freq={} (current={expected_freq})",
                af.current_frequency_khz
            );
            return None;
        }

        if self.variant == QcomVariant::Iris {
            let pi = self.trusted_pi.load(Ordering::Acquire);

            // Do not assume an Iris PI byte order. A mismatch in both orders is stale.
            let pi_mismatch = pi > 0
                && af.pi_le() != 0
                && i32::from(af.pi_le()) != pi
                && i32::from(af.pi_be()) != pi;

            if pi_mismatch {
                return None;
            }
        }

        if self.variant == QcomVariant::Rtc6226 {
            let trusted_pi = self.trusted_pi.load(Ordering::Acquire);
            let af_pi = af.pi_le();

            if trusted_pi > 0 && af_pi != 0 && i32::from(af_pi) != trusted_pi {
                log_msg!(
                    self.log,
                    "af",
                    "ignoring stale RTC6226 AF list for pi=0x{af_pi:04x} (trusted=0x{trusted_pi:04x})"
                );
                return None;
            }

            let profile = get_region_profile(*self.current_region.lock().unwrap());
            let lower = profile.lower_frequency_khz as i32;
            let upper = profile.upper_frequency_khz as i32;

            if af.frequencies_khz.iter().any(|&f| f < lower || f > upper) {
                log_msg!(
                    self.log,
                    "af",
                    "ignoring malformed RTC6226 AF list with out-of-band entry (band={lower}..={upper})"
                );
                return None;
            }
        }

        log_msg!(
            self.log,
            "af",
            "parsed {} frequencies",
            af.frequencies_khz.len()
        );
        Some(af.frequencies_khz)
    }
}
