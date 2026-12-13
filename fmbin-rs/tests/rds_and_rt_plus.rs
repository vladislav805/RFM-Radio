use fmbin::backend::v4l2_exynos::controls::{
    S610_RDS_BLK_A, S610_RDS_BLK_B, S610_RDS_BLK_C, S610_RDS_BLK_D,
};
use fmbin::backend::v4l2_exynos::rds_decoder::S610RdsDecoder;
use fmbin::log::Logger;
use fmbin::rds::ebu_latin::convert_ebu_latin_to_utf8;
use fmbin::rds::parser::{
    RdsRtPlusKind, RdsRtPlusPayload, RdsRtPlusTag, RdsSearchListKind, RdsTextPayloadKind,
    decode_rds_country_iso, get_rds_rt_plus_content_type_name, is_rt_plus_field,
    parse_rds_af_payload, parse_rds_ecc_payload, parse_rds_rt_plus_payload,
    parse_rds_search_list_payload, parse_rds_text_payload, parse_v4l2_raw_rds_ecc,
};
use fmbin::rds::rt_plus::RtPlusContext;

const TEST_LOG: Logger = Logger::new("test");

#[test]
fn parses_ps_and_rt_with_ebu_latin_and_padding() {
    // PS: 1 block (8 bytes), PTY=10, PI=0x7756, trailing NUL trimmed, trailing spaces kept.
    let ps_raw: &[u8] = &[
        1, 10, 0x77, 0x56, 0, b'R', b'A', b'D', b'I', b'O', b' ', b' ', 0x00,
    ];
    let ps = parse_rds_text_payload(ps_raw, RdsTextPayloadKind::ProgramService, 255).unwrap();
    assert_eq!(ps.pi, 0x7756);
    assert_eq!(ps.pty, 10);
    assert_eq!(ps.block_count, 1);
    assert_eq!(ps.text, "RADIO  ");
    assert_eq!(ps.raw_text, b"RADIO  ");

    // RT: length=14, contains EBU Latin 0xA9 (€), CR terminator cuts rest.
    let rt_raw: &[u8] = &[
        14, 7, 0x12, 0x34, 1, b'H', b'i', b' ', 0xA9, b' ', b'\r', b'X', b'Y', b'Z', b' ', b' ',
        b' ', b' ', b' ',
    ];
    let rt = parse_rds_text_payload(rt_raw, RdsTextPayloadKind::RadioText, 255).unwrap();
    assert_eq!(rt.pi, 0x1234);
    assert_eq!(rt.pty, 7);
    assert_eq!(rt.text, "Hi €");
    assert_eq!(rt.raw_text, &[b'H', b'i', b' ', 0xA9]);

    // Invalid payloads rejected.
    assert!(
        parse_rds_text_payload(&[0, 0, 0, 0, 0], RdsTextPayloadKind::ProgramService, 64).is_none()
    );
    assert!(
        parse_rds_text_payload(&[9, 0, 0, 0, 0], RdsTextPayloadKind::ProgramService, 64).is_none()
    );
    assert!(parse_rds_text_payload(&[65, 0, 0, 0, 0], RdsTextPayloadKind::RadioText, 64).is_none());
    assert!(parse_rds_text_payload(&[1, 2, 3], RdsTextPayloadKind::RadioText, 64).is_none());
}

