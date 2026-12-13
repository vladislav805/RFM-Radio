//! Shared decoder for complete 4-block raw RDS groups (blocks A, B, C, D).
//!
//! Produces partial [`RadioStatePatch`] updates with 2-hit confirmation for PI, PTY,
//! PS, and ECC, plus TP/TA/MS flags, 2A/2B RadioText, 3A ODA + RT+, 4A Clock-Time,
//! and 10A PTYN. Used by Exynos S610 (via `S610RdsDecoder`).

use crate::log::Logger;
use crate::log_msg;
use crate::protocol::state::RadioStatePatch;
use crate::rds::ebu_latin::convert_ebu_latin_to_utf8;
use crate::rds::parser::{self, RdsPtynAssembler};
use crate::rds::rt_plus::{RtPlusContext, RtPlusFields};

const AID_RT_PLUS: u16 = 0x4BD7;

fn trim_rds_trailing(buf: &[u8]) -> &[u8] {
    let end = buf
        .iter()
        .position(|&b| b == b'\r' || b == 0)
        .unwrap_or(buf.len());
    let mut trimmed = &buf[..end];

    while let Some(&b' ') = trimmed.last() {
        trimmed = &trimmed[..trimmed.len() - 1];
    }

    trimmed
}

struct GroupDecoderState {
    pi: u16,
    pi_candidate: u16,
    pi_hits: u32,
    has_pi: bool,
    last_tp: Option<bool>,
    last_ta: Option<bool>,
    last_ms: Option<bool>,
    last_ta_ms: Option<u8>,
    pty: Option<u8>,
    pty_candidate: Option<u8>,
    pty_hits: u32,
    ps_raw: [u8; 8],
    ps_mask: u8,
    ps_candidate: String,
    ps_hits: u32,
    ps_utf8: String,
    rt_raw: [u8; 64],
    rt_mask: u16,
    rt_end_seg: Option<usize>,
    rt_ab_flag: Option<u8>,
    rt_utf8: String,
    rtplus_group: Option<u8>,
    rtplus_group_is_b: bool,
    rtplus_ert: bool,
    rtplus_fields: RtPlusFields,
    country: String,
    country_candidate: String,
    country_hits: u32,
    ptyn: RdsPtynAssembler,
    ct: String,
}

impl Default for GroupDecoderState {
    fn default() -> Self {
        Self {
            pi: 0,
            pi_candidate: 0,
            pi_hits: 0,
            has_pi: false,
            last_tp: None,
            last_ta: None,
            last_ms: None,
            last_ta_ms: None,
            pty: None,
            pty_candidate: None,
            pty_hits: 0,
            ps_raw: [0; 8],
            ps_mask: 0,
            ps_candidate: String::new(),
            ps_hits: 0,
            ps_utf8: String::new(),
            rt_raw: [b' '; 64],
            rt_mask: 0,
            rt_end_seg: None,
            rt_ab_flag: None,
            rt_utf8: String::new(),
            rtplus_group: None,
            rtplus_group_is_b: false,
            rtplus_ert: false,
            rtplus_fields: RtPlusFields::default(),
            country: String::new(),
            country_candidate: String::new(),
            country_hits: 0,
            ptyn: RdsPtynAssembler::new(),
            ct: String::new(),
        }
    }
}

pub struct RdsGroupDecoder {
    log: Logger,
    state: GroupDecoderState,
    rt_plus: RtPlusContext,
}

impl RdsGroupDecoder {
    pub fn new(log: Logger) -> Self {
        Self {
            log,
            state: GroupDecoderState::default(),
            rt_plus: RtPlusContext::new(log),
        }
    }

    pub fn reset(&mut self) {
        self.state = GroupDecoderState::default();
        self.rt_plus.reset();
    }

    pub fn has_confirmed_pi(&self) -> bool {
        self.state.has_pi
    }

    pub fn confirmed_pi(&self) -> u16 {
        self.state.pi
    }

