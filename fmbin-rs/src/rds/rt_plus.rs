use std::collections::BTreeMap;

use crate::log::Logger;
use crate::log_msg;
use crate::rds::ebu_latin::convert_ebu_latin_to_utf8;
use crate::rds::parser;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RtPlusFields {
    pub values: [String; parser::RT_PLUS_CONTENT_TYPE_TABLE_SIZE],
}

impl Default for RtPlusFields {
    fn default() -> Self {
        Self {
            values: std::array::from_fn(|_| String::new()),
        }
    }
}

impl RtPlusFields {
    pub fn get(&self, content_type: u8) -> &str {
        self.values
            .get(content_type as usize)
            .map(String::as_str)
            .unwrap_or("")
    }

    pub fn clear_item_fields(&mut self) {
        for slot in &mut self.values[1..=(parser::RT_PLUS_LAST_ITEM_TYPE as usize)] {
            slot.clear();
        }
    }
}

/// Decodes each pair of RT+ tags against raw RadioText and keeps values by six-bit
/// content type until a reset or update.
pub struct RtPlusContext {
    log: Logger,
    raw_text: Vec<u8>,
    /// Offsets received before their RadioText, including a toggle preceding the next text.
    pending_tags: BTreeMap<u8, parser::RdsRtPlusTag>,
    /// Qualcomm delivers item offsets and updated RT in independent callbacks.
    vendor_item_tags: Vec<parser::RdsRtPlusTag>,
    item_toggle: Option<bool>,
    decoded_item_from_text: bool,
    waiting_for_item_text: bool,
    fields: RtPlusFields,
}

impl RtPlusContext {
    pub fn new(log: Logger) -> Self {
        Self {
            log,
            raw_text: Vec::new(),
            pending_tags: BTreeMap::new(),
            vendor_item_tags: Vec::new(),
            item_toggle: None,
            decoded_item_from_text: false,
            waiting_for_item_text: false,
            fields: RtPlusFields::default(),
        }
    }

    pub fn reset(&mut self) {
        self.raw_text.clear();
        self.clear_tags();
    }

    pub fn clear_tags(&mut self) {
        self.pending_tags.clear();
        self.vendor_item_tags.clear();
        self.item_toggle = None;
        self.decoded_item_from_text = false;
        self.waiting_for_item_text = false;
        self.fields = RtPlusFields::default();
    }

    pub fn fields(&self) -> &RtPlusFields {
        &self.fields
    }

    pub fn set_text_payload(&mut self, text: &parser::RdsTextPayload) -> bool {
        self.set_text(&text.raw_text)
    }

    pub fn set_text(&mut self, raw_text: &[u8]) -> bool {
        let clamped = &raw_text[..raw_text.len().min(parser::MAX_RAW_TEXT_LEN)];

        if self.raw_text.as_slice() == clamped {
            return false;
        }

        let updating_vendor_text = self.item_toggle.is_none() && !self.raw_text.is_empty();

        if self.item_toggle.is_none() {
            self.fields.clear_item_fields();
        }

        self.raw_text.clear();
        self.raw_text.extend_from_slice(clamped);
        self.decoded_item_from_text = false;
        self.waiting_for_item_text = false;

        if !self.raw_text.is_empty() {
            // Qualcomm can send a new RT while retaining the same item offsets.
            if updating_vendor_text {
                let tags = self.vendor_item_tags.clone();

                for tag in tags {
                    self.decode_tag(tag);
                }
            }

            let pending = std::mem::take(&mut self.pending_tags);

            for (_, tag) in pending {
                self.decode_tag(tag);
            }
        }

        true
    }

    pub fn set_tags(&mut self, payload: &parser::RdsRtPlusPayload, has_item_flags: bool) {
        if has_item_flags {
            let changed_item = self.item_toggle.is_some_and(|prev| prev != payload.toggle);

            if changed_item || !payload.running {
                self.fields.clear_item_fields();
                self.pending_tags
                    .retain(|&ct, _| ct > parser::RT_PLUS_LAST_ITEM_TYPE);
                self.waiting_for_item_text = self.decoded_item_from_text;
            }

            self.item_toggle = Some(payload.toggle);
        }

        let mut has_tag = false;
        self.vendor_item_tags.clear();

        for &tag in payload.tags.iter().take(2) {
            has_tag |= tag.content_type != parser::RT_PLUS_CONTENT_TYPE_UNUSED;

            if !parser::is_rt_plus_field(tag.content_type) || tag.length == 0 {
                continue;
            }

            let is_item = tag.content_type <= parser::RT_PLUS_LAST_ITEM_TYPE;

            // A replacement range may refer to a longer prefix still in flight.
            // Do not display a value decoded from the previous range meanwhile.
            if !has_item_flags && is_item {
                if tag.start.saturating_add(tag.length) > self.raw_text.len() {
                    self.fields.values[tag.content_type as usize].clear();
                }

                self.vendor_item_tags.push(tag);
            }

            if has_item_flags && is_item && !payload.running {
                continue;
            }

            if self.raw_text.is_empty() || (is_item && self.waiting_for_item_text) {
                self.pending_tags.insert(tag.content_type, tag);
            } else {
                self.decode_tag(tag);
            }
        }

        if !has_item_flags && !has_tag {
            self.fields.clear_item_fields();
            self.pending_tags.clear();
        }
    }

    fn decode_tag(&mut self, tag: parser::RdsRtPlusTag) {
        let Some(slice) = self
            .raw_text
            .get(tag.start..)
            .and_then(|rest| rest.get(..tag.length))
        else {
            log_msg!(
                self.log,
                "rds",
                "rt+ slice out of range ct={} start={} len={} rt_len={}",
                tag.content_type,
                tag.start,
                tag.length,
                self.raw_text.len()
            );
            return;
        };

        let text = convert_ebu_latin_to_utf8(slice, parser::MAX_OUTPUT_TEXT_LEN);
        let value = &mut self.fields.values[tag.content_type as usize];

        if text.bytes().all(|b| b == b' ') {
            value.clear();
        } else {
            *value = text.clone();
        }

        if tag.content_type <= parser::RT_PLUS_LAST_ITEM_TYPE {
            self.decoded_item_from_text = true;
        }

        log_msg!(
            self.log,
            "rds",
            "rt+ slice {}=`{}`",
            parser::get_rds_rt_plus_content_type_name(tag.content_type),
            text
        );
    }
}