#[test]
fn parses_af_and_search_lists() {
    let mut af_buf = Vec::new();
    af_buf.extend_from_slice(&101_100u32.to_le_bytes());
    af_buf.extend_from_slice(&0x7756u16.to_be_bytes());
    af_buf.push(2);
    af_buf.extend_from_slice(&88_500u32.to_le_bytes());
    af_buf.extend_from_slice(&104_300u32.to_le_bytes());

    let af = parse_rds_af_payload(&af_buf).unwrap();
    assert_eq!(af.current_frequency_khz, 101_100);
    assert_eq!(af.frequencies_khz, vec![88_500, 104_300]);

    // Relative offsets (Helium): lower=87500, offset 20 -> 88500, offset 272 -> 101100.
    let rel: &[u8] = &[2, 0x00, 20, 0x01, 0x10];
    let list =
        parse_rds_search_list_payload(rel, RdsSearchListKind::RelativeOffsets, 87_500).unwrap();
    assert_eq!(list.reported_count, 2);
    assert_eq!(list.frequencies_khz, vec![88_500, 101_100]);

    // Absolute 50 kHz channels (legacy V4L2): 1750 -> 87500.
    let abs: &[u8] = &[1, 0x06, 0xD6];
    let list = parse_rds_search_list_payload(abs, RdsSearchListKind::AbsoluteChannels, 0).unwrap();
    assert_eq!(list.frequencies_khz, vec![87_500]);
}

#[test]
fn decodes_country_ecc_and_v4l2_raw_rds() {
    assert_eq!(decode_rds_country_iso(0xe0, 0x7), Some("RU"));
    assert_eq!(decode_rds_country_iso(0xe0, 0x1), Some("DE"));
    assert_eq!(decode_rds_country_iso(0xe1, 0xc), Some("GB"));
    assert_eq!(decode_rds_country_iso(0xe0, 0x0), None);
    assert_eq!(decode_rds_country_iso(0x00, 0x7), None);

    let ecc_payload: &[u8] = &[12, 9, 0x72, 0x51, 1, 0, 0, 0, 7, 0xe0, 0, 0];
    assert_eq!(parse_rds_ecc_payload(ecc_payload), Some("RU"));

    let non_zero_variant: &[u8] = &[12, 9, 0x72, 0x51, 1, 0, 0, 1, 7, 0xe0, 0, 0];
    assert_eq!(parse_rds_ecc_payload(non_zero_variant), None);

    // Raw V4L2 3-byte blocks (lsb, msb, meta) for group 1A variant 0, PI=0x7251, ECC=0xE0.
    let block_a: u16 = 0x7251;
    let block_b: u16 = 0x1000; // group 1A
    let block_c: u16 = 0x00E0; // variant 0, ecc 0xE0
    let raw_v4l2: Vec<u8> = [(block_a, 0u8), (block_b, 1u8), (block_c, 2u8)]
        .into_iter()
        .flat_map(|(w, id)| [w as u8, (w >> 8) as u8, id])
        .collect();
    assert_eq!(parse_v4l2_raw_rds_ecc(&raw_v4l2), Some("RU"));
}

#[test]
fn parses_helium_and_qcom_rt_plus_payloads() {
    // Helium RT+: 15 bytes, length encoded as len - 1.
    let helium: &[u8] = &[
        0x0f, 0x07, 0x77, 0x56, 0x01, 0x0c, 0x00, 0x01, 0x01, 0x18, 0x19, 0x04, 0x00, 0x14, 0x00,
    ];
    let parsed = parse_rds_rt_plus_payload(helium, RdsRtPlusKind::Helium).unwrap();
    assert!(!parsed.toggle);
    assert!(parsed.running);
    assert!(!parsed.ert);
    assert_eq!(parsed.tags.len(), 2);
    assert_eq!(
        parsed.tags[0],
        RdsRtPlusTag {
            content_type: 1,
            start: 24,
            length: 26,
        }
    );
    assert_eq!(
        parsed.tags[1],
        RdsRtPlusTag {
            content_type: 4,
            start: 0,
            length: 21,
        }
    );

    // Qcom V4L2 RT+: [len, ert_flag, triplets...]
    let qcom: &[u8] = &[8, 0, 1, 5, 10, 4, 0, 4];
    let parsed = parse_rds_rt_plus_payload(qcom, RdsRtPlusKind::V4l2Qcom).unwrap();
    assert!(!parsed.ert);
    assert_eq!(parsed.tags.len(), 2);
    assert_eq!(parsed.tags[0].length, 10);
    assert_eq!(parsed.tags[1].content_type, 4);

    assert!(is_rt_plus_field(1));
    assert!(!is_rt_plus_field(0));
    assert!(!is_rt_plus_field(54));
    assert!(!is_rt_plus_field(55));
    assert!(is_rt_plus_field(56));
    assert_eq!(get_rds_rt_plus_content_type_name(1), "ITEM.TITLE");
    assert_eq!(get_rds_rt_plus_content_type_name(56), "PRIVATE.56");
    assert_eq!(get_rds_rt_plus_content_type_name(99), "UNKNOWN");
}