    pub fn process_group(
        &mut self,
        a: u16,
        b: u16,
        c: u16,
        d: u16,
        have_c: bool,
        have_d: bool,
    ) -> Option<RadioStatePatch> {
        if a == 0 {
            return None;
        }

        let mut patch = RadioStatePatch::empty();
        let group_type = ((b >> 12) & 0x0F) as u8;
        let version_b = ((b >> 11) & 0x01) != 0;
        let pty = ((b >> 5) & 0x1F) as u8;
        let mut dirty = false;

        if self.state.pi_candidate == a {
            self.state.pi_hits += 1;
        } else {
            self.state.pi_candidate = a;
            self.state.pi_hits = 1;
        }

        if self.state.pi_hits >= 2 && (!self.state.has_pi || self.state.pi != a) {
            self.state.pi = a;
            self.state.has_pi = true;
            self.state.last_tp = None;
            self.state.last_ta = None;
            self.state.last_ms = None;
            self.state.last_ta_ms = None;
            patch.pi = Some(format!("{a:04X}"));
            dirty = true;
        }

        if self.state.pty_candidate == Some(pty) {
            self.state.pty_hits += 1;
        } else {
            self.state.pty_candidate = Some(pty);
            self.state.pty_hits = 1;
        }

        if self.state.pty_hits >= 2 && self.state.pty != Some(pty) {
            self.state.pty = Some(pty);
            patch.pty = Some(pty as i32);
            dirty = true;
        }

        // Require confirmed PI before trusting PS/RT/ECC/RT+ so stray or noisy
        // groups from another frequency do not overwrite the active station.
        if !self.state.has_pi || self.state.pi != a {
            return dirty.then_some(patch);
        }

        let tp = ((b >> 10) & 1) != 0;
        self.log_station_flags(b, group_type, version_b, tp);

        if self.state.last_tp != Some(tp) {
            self.state.last_tp = Some(tp);
            patch.tp = Some(tp);
            dirty = true;
        }

        if group_type == 0 || (group_type == 15 && version_b) {
            let ta = ((b >> 4) & 1) != 0;
            let ms = ((b >> 3) & 1) != 0;

            if self.state.last_ta != Some(ta) {
                self.state.last_ta = Some(ta);
                patch.ta = Some(ta);
                dirty = true;
            }

            if self.state.last_ms != Some(ms) {
                self.state.last_ms = Some(ms);
                patch.ms = Some(if ms { "music" } else { "speech" }.to_owned());
                dirty = true;
            }
        }

        if group_type == 0 && have_d {
            let seg = (b & 0x03) as usize;
            self.state.ps_raw[seg * 2] = ((d >> 8) & 0xFF) as u8;
            self.state.ps_raw[seg * 2 + 1] = (d & 0xFF) as u8;
            self.state.ps_mask |= 1u8 << seg;

            if self.state.ps_mask == 0x0F {
                let trimmed = trim_rds_trailing(&self.state.ps_raw);
                let ps_buf = convert_ebu_latin_to_utf8(trimmed, 63);
                self.state.ps_mask = 0;

                if self.state.ps_candidate == ps_buf {
                    self.state.ps_hits += 1;
                } else {
                    self.state.ps_candidate = ps_buf.clone();
                    self.state.ps_hits = 1;
                }

                // Require two consecutive identical 4-segment cycles so dynamic PS
                // words spliced mid-cycle are suppressed.
                if self.state.ps_hits >= 2 && self.state.ps_utf8 != ps_buf {
                    self.state.ps_utf8 = ps_buf.clone();
                    patch.ps = Some(ps_buf);
                    dirty = true;
                }
            }
        } else if group_type == 1 && !version_b && have_c {
            let variant = (c >> 12) & 0x07;

            if variant == 0 {
                let ecc = (c & 0xFF) as u8;
                let country_code = ((a >> 12) & 0x0F) as u8;

                if let Some(country_iso) = parser::decode_rds_country_iso(ecc, country_code) {
                    if self.state.country_candidate == country_iso {
                        self.state.country_hits += 1;
                    } else {
                        self.state.country_candidate = country_iso.to_owned();
                        self.state.country_hits = 1;
                    }

                    if self.state.country_hits >= 2 && self.state.country != country_iso {
                        self.state.country = country_iso.to_owned();
                        patch.country = Some(country_iso.to_owned());
                        dirty = true;
                    }
                }
            }
        } else if group_type == 2 {
            let ab_flag = ((b >> 4) & 0x01) as u8;

            if self.state.rt_ab_flag != Some(ab_flag) {
                self.state.rt_ab_flag = Some(ab_flag);
                self.state.rt_raw.fill(b' ');
                self.state.rt_mask = 0;
                self.state.rt_end_seg = None;
                self.rt_plus.set_text(&[]);
            }

            let seg = (b & 0x0F) as usize;

            if !version_b && have_c && have_d {
                let base = seg * 4;
                self.state.rt_raw[base] = ((c >> 8) & 0xFF) as u8;
                self.state.rt_raw[base + 1] = (c & 0xFF) as u8;
                self.state.rt_raw[base + 2] = ((d >> 8) & 0xFF) as u8;
                self.state.rt_raw[base + 3] = (d & 0xFF) as u8;
                self.state.rt_mask |= 1u16 << seg;

                if self.state.rt_raw[base..base + 4].contains(&b'\r') {
                    if self.state.rt_end_seg.is_none_or(|end| seg < end) {
                        self.state.rt_end_seg = Some(seg);
                    }
                } else if self.state.rt_end_seg == Some(seg) {
                    self.state.rt_end_seg = None;
                }
            } else if version_b && have_d {
                let base = seg * 2;
                self.state.rt_raw[base] = ((d >> 8) & 0xFF) as u8;
                self.state.rt_raw[base + 1] = (d & 0xFF) as u8;
                self.state.rt_mask |= 1u16 << seg;

                if self.state.rt_raw[base..base + 2].contains(&b'\r') {
                    if self.state.rt_end_seg.is_none_or(|end| seg < end) {
                        self.state.rt_end_seg = Some(seg);
                    }
                } else if self.state.rt_end_seg == Some(seg) {
                    self.state.rt_end_seg = None;
                }
            }

            let needed_mask: u16 = match self.state.rt_end_seg {
                Some(end_seg) => ((1u32 << (end_seg + 1)) - 1) as u16,
                None => 0xFFFF,
            };

            if (self.state.rt_mask & needed_mask) == needed_mask {
                let raw_len = if version_b { 32 } else { 64 };
                let trimmed = trim_rds_trailing(&self.state.rt_raw[..raw_len]).to_vec();
                let rt_buf = convert_ebu_latin_to_utf8(&trimmed, parser::MAX_OUTPUT_TEXT_LEN);

                self.state.rt_mask = 0;
                self.state.rt_end_seg = None;
                self.rt_plus.set_text(&trimmed);
                self.state.rt_raw.fill(b' ');

                if self.state.rt_utf8 != rt_buf {
                    self.state.rt_utf8 = rt_buf.clone();
                    patch.rt = Some(rt_buf);
                    dirty = true;
                }

                self.update_rt_plus_fields(&mut patch, &mut dirty);
            }
        } else if group_type == 3 && !version_b && have_c && have_d {
            if d == AID_RT_PLUS {
                let oda_group = ((b >> 1) & 0x0F) as u8;
                let oda_is_b = (b & 0x01) != 0;

                // RT+ ODA uses a Type A group (Blocks C and D carry the two 18-bit tag descriptors).
                if !oda_is_b && oda_group >= 3 {
                    self.state.rtplus_group = Some(oda_group);
                    self.state.rtplus_group_is_b = false;
                    let ert = ((c >> 13) & 0x01) != 0;

                    if ert != self.state.rtplus_ert {
                        self.state.rtplus_ert = ert;
                        self.rt_plus.clear_tags();
                        self.update_rt_plus_fields(&mut patch, &mut dirty);
                    }
                }
            }
        } else if group_type == 4 && !version_b && have_c && have_d {
            let next_ct =
                parser::decode_rds_clock_time(b, c, d).filter(|ct_buf| self.state.ct != *ct_buf);

            if let Some(ct_buf) = next_ct {
                self.state.ct = ct_buf.clone();
                log_msg!(self.log, "rds", "ct pi={:04x} time={ct_buf}", self.state.pi);
                patch.ct = Some(ct_buf);
                dirty = true;
            }
        } else if group_type == 10 && !version_b && have_c && have_d {
            if let Some(ptyn_buf) = self.state.ptyn.feed(b, c, d) {
                log_msg!(
                    self.log,
                    "rds",
                    "ptyn pi={:04x} text=`{ptyn_buf}`",
                    self.state.pi
                );
                patch.ptyn = Some(ptyn_buf);
                dirty = true;
            }
        } else {
            let is_rtplus_group = self.state.rtplus_group == Some(group_type)
                && version_b == self.state.rtplus_group_is_b
                && have_c
                && have_d;

            if is_rtplus_group {
                if self.state.rtplus_ert {
                    return dirty.then_some(patch);
                }

                let type1 = (((b & 0x07) << 3) | ((c >> 13) & 0x07)) as u8;
                let start1 = ((c >> 7) & 0x3F) as usize;
                let len1 = (((c >> 1) & 0x3F) + 1) as usize;
                let type2 = (((c & 0x01) << 5) | ((d >> 11) & 0x1F)) as u8;
                let start2 = ((d >> 5) & 0x3F) as usize;
                let len2 = ((d & 0x1F) + 1) as usize;

                self.rt_plus.set_tags(
                    &parser::RdsRtPlusPayload {
                        toggle: (b & 0x10) != 0,
                        running: (b & 0x08) != 0,
                        ert: false,
                        tags: vec![
                            parser::RdsRtPlusTag {
                                content_type: type1,
                                start: start1,
                                length: len1,
                            },
                            parser::RdsRtPlusTag {
                                content_type: type2,
                                start: start2,
                                length: len2,
                            },
                        ],
                    },
                    true,
                );
                self.update_rt_plus_fields(&mut patch, &mut dirty);
            }
        }

        dirty.then_some(patch)
    }

