//! Decoded RDSData prefix from fm_rds.h. Counter widths differ after event_status.
use crate::protocol::state::RadioStatePatch;
use crate::rds::{ebu_latin::convert_ebu_latin_to_utf8, parser::decode_rds_country_iso};

#[derive(Default)]
pub(super) struct Decoder {
    pi: Option<u16>,
    ecc: Option<u8>,
}

fn text(src: &[u8]) -> String {
    let clean: Vec<_> = src
        .iter()
        .map(|&c| if c < 32 || c == 127 { b' ' } else { c })
        .collect();
    convert_ebu_latin_to_utf8(&clean, 256).trim_end().to_owned()
}

impl Decoder {
    pub fn parse(&mut self, buf: &[u8], band: (u32, u32)) -> Option<RadioStatePatch> {
        if !matches!(buf.len(), 688 | 824) {
            return None;
        }
        let word = |i: usize| u16::from_le_bytes([buf[i], buf[i + 1]]);
        let flags = word(554);
        if flags & 0x4000 != 0 {
            *self = Self::default();
            return Some(RadioStatePatch::station_metadata_reset());
        }
        let mut p = RadioStatePatch::empty();
        if flags & 2 != 0 && word(24) != 0 {
            let pi = word(24);
            if self.pi.is_some_and(|prev| prev != pi) {
                self.ecc = None;
                p = RadioStatePatch::station_metadata_reset();
            }
            self.pi = Some(pi);
            p.pi = Some(format!("{pi:04x}"));
        }
        if flags & 4 != 0 && buf[27] <= 31 {
            p.pty = Some(buf[27].into())
        }
        if flags & 8 != 0 {
            p.ps = Some(text(&buf[248..256]))
        }
        if flags & 0x40 != 0 && buf[548] <= 64 {
            p.rt = Some(text(&buf[290..290 + buf[548] as usize]))
        }
        if flags & 0x1000 != 0 {
            self.ecc = Some(buf[244]);
        }
        if flags & 0x1002 != 0
            && let (Some(pi), Some(ecc)) = (self.pi, self.ecc)
        {
            p.country = Some(
                decode_rds_country_iso(ecc, (pi >> 12) as u8)
                    .unwrap_or_default()
                    .into(),
            );
        }
        // 0x80 is a signal hint, not an AF list. A malformed list must not clear a good one.
        if flags & 0x100 != 0 && word(28) <= 25 {
            p.af_khz = (0..word(28) as usize)
                .map(|i| {
                    let khz = u32::from(word(30 + i * 2)) * 100;
                    (band.0..=band.1).contains(&khz).then_some(khz as i32)
                })
                .collect();
        }
        // RDS programme stereo flags are not receiver pilot detection.
        (p != RadioStatePatch::empty()).then_some(p)
    }
}