#[test]
fn rt_plus_context_handles_pending_tags_toggles_and_ebu_offsets() {
    let mut ctx = RtPlusContext::new(TEST_LOG);

    // Tags arrive before RadioText.
    ctx.set_tags(
        &RdsRtPlusPayload {
            toggle: false,
            running: true,
            ert: false,
            tags: vec![
                RdsRtPlusTag {
                    content_type: 4,
                    start: 0,
                    length: 4,
                },
                RdsRtPlusTag {
                    content_type: 1,
                    start: 7,
                    length: 4,
                },
            ],
        },
        true,
    );
    assert_eq!(ctx.fields().get(4), "");

    // Raw text with EBU Latin 0x82 ('é', 1 raw byte, 2 UTF-8 bytes) at index 1.
    // "Cédr - Song" -> raw length 11, UTF-8 length 12.
    let raw = [
        b'C', 0x82, b'd', b'r', b' ', b'-', b' ', b'S', b'o', b'n', b'g',
    ];
    assert!(ctx.set_text(&raw));
    assert_eq!(ctx.fields().get(4), "Cédr");
    assert_eq!(ctx.fields().get(1), "Song");
    assert_eq!(convert_ebu_latin_to_utf8(&raw, 64), "Cédr - Song");

    // Toggle changes -> item fields cleared and held pending until next RadioText.
    ctx.set_tags(
        &RdsRtPlusPayload {
            toggle: true,
            running: true,
            ert: false,
            tags: vec![RdsRtPlusTag {
                content_type: 1,
                start: 0,
                length: 4,
            }],
        },
        true,
    );
    assert_eq!(ctx.fields().get(1), "");
    assert_eq!(ctx.fields().get(4), "");

    assert!(ctx.set_text(b"Next Track"));
    assert_eq!(ctx.fields().get(1), "Next");
}