    fn log_station_flags(&mut self, b: u16, group_type: u8, version_b: bool, tp: bool) {
        let version = if version_b { 'B' } else { 'A' };

        if group_type == 0 || (group_type == 15 && version_b) {
            let ta_ms = ((b >> 3) & 3) as u8;

            if self.state.last_tp != Some(tp) || self.state.last_ta_ms != Some(ta_ms) {
                log_msg!(
                    self.log,
                    "rds",
                    "flags pi={:04x} group={group_type}{version} B={b:04x} TP={} TA={} MS={}",
                    self.state.pi,
                    i32::from(tp),
                    ta_ms >> 1,
                    ta_ms & 1
                );
                self.state.last_ta_ms = Some(ta_ms);
            }
        } else if self.state.last_tp != Some(tp) {
            log_msg!(
                self.log,
                "rds",
                "flags pi={:04x} group={group_type}{version} B={b:04x} TP={}",
                self.state.pi,
                i32::from(tp)
            );
        }
    }

    fn update_rt_plus_fields(&mut self, patch: &mut RadioStatePatch, dirty: &mut bool) {
        let values = &self.rt_plus.fields().values;

        for content_type in 1..values.len() {
            let published = &mut self.state.rtplus_fields.values[content_type];

            if *published != values[content_type] {
                *published = values[content_type].clone();
                patch.rt_plus.insert(content_type as u8, published.clone());
                *dirty = true;
            }
        }
    }
}
