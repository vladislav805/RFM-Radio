use crate::rds::ebu_latin::convert_ebu_latin_to_utf8;

/// Qualcomm PS/RT header size: `[0]=count/length, [1]=PTY, [2..3]=PI, [4]=zero (PS) or RadioText A/B (RT)`.
pub const RDS_TEXT_HEADER_SIZE: usize = 5;

/// Low-nibble block count mask in Program Service header byte `[0]`.
pub const RDS_PS_COUNT_MASK: u8 = 0x0f;

/// 7-bit character length mask in RadioText header byte `[0]`.
pub const RDS_RT_LENGTH_MASK: u8 = 0x7f;

/// 5-bit Program Type (PTY) mask in RDS header byte `[1]`.
pub const RDS_PTY_MASK: u8 = 0x1f;

/// Bit shift to extract the 4-bit IEC 62106 country nibble from a 16-bit PI code.
pub const RDS_PI_COUNTRY_CODE_SHIFT: u32 = 12;

/// Bit mask for the 4-bit country nibble in a 16-bit PI code.
pub const RDS_PI_COUNTRY_CODE_MASK: u16 = 0x0f;

/// Shared header byte offset of PTY in PS/RT/ECC payloads.
pub const RDS_TEXT_PTY_OFFSET: usize = 1;

/// Byte offset of the big-endian 16-bit PI code in shared PS/RT/ECC headers.
pub const RDS_TEXT_PI_OFFSET: usize = 2;

/// Frequency step size (kHz) used in hardware search-list payloads.
pub const RDS_SEARCH_CHANNEL_STEP_KHZ: i32 = 50;

/// Byte offset of the big-endian PI code inside a HAL group 1A (ECC) payload.
pub const RDS_ECC_PI_OFFSET: usize = 2;

/// Cherokee group 1A variant selector offset. Callback byte `[5]` carries radio paging codes.
/// Reference: `android_vendor_qcom_proprietary/fm/fmtest/fmconfig_cherokee.h` (lines 288-298).
pub const RDS_ECC_VARIANT_OFFSET: usize = 7;

/// Group 1A variant 0 carrying Extended Country Code slow labelling.
pub const RDS_ECC_VARIANT_SLOW_LABELLING: u8 = 0;

/// Byte offset of the low slow-labelling byte (ECC) inside a HAL ECC payload.
pub const RDS_ECC_VALUE_OFFSET: usize = 9;

/// Byte length of a single V4L2 raw RDS block record (`[0]=LSB, [1]=MSB, [2]=meta`).
pub const RDS_RAW_TUPLE_SIZE: usize = 3;

/// Bit mask selecting the block identifier (A/B/C/D) in V4L2 raw RDS metadata byte `[2]`.
pub const RDS_RAW_BLOCK_ID_MASK: u8 = 0x07;

/// Error indicator bit in V4L2 raw RDS metadata byte `[2]` for uncorrectable blocks.
pub const RDS_RAW_BLOCK_ERROR_BIT: u8 = 0x80;

/// V4L2 raw RDS block A index carrying PI.
pub const RDS_RAW_BLOCK_A: u8 = 0;

/// V4L2 raw RDS block B index carrying group type and version.
pub const RDS_RAW_BLOCK_B: u8 = 1;

/// V4L2 raw RDS block C index carrying group 1A variant and ECC slow labelling.
pub const RDS_RAW_BLOCK_C: u8 = 2;

/// Bit shift locating the 5-bit group-type+version field in block B.
pub const RDS_RAW_GROUP_TYPE_SHIFT: u32 = 11;

/// Bit mask isolating the 5-bit group-type+version field in block B.
pub const RDS_RAW_GROUP_TYPE_MASK: u16 = 0x1f;

/// 5-bit block B group selector value for RDS group 1A (`(1 << 1) | 0 = 0x02`).
pub const RDS_RAW_GROUP_1A: u16 = 1 << 1;