#[test]
fn s610_decoder_requires_two_hits_and_decodes_ps_rt_ecc_and_rt_plus() {
    let mut decoder = S610RdsDecoder::new(TEST_LOG);

    let feed_group = |dec: &mut S610RdsDecoder, a: u16, b: u16, c: u16, d: u16| {
        assert!(dec.process_block(a, S610_RDS_BLK_A, 0).is_none());
        assert!(dec.process_block(b, S610_RDS_BLK_B, 0).is_none());
        assert!(dec.process_block(c, S610_RDS_BLK_C, 0).is_none());
        dec.process_block(d, S610_RDS_BLK_D, 0)
    };

    // First hit of PI=0x7251 PTY=9 -> not yet confirmed.
    let b0: u16 = (1 << 10) | (9 << 5);
    assert!(feed_group(&mut decoder, 0x7251, b0, 0, u16::from_be_bytes(*b"FM")).is_none());

    // Second hit confirms PI, PTY, and TP.
    let patch = feed_group(&mut decoder, 0x7251, b0, 0, u16::from_be_bytes(*b"FM")).unwrap();
    assert_eq!(patch.pi.as_deref(), Some("7251"));
    assert_eq!(patch.pty, Some(9));
    assert_eq!(patch.tp, Some(true));

    // Feed 2 full cycles of PS "FM RADIO" -> emitted on second cycle.
    let segs = [b"FM", b" R", b"AD", b"IO"];
    let mut emitted_ps = None;

    for _cycle in 0..2 {
        for (seg, chars) in segs.iter().enumerate() {
            let b = (1 << 10) | (9 << 5) | (seg as u16);

            if let Some(p) = feed_group(&mut decoder, 0x7251, b, 0, u16::from_be_bytes(**chars))
                && p.ps.is_some()
            {
                emitted_ps = p.ps;
            }
        }
    }

    assert_eq!(emitted_ps.as_deref(), Some("FM RADIO"));

    // Group 1A variant 0 ECC=0xE0 -> RU after 2 hits.
    let b1a = (1 << 12) | (1 << 10) | (9 << 5);
    assert!(feed_group(&mut decoder, 0x7251, b1a, 0x00E0, 0).is_none());
    let patch = feed_group(&mut decoder, 0x7251, b1a, 0x00E0, 0).unwrap();
    assert_eq!(patch.country.as_deref(), Some("RU"));

    // Error block resets in-flight group.
    assert!(decoder.process_block(0x7251, S610_RDS_BLK_A, 0).is_none());
    assert!(decoder.process_block(b1a, S610_RDS_BLK_B, 1).is_none());
    assert!(decoder.process_block(0x00E0, S610_RDS_BLK_C, 0).is_none());
    assert!(decoder.process_block(0, S610_RDS_BLK_D, 0).is_none());

    // Group 2A RT "Hit - Song\r " across 3 segments.
    let rt_chunks = [b"Hit ", b"- So", b"ng\r "];
    let mut emitted_rt = None;

    for (seg, chunk) in rt_chunks.iter().enumerate() {
        let b = (2 << 12) | (1 << 10) | (9 << 5) | (seg as u16);
        let c = u16::from_be_bytes([chunk[0], chunk[1]]);
        let d = u16::from_be_bytes([chunk[2], chunk[3]]);

        if let Some(p) = feed_group(&mut decoder, 0x7251, b, c, d)
            && p.rt.is_some()
        {
            emitted_rt = p.rt;
        }
    }

    assert_eq!(emitted_rt.as_deref(), Some("Hit - Song"));

    // Group 3A announces RT+ ODA on group 11A (0x4BD7).
    let b3a = (3 << 12) | (1 << 10) | (9 << 5) | (11 << 1);
    let _ = feed_group(&mut decoder, 0x7251, b3a, 0x0000, 0x4BD7);

    // Group 11A carries RT+ tags: ITEM.TITLE (1) at start=6, len=4 ("Song"); ITEM.ARTIST (4) at start=0, len=3 ("Hit").
    let ct1: u16 = 1;
    let start1: u16 = 6;
    let len1_minus1: u16 = 3;
    let ct2: u16 = 4;
    let start2: u16 = 0;
    let len2_minus1: u16 = 2;
    let b11a = (11 << 12) | (1 << 10) | (9 << 5) | 0x08 | ((ct1 >> 3) & 0x07);
    let c11a = ((ct1 & 0x07) << 13) | (start1 << 7) | (len1_minus1 << 1) | ((ct2 >> 5) & 0x01);
    let d11a = ((ct2 & 0x1F) << 11) | (start2 << 5) | (len2_minus1 & 0x1F);
    let patch = feed_group(&mut decoder, 0x7251, b11a, c11a, d11a).unwrap();
    assert_eq!(patch.rt_plus.get(&1).map(String::as_str), Some("Song"));
    assert_eq!(patch.rt_plus.get(&4).map(String::as_str), Some("Hit"));

    // Group 10A PTYN: "3BE3DA" (keep TP=1, PTY=9 in block B).
    let b10_0 = 0xA130 | (1 << 10);
    let b10_1 = 0xA131 | (1 << 10);
    assert!(feed_group(&mut decoder, 0x7251, b10_0, 0x3342, 0x4533).is_none());
    let patch = feed_group(&mut decoder, 0x7251, b10_1, 0x4441, 0x0000).unwrap();
    assert_eq!(patch.ptyn.as_deref(), Some("3BE3DA"));

    // Group 4A CT: MJD 61386, 23:07 UTC + 1.0h -> 2026-12-13 00:07:00.
    let mjd: u32 = 61_386;
    let b4 = ((4u32 << 12) | (1 << 10) | ((mjd >> 15) & 0x03)) as u16;
    let c4 = (((mjd & 0x7FFF) << 1) | 1) as u16;
    let d4 = (7u16 << 12) | (7u16 << 6) | 2;
    let patch = feed_group(&mut decoder, 0x7251, b4, c4, d4).unwrap();
    assert_eq!(patch.ct.as_deref(), Some("2026-12-13 00:07:00"));

    // 0A group with TA=1 (bit 4) and MS=1 (bit 3) -> ta=true, ms="music".
    let patch = feed_group(&mut decoder, 0x7251, 0x0418, 0, 0).unwrap();
    assert_eq!(patch.ta, Some(true));
    assert_eq!(patch.ms.as_deref(), Some("music"));

    // 15B group with TA=0 and MS=0 -> ta=false, ms="speech".
    let patch = feed_group(&mut decoder, 0x7251, 0xFC00, 0x7251, 0xFC00).unwrap();
    assert_eq!(patch.ta, Some(false));
    assert_eq!(patch.ms.as_deref(), Some("speech"));
}

#[test]
fn decodes_clock_time_4a_and_assembles_ptyn_10a() {
    use fmbin::rds::parser::{RdsPtynAssembler, decode_rds_clock_time};

    let encode_ct = |mjd: u32, hour: u16, minute: u16, neg: bool, offset_half: u16| {
        let b = ((4u32 << 12) | ((mjd >> 15) & 0x03)) as u16;
        let c = (((mjd & 0x7FFF) << 1) | ((hour as u32 >> 4) & 0x01)) as u16;
        let d = ((hour & 0x0F) << 12)
            | ((minute & 0x3F) << 6)
            | if neg { 1 << 5 } else { 0 }
            | (offset_half & 0x1F);
        (b, c, d)
    };

    // 2026-12-12 23:07 UTC + 1.0h -> 2026-12-13 00:07:00.
    let (b, c, d) = encode_ct(61_386, 23, 7, false, 2);
    assert_eq!(
        decode_rds_clock_time(b, c, d).as_deref(),
        Some("2026-12-13 00:07:00")
    );

    // Backwards midnight rollover across leap day: 2024-03-01 00:30 UTC - 2.0h -> 2024-02-29 22:30:00.
    let (b, c, d) = encode_ct(60_370, 0, 30, true, 4);
    assert_eq!(
        decode_rds_clock_time(b, c, d).as_deref(),
        Some("2024-02-29 22:30:00")
    );

    // Invalid hour, minute, offset, and out-of-range MJD.
    let (b, c, d) = encode_ct(61_386, 24, 0, false, 0);
    assert!(decode_rds_clock_time(b, c, d).is_none());
    let (b, c, d) = encode_ct(61_386, 12, 60, false, 0);
    assert!(decode_rds_clock_time(b, c, d).is_none());
    let (b, c, d) = encode_ct(61_386, 12, 0, false, 30);
    assert!(decode_rds_clock_time(b, c, d).is_none());
    let (b, c, d) = encode_ct(1_000, 12, 0, false, 0);
    assert!(decode_rds_clock_time(b, c, d).is_none());

    // 10A PTYN assembler with dedup and A/B toggle.
    let mut ptyn = RdsPtynAssembler::new();
    assert!(ptyn.feed(0xA130, 0x3342, 0x4533).is_none());
    assert_eq!(ptyn.feed(0xA131, 0x4441, 0x0000).as_deref(), Some("3BE3DA"));
    assert!(ptyn.feed(0xA130, 0x3342, 0x4533).is_none());
    assert!(ptyn.feed(0xA131, 0x4441, 0x0000).is_none());
    assert!(ptyn.feed(0xA120, 0x524F, 0x434B).is_none());
    assert_eq!(ptyn.feed(0xA121, 0x2020, 0x2020).as_deref(), Some("ROCK"));
}