/// Bit shift locating the 3-bit slow-labelling variant in block C of group 1A.
pub const RDS_RAW_VARIANT_SHIFT: u32 = 12;

/// Bit mask isolating the 3-bit slow-labelling variant in block C of group 1A.
pub const RDS_RAW_VARIANT_MASK: u16 = 0x07;

/// Helium carries up to 200 bytes of AF entries (one int32 frequency per entry).
pub const MAX_RDS_AF_COUNT: usize = 50;

/// HAL search-list callback struct holds `rel_freq[20]`.
pub const MAX_RDS_SEARCH_COUNT: usize = 20;

/// Maximum raw pre-conversion EBU Latin byte buffer length (PS <= 8*8, RT <= 64).
pub const MAX_RAW_TEXT_LEN: usize = 65;

/// Worst-case UTF-8 byte cap for converted RDS text (64 chars x 3 UTF-8 bytes fits in 255).
pub const MAX_OUTPUT_TEXT_LEN: usize = 255;

/// Empty RT+ tag slot (ETSI TS 102 980, Annex A).
pub const RT_PLUS_CONTENT_TYPE_UNUSED: u8 = 0;

/// `ITEM.GENRE` (11) ends the `ITEM.*` range (codes 1..=11).
pub const RT_PLUS_LAST_ITEM_TYPE: u8 = 11;

/// Broadcast RT+ content type occupies six bits (0..63).
pub const RT_PLUS_CONTENT_TYPE_TABLE_SIZE: usize = 64;

const AF_METADATA_SIZE: usize = 7;
const AF_ENTRY_SIZE: usize = 4;
const SEARCH_ENTRY_SIZE: usize = 2;
const ECC_PAYLOAD_SIZE: usize = 12;
const HELIUM_RT_PLUS_PAYLOAD_SIZE: usize = 15;
const V4L2_QCOM_RT_PLUS_HEADER_SIZE: usize = 2;
const V4L2_QCOM_RT_PLUS_TRIPLET_SIZE: usize = 3;
const PS_BLOCK_SIZE: usize = 8;
const MAX_PS_BLOCKS: usize = 8;
const MAX_RT_TEXT_LEN: usize = 64;

pub const fn is_rt_plus_field(content_type: u8) -> bool {
    content_type > RT_PLUS_CONTENT_TYPE_UNUSED
        && (content_type as usize) < RT_PLUS_CONTENT_TYPE_TABLE_SIZE
        && content_type != 54
        && content_type != 55
}

pub const fn rds_decode_pty(header_byte: u8) -> u8 {
    header_byte & RDS_PTY_MASK
}

pub const fn rds_decode_pi_country_code(pi: u16) -> u8 {
    ((pi >> RDS_PI_COUNTRY_CODE_SHIFT) & RDS_PI_COUNTRY_CODE_MASK) as u8
}

pub fn rds_read_be16(bytes: &[u8], offset: usize) -> Option<u16> {
    let slice = bytes.get(offset..offset + 2)?;
    Some(u16::from_be_bytes([slice[0], slice[1]]))
}

fn read_le32(bytes: &[u8], offset: usize) -> Option<u32> {
    let slice = bytes.get(offset..offset + 4)?;
    Some(u32::from_le_bytes([slice[0], slice[1], slice[2], slice[3]]))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RdsTextPayloadKind {
    ProgramService,
    RadioText,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RdsSearchListKind {
    RelativeOffsets,
    AbsoluteChannels,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RdsRtPlusKind {
    Helium,
    V4l2Qcom,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RdsRtPlusTag {
    pub content_type: u8,
    pub start: usize,
    pub length: usize,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RdsRtPlusPayload {
    pub toggle: bool,
    pub running: bool,
    pub ert: bool,
    pub tags: Vec<RdsRtPlusTag>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RdsTextPayload {
    pub pi: u16,
    pub pty: u8,
    pub block_count: usize,
    pub text: String,
    /// Raw EBU Latin G0 bytes after terminator/padding trim, before UTF-8 conversion.
    /// RT+ tag start/length indices refer to these bytes.
    pub raw_text: Vec<u8>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RdsAfList {
    pub current_frequency_khz: i32,
    /// Raw 2-byte PI field from payload bytes `[4..6]` (endianness is driver-specific).
    pub pi_bytes: [u8; 2],
    pub frequencies_khz: Vec<i32>,
}

impl RdsAfList {
    pub const fn pi_le(&self) -> u16 {
        u16::from_le_bytes(self.pi_bytes)
    }

    pub const fn pi_be(&self) -> u16 {
        u16::from_be_bytes(self.pi_bytes)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RdsSearchList {
    pub reported_count: usize,
    pub frequencies_khz: Vec<i32>,
}

pub fn parse_rds_text_payload(
    payload: &[u8],
    kind: RdsTextPayloadKind,
    max_text_len: usize,
) -> Option<RdsTextPayload> {
    if payload.len() < RDS_TEXT_HEADER_SIZE {
        return None;
    }

    let unit_count = match kind {
        RdsTextPayloadKind::ProgramService => (payload[0] & RDS_PS_COUNT_MASK) as usize,
        RdsTextPayloadKind::RadioText => (payload[0] & RDS_RT_LENGTH_MASK) as usize,
    };

    let max_units = match kind {
        RdsTextPayloadKind::ProgramService => MAX_PS_BLOCKS,
        RdsTextPayloadKind::RadioText => MAX_RT_TEXT_LEN,
    };

    if unit_count > max_units {
        return None;
    }

    if kind == RdsTextPayloadKind::ProgramService && unit_count == 0 {
        return None;
    }

    let mut raw_len = match kind {
        RdsTextPayloadKind::ProgramService => unit_count * PS_BLOCK_SIZE,
        RdsTextPayloadKind::RadioText => unit_count,
    };

    raw_len = raw_len
        .min(MAX_RAW_TEXT_LEN)
        .min(payload.len() - RDS_TEXT_HEADER_SIZE);

    let mut raw_slice = &payload[RDS_TEXT_HEADER_SIZE..RDS_TEXT_HEADER_SIZE + raw_len];

    // Raw-byte post-processing runs BEFORE UTF-8 conversion: 0xff is vendor padding
    // here, and RT+ tag indices refer to raw EBU Latin bytes (issue #103).
    // NUL is trimmed for both kinds; PS keeps trailing spaces.
    let cr_pos = if kind == RdsTextPayloadKind::RadioText {
        raw_slice.iter().position(|&b| b == b'\r')
    } else {
        None
    };

    if let Some(pos) = cr_pos {
        raw_slice = &raw_slice[..pos];
    }

    while let Some(&last) = raw_slice.last() {
        let padding = last == 0x00
            || (kind == RdsTextPayloadKind::RadioText && (last == b' ' || last == 0xff));

        if !padding {
            break;
        }

        raw_slice = &raw_slice[..raw_slice.len() - 1];
    }

    let max_output_bytes = max_text_len.min(MAX_OUTPUT_TEXT_LEN);
    let text = convert_ebu_latin_to_utf8(raw_slice, max_output_bytes);
    let pi = rds_read_be16(payload, RDS_TEXT_PI_OFFSET)?;
    let pty = rds_decode_pty(payload[RDS_TEXT_PTY_OFFSET]);

    let block_count = if kind == RdsTextPayloadKind::ProgramService {
        unit_count
    } else {
        0
    };

    Some(RdsTextPayload {
        pi,
        pty,
        block_count,
        text,
        raw_text: raw_slice.to_vec(),
    })
}

pub fn parse_rds_af_payload(payload: &[u8]) -> Option<RdsAfList> {
    if payload.len() < AF_METADATA_SIZE {
        return None;
    }

    let count = payload[6] as usize;

    if count > MAX_RDS_AF_COUNT {
        return None;
    }

    let required_len = AF_METADATA_SIZE.checked_add(count.checked_mul(AF_ENTRY_SIZE)?)?;

    if payload.len() < required_len {
        return None;
    }

    let current_frequency_khz = i32::try_from(read_le32(payload, 0)?).ok()?;
    let pi_bytes = [payload[4], payload[5]];
    let mut frequencies_khz = Vec::with_capacity(count);

    for i in 0..count {
        let offset = AF_METADATA_SIZE + i * AF_ENTRY_SIZE;
        let freq = i32::try_from(read_le32(payload, offset)?).ok()?;

        if freq <= 0 {
            return None;
        }

        frequencies_khz.push(freq);
    }

    Some(RdsAfList {
        current_frequency_khz,
        pi_bytes,
        frequencies_khz,
    })
}

pub fn parse_rds_search_list_payload(
    payload: &[u8],
    kind: RdsSearchListKind,
    lower_frequency_khz: i32,
) -> Option<RdsSearchList> {
    if payload.is_empty() {
        return None;
    }

    let reported_count = payload[0] as usize;

    if reported_count > MAX_RDS_SEARCH_COUNT {
        return None;
    }

    let required_len = 1usize.checked_add(reported_count.checked_mul(SEARCH_ENTRY_SIZE)?)?;

    if payload.len() < required_len {
        return None;
    }

    let mut frequencies_khz = Vec::with_capacity(reported_count);

    for i in 0..reported_count {
        let offset = 1 + i * SEARCH_ENTRY_SIZE;
        let raw = rds_read_be16(payload, offset)? as i32;
        let delta = raw.checked_mul(RDS_SEARCH_CHANNEL_STEP_KHZ)?;

        let freq = match kind {
            RdsSearchListKind::RelativeOffsets => lower_frequency_khz.checked_add(delta)?,
            RdsSearchListKind::AbsoluteChannels => delta,
        };

        frequencies_khz.push(freq);
    }

    Some(RdsSearchList {
        reported_count,
        frequencies_khz,
    })
}

struct RdsCountryRow {
    ecc: u8,
    iso_codes: &'static str,
}

/// IEC 62106 registered country identifiers, indexed by the country nibble in PI (1..=15).
const RDS_COUNTRY_ROWS: &[RdsCountryRow] = &[
    RdsCountryRow {
        ecc: 0xa0,
        iso_codes: "USUSUSUSUSUSUSUSUSUSUS--USUS--",
    },
    RdsCountryRow {
        ecc: 0xa1,
        iso_codes: "--------------------CACACACAGL",
    },
    RdsCountryRow {
        ecc: 0xa2,
        iso_codes: "AIAGECFKBBBZKYCRCUARBRBMANGPBS",
    },
    RdsCountryRow {
        ecc: 0xa3,
        iso_codes: "BOCOJMMQGFPYNI--PADMDOCLGDTCGY",
    },
    RdsCountryRow {
        ecc: 0xa4,
        iso_codes: "GTHNAW--MSTTPESRUYKNLCSVHTVE--",
    },
    RdsCountryRow {
        ecc: 0xa5,
        iso_codes: "--------------------MXVCMXMXMX",
    },
    RdsCountryRow {
        ecc: 0xa6,
        iso_codes: "----------------------------PM",
    },
    RdsCountryRow {
        ecc: 0xd0,
        iso_codes: "CMCFDJMGMLAOGQGAGNZABFCGTGBJMW",
    },
    RdsCountryRow {
        ecc: 0xd1,
        iso_codes: "NALRGHMRSTCVSNGMBI--BWKMTZETBG",
    },
    RdsCountryRow {
        ecc: 0xd2,
        iso_codes: "SLZWMZUGSZKESONETDGWZRCITZZM--",
    },
    RdsCountryRow {
        ecc: 0xd3,
        iso_codes: "----EH--RWLS--SC--MU--SD------",
    },
    RdsCountryRow {
        ecc: 0xe0,
        iso_codes: "DEDZADILITBERUPSALATHUMTDE--EG",
    },
    RdsCountryRow {
        ecc: 0xe1,
        iso_codes: "GRCYSMCHJOFILUBGDKGIIQGBLYROFR",
    },
    RdsCountryRow {
        ecc: 0xe2,
        iso_codes: "MACZPLVASKSYTN--LIISMCLTRSESNO",
    },
    RdsCountryRow {
        ecc: 0xe3,
        iso_codes: "MEIETRMK------NLLVLBAZHRKZSEBY",
    },
    RdsCountryRow {
        ecc: 0xe4,
        iso_codes: "MDEEKG----UAKSPTSIAM--GE----BA",
    },
    RdsCountryRow {
        ecc: 0xf0,
        iso_codes: "AUAUAUAUAUAUAUAUSAAFMMCNKPBHMY",
    },
    RdsCountryRow {
        ecc: 0xf1,
        iso_codes: "KIBTBDPKFJOMNRIRNZSBBNLKTWKRHK",
    },
    RdsCountryRow {
        ecc: 0xf2,
        iso_codes: "KWQAKHWSINMOVNPHJPSGMVIDAENPVU",
    },
    RdsCountryRow {
        ecc: 0xf3,
        iso_codes: "LATHTO----------PG--YE----FMMN",
    },
];

pub fn decode_rds_country_iso(ecc: u8, country_code: u8) -> Option<&'static str> {
    if !(1..=15).contains(&country_code) {
        return None;
    }

    let row = RDS_COUNTRY_ROWS.iter().find(|r| r.ecc == ecc)?;
    let offset = (country_code as usize - 1) * 2;
    let code = row.iso_codes.get(offset..offset + 2)?;

    if code.starts_with('-') {
        return None;
    }

    Some(code)
}

/// Decodes the country from the PI high nibble (`[2]`) and ECC (`[9]`) in a 12-byte HAL group 1A payload.
pub fn parse_rds_ecc_payload(payload: &[u8]) -> Option<&'static str> {
    if payload.len() < ECC_PAYLOAD_SIZE {
        return None;
    }

    if payload[RDS_ECC_VARIANT_OFFSET] != RDS_ECC_VARIANT_SLOW_LABELLING {
        return None;
    }

    let pi = rds_read_be16(payload, RDS_ECC_PI_OFFSET)?;
    let ecc = payload[RDS_ECC_VALUE_OFFSET];
    decode_rds_country_iso(ecc, rds_decode_pi_country_code(pi))
}

/// Parses standard V4L2 raw RDS blocks (3 bytes per block: lsb, msb, block_id)
/// looking for RDS group 1A variant 0 and decoding the ISO country code.
pub fn parse_v4l2_raw_rds_ecc(payload: &[u8]) -> Option<&'static str> {
    parse_v4l2_raw_rds_ecc_with_pi(payload).map(|(_, iso)| iso)
}

pub fn parse_v4l2_raw_rds_ecc_with_pi(payload: &[u8]) -> Option<(u16, &'static str)> {
    if payload.len() < RDS_RAW_TUPLE_SIZE {
        return None;
    }

    let mut has_a = false;
    let mut has_b = false;
    let mut is_group_1a = false;
    let mut pi: u16 = 0;

    for chunk in payload.as_chunks::<RDS_RAW_TUPLE_SIZE>().0 {
        let lsb = chunk[0];
        let msb = chunk[1];
        let block = chunk[2];
        let block_id = block & RDS_RAW_BLOCK_ID_MASK;
        let has_error = (block & RDS_RAW_BLOCK_ERROR_BIT) != 0;

        if has_error {
            has_a = false;
            has_b = false;
            is_group_1a = false;
            continue;
        }

        let word = u16::from_be_bytes([msb, lsb]);

        if block_id == RDS_RAW_BLOCK_A {
            pi = word;
            has_a = true;
            has_b = false;
            is_group_1a = false;
        } else if block_id == RDS_RAW_BLOCK_B {
            is_group_1a = has_a
                && (((word >> RDS_RAW_GROUP_TYPE_SHIFT) & RDS_RAW_GROUP_TYPE_MASK)
                    == RDS_RAW_GROUP_1A);
            has_b = has_a;
        } else if block_id == RDS_RAW_BLOCK_C && has_a && has_b && is_group_1a {
            let variant = ((word >> RDS_RAW_VARIANT_SHIFT) & RDS_RAW_VARIANT_MASK) as u8;

            if variant == RDS_ECC_VARIANT_SLOW_LABELLING {
                let ecc = (word & 0xff) as u8;
                let country_code = rds_decode_pi_country_code(pi);

                if let Some(iso) = decode_rds_country_iso(ecc, country_code) {
                    return Some((pi, iso));
                }
            }

            has_a = false;
            has_b = false;
            is_group_1a = false;
        }
    }

    None
}

pub fn parse_rds_rt_plus_payload(payload: &[u8], kind: RdsRtPlusKind) -> Option<RdsRtPlusPayload> {
    if payload.is_empty() {
        return None;
    }

    match kind {
        RdsRtPlusKind::Helium => {
            // HAL vendor callback payload layout (15 bytes):
            //   [0]     = payload length (>= 15)
            //   [1]     = PTY (5 bits)
            //   [2..3]  = PI (16-bit big-endian)
            //   [4]     = Traffic Programme (prgm_code_flag)
            //   [5]     = ODA group number (e.g. 0x0C = group 12A)
            //   [6]     = item_toggle (flips when a new programme item starts)
            //   [7]     = item_running (set while the item is on air)
            //   [8..10] = tag 1 (content_type, start, length - 1)
            //   [11..13]= tag 2 (content_type, start, length - 1)
            //   [14]    = padding
            if payload.len() < HELIUM_RT_PLUS_PAYLOAD_SIZE {
                return None;
            }

            let mut out = RdsRtPlusPayload {
                toggle: payload[6] != 0,
                running: payload[7] != 0,
                ert: false,
                tags: Vec::with_capacity(2),
            };

            for base in [8usize, 11usize] {
                let content_type = payload[base];

                if content_type != 0 && out.tags.len() < 2 {
                    out.tags.push(RdsRtPlusTag {
                        content_type,
                        start: payload[base + 1] as usize,
                        // HAL encodes tag length as length - 1; add 1 for true char count.
                        length: payload[base + 2] as usize + 1,
                    });
                }
            }

            Some(out)
        }
        RdsRtPlusKind::V4l2Qcom => {
            // Legacy IRIS kernel V4L2 payload layout (`TAVARUA_BUF_RT_PLUS`):
            //   [0]   = payload length
            //   [1]   = RT/eRT flag (1 = eRT, 0 = RT)
            //   [2..] = 3-byte tag triplets (content_type, start, length)
            if payload.len() < V4L2_QCOM_RT_PLUS_HEADER_SIZE {
                return None;
            }

            let mut out = RdsRtPlusPayload {
                toggle: false,
                running: false,
                ert: payload[1] != 0,
                tags: Vec::with_capacity(2),
            };

            let triplets = payload[V4L2_QCOM_RT_PLUS_HEADER_SIZE..]
                .as_chunks::<V4L2_QCOM_RT_PLUS_TRIPLET_SIZE>()
                .0;

            for triplet in triplets {
                let content_type = triplet[0];

                if content_type != 0 && out.tags.len() < 2 {
                    out.tags.push(RdsRtPlusTag {
                        content_type,
                        start: triplet[1] as usize,
                        length: triplet[2] as usize,
                    });
                }
            }

            Some(out)
        }
    }
}

/// ETSI TS 102 980, table A.1 (codes shared with FM RT+).
pub const RT_PLUS_CONTENT_TYPE_NAMES: [&str; RT_PLUS_CONTENT_TYPE_TABLE_SIZE] = [
    "UNKNOWN",                   // 0
    "ITEM.TITLE",                // 1
    "ITEM.ALBUM",                // 2
    "ITEM.TRACKNUMBER",          // 3
    "ITEM.ARTIST",               // 4
    "ITEM.COMPOSITION",          // 5
    "ITEM.MOVEMENT",             // 6
    "ITEM.CONDUCTOR",            // 7
    "ITEM.COMPOSER",             // 8
    "ITEM.BAND",                 // 9
    "ITEM.COMMENT",              // 10
    "ITEM.GENRE",                // 11
    "INFO.NEWS",                 // 12
    "INFO.NEWS.LOCAL",           // 13
    "INFO.STOCKMARKET",          // 14
    "INFO.SPORT",                // 15
    "INFO.LOTTERY",              // 16
    "INFO.HOROSCOPE",            // 17
    "INFO.DAILY_DIVERSION",      // 18
    "INFO.HEALTH",               // 19
    "INFO.EVENT",                // 20
    "INFO.SCENE",                // 21
    "INFO.CINEMA",               // 22
    "INFO.TV",                   // 23
    "INFO.DATE_TIME",            // 24
    "INFO.WEATHER",              // 25
    "INFO.TRAFFIC",              // 26
    "INFO.ALARM",                // 27
    "INFO.ADVERTISEMENT",        // 28
    "INFO.URL",                  // 29
    "INFO.OTHER",                // 30
    "STATIONNAME.SHORT",         // 31
    "STATIONNAME.LONG",          // 32
    "PROGRAMME.NOW",             // 33
    "PROGRAMME.NEXT",            // 34
    "PROGRAMME.PART",            // 35
    "PROGRAMME.HOST",            // 36
    "PROGRAMME.EDITORIAL_STAFF", // 37
    "PROGRAMME.FREQUENCY",       // 38
    "PROGRAMME.HOMEPAGE",        // 39
    "PROGRAMME.SUBCHANNEL",      // 40
    "PHONE.HOTLINE",             // 41
    "PHONE.STUDIO",              // 42
    "PHONE.OTHER",               // 43
    "SMS.STUDIO",                // 44
    "SMS.OTHER",                 // 45
    "EMAIL.HOTLINE",             // 46
    "EMAIL.STUDIO",              // 47
    "EMAIL.OTHER",               // 48
    "MMS.OTHER",                 // 49
    "CHAT",                      // 50
    "CHAT.CENTER",               // 51
    "VOTE.QUESTION",             // 52
    "VOTE.CENTRE",               // 53
    "RESERVED",                  // 54
    "RESERVED",                  // 55
    "PRIVATE.56",                // 56
    "PRIVATE.57",                // 57
    "PRIVATE.58",                // 58
    "DESCRIPTOR.PLACE",          // 59
    "DESCRIPTOR.APPOINTMENT",    // 60
    "DESCRIPTOR.IDENTIFIER",     // 61
    "DESCRIPTOR.PURCHASE",       // 62
    "DESCRIPTOR.GET_DATA",       // 63
];

pub const fn get_rds_rt_plus_content_type_name(content_type: u8) -> &'static str {
    let idx = content_type as usize;

    if idx < RT_PLUS_CONTENT_TYPE_TABLE_SIZE {
        RT_PLUS_CONTENT_TYPE_NAMES[idx]
    } else {
        "UNKNOWN"
    }
}

/// Decodes RDS group 4A (Clock-Time and Date, IEC 62106) into local time
/// formatted as `"YYYY-MM-DD HH:MM:00"` using the station's local time offset.
pub fn decode_rds_clock_time(block_b: u16, block_c: u16, block_d: u16) -> Option<String> {
    let mjd = (((block_b as u32) & 0x03) << 15) | (((block_c as u32) >> 1) & 0x7FFF);
    let hour = (((block_c & 0x01) << 4) | ((block_d >> 12) & 0x0F)) as i32;
    let minute = ((block_d >> 6) & 0x3F) as i32;
    let negative_offset = ((block_d >> 5) & 0x01) != 0;
    let offset_half_hours = (block_d & 0x1F) as i32;

    // Accept MJD from 1970-01-01 (40587) through 2100-01-01 (88069), valid
    // clock fields, and UTC offsets within +-14:00 (28 half-hours).
    if !(40_587..=88_069).contains(&mjd) || hour > 23 || minute > 59 || offset_half_hours > 28 {
        return None;
    }

    let offset_sign = if negative_offset { -1 } else { 1 };
    let mut local_minutes = hour * 60 + minute + offset_sign * offset_half_hours * 30;
    let mut local_mjd = mjd as i64;

    if local_minutes < 0 {
        local_minutes += 1440;
        local_mjd -= 1;
    } else if local_minutes >= 1440 {
        local_minutes -= 1440;
        local_mjd += 1;
    }

    // Exact proleptic Gregorian calendar conversion from days since 1970-01-01.
    let z = (local_mjd - 40_587) + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u32;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let mut year = (yoe as i64) + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };

    if month <= 2 {
        year += 1;
    }

    let local_hour = local_minutes / 60;
    let local_minute = local_minutes % 60;

    Some(format!(
        "{year:04}-{month:02}-{day:02} {local_hour:02}:{local_minute:02}:00"
    ))
}

/// Stateful 2-segment assembler for RDS group 10A (PTYN, up to 8 EBU Latin chars).
#[derive(Clone, Debug)]
pub struct RdsPtynAssembler {
    ab_flag: Option<u8>,
    mask: u8,
    raw: [u8; 8],
    utf8: String,
}

impl Default for RdsPtynAssembler {
    fn default() -> Self {
        Self::new()
    }
}

impl RdsPtynAssembler {
    pub fn new() -> Self {
        Self {
            ab_flag: None,
            mask: 0,
            raw: [b' '; 8],
            utf8: String::new(),
        }
    }

    pub fn reset(&mut self) {
        self.ab_flag = None;
        self.mask = 0;
        self.raw.fill(b' ');
        self.utf8.clear();
    }

    /// Feeds one 10A group. Returns `Some(ptyn)` when both segments have arrived
    /// and the decoded UTF-8 string differs from the previously emitted value.
    pub fn feed(&mut self, block_b: u16, block_c: u16, block_d: u16) -> Option<String> {
        let ab = ((block_b >> 4) & 0x01) as u8;

        if self.ab_flag != Some(ab) {
            self.ab_flag = Some(ab);
            self.mask = 0;
            self.raw.fill(b' ');
        }

        let seg = (block_b & 0x01) as usize;
        let base = seg * 4;
        self.raw[base] = ((block_c >> 8) & 0xFF) as u8;
        self.raw[base + 1] = (block_c & 0xFF) as u8;
        self.raw[base + 2] = ((block_d >> 8) & 0xFF) as u8;
        self.raw[base + 3] = (block_d & 0xFF) as u8;
        self.mask |= 1u8 << seg;

        if self.mask != 0x03 {
            return None;
        }

        let end = self
            .raw
            .iter()
            .position(|&b| b == b'\r' || b == 0)
            .unwrap_or(self.raw.len());
        let mut trimmed = &self.raw[..end];

        while let Some(&b' ') = trimmed.last() {
            trimmed = &trimmed[..trimmed.len() - 1];
        }

        let decoded = convert_ebu_latin_to_utf8(trimmed, 31);
        self.mask = 0;

        if self.utf8 == decoded {
            return None;
        }

        self.utf8 = decoded.clone();
        Some(decoded)
    }
}
