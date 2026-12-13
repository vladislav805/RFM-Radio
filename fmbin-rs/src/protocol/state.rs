use std::collections::BTreeMap;

use crate::rds::parser::{RT_PLUS_CONTENT_TYPE_TABLE_SIZE, is_rt_plus_field};
use crate::rds::rt_plus::RtPlusFields;

pub const RADIO_JSON_MAX_AF_COUNT: usize = 50;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum MetricPatch {
    #[default]
    Absent,
    Clear,
    Value(i32),
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RadioStatePatch {
    pub frequency_khz: Option<i32>,
    pub ps: Option<String>,
    pub rt: Option<String>,
    pub pi: Option<String>,
    pub country: Option<String>,
    pub pty: Option<i32>,
    pub ptyn: Option<String>,
    pub ct: Option<String>,
    pub tp: Option<bool>,
    pub ta: Option<bool>,
    pub ms: Option<String>,
    pub af_khz: Option<Vec<i32>>,
    pub stereo: Option<bool>,
    pub rmssi: MetricPatch,
    pub sinr: MetricPatch,
    pub rt_plus: BTreeMap<u8, String>,
}

impl RadioStatePatch {
    pub fn empty() -> Self {
        Self::default()
    }

    pub fn station_metadata_reset() -> Self {
        let mut rt_plus = BTreeMap::new();

        for content_type in 1..(RT_PLUS_CONTENT_TYPE_TABLE_SIZE as u8) {
            if is_rt_plus_field(content_type) {
                rt_plus.insert(content_type, String::new());
            }
        }

        Self {
            ps: Some(String::new()),
            rt: Some(String::new()),
            pi: Some(String::new()),
            country: Some(String::new()),
            pty: Some(0),
            ptyn: Some(String::new()),
            ct: Some(String::new()),
            tp: Some(false),
            ta: Some(false),
            ms: Some(String::new()),
            af_khz: Some(Vec::new()),
            rt_plus,
            ..Self::default()
        }
    }

    pub fn apply_rt_plus_fields(&mut self, fields: &RtPlusFields) {
        for content_type in 1..(RT_PLUS_CONTENT_TYPE_TABLE_SIZE as u8) {
            if is_rt_plus_field(content_type) {
                self.rt_plus
                    .insert(content_type, fields.values[content_type as usize].clone());
            }
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RadioStateCache {
    pub frequency_khz: Option<i32>,
    pub ps: String,
    pub rt: String,
    pub pi: String,
    pub country: String,
    pub pty: Option<i32>,
    pub ptyn: String,
    pub ct: String,
    pub tp: bool,
    pub ta: bool,
    pub ms: String,
    pub af_khz: Option<Vec<i32>>,
    pub stereo: Option<bool>,
    pub rmssi: Option<i32>,
    pub sinr: Option<i32>,
    pub rt_plus: [String; RT_PLUS_CONTENT_TYPE_TABLE_SIZE],
}

impl Default for RadioStateCache {
    fn default() -> Self {
        Self {
            frequency_khz: None,
            ps: String::new(),
            rt: String::new(),
            pi: String::new(),
            country: String::new(),
            pty: None,
            ptyn: String::new(),
            ct: String::new(),
            tp: false,
            ta: false,
            ms: String::new(),
            af_khz: None,
            stereo: None,
            rmssi: None,
            sinr: None,
            rt_plus: std::array::from_fn(|_| String::new()),
        }
    }
}

impl RadioStateCache {
    pub fn apply(&mut self, patch: &RadioStatePatch) {
        if let Some(freq) = patch.frequency_khz {
            if self.frequency_khz != Some(freq) {
                self.rmssi = None;
                self.sinr = None;
            }

            self.frequency_khz = Some(freq);
        }

        if let Some(ref ps) = patch.ps {
            self.ps = ps.clone();
        }

        if let Some(ref rt) = patch.rt {
            self.rt = rt.clone();
        }

        if let Some(ref pi) = patch.pi {
            self.pi = pi.clone();
        }

        if let Some(ref country) = patch.country {
            self.country = country.clone();
        }

        if let Some(pty) = patch.pty {
            self.pty = Some(pty);
        }

        if let Some(ref ptyn) = patch.ptyn {
            self.ptyn = ptyn.clone();
        }

        if let Some(ref ct) = patch.ct {
            self.ct = ct.clone();
        }

        if let Some(tp) = patch.tp {
            self.tp = tp;
        }

        if let Some(ta) = patch.ta {
            self.ta = ta;
        }

        if let Some(ref ms) = patch.ms {
            self.ms = ms.clone();
        }

        if let Some(ref af) = patch.af_khz {
            let capped = &af[..af.len().min(RADIO_JSON_MAX_AF_COUNT)];
            self.af_khz = Some(capped.to_vec());
        }

        if let Some(stereo) = patch.stereo {
            self.stereo = Some(stereo);
        }

        match patch.rmssi {
            MetricPatch::Absent => {}
            MetricPatch::Clear => self.rmssi = None,
            MetricPatch::Value(v) => self.rmssi = Some(v),
        }

        match patch.sinr {
            MetricPatch::Absent => {}
            MetricPatch::Clear => self.sinr = None,
            MetricPatch::Value(v) => self.sinr = Some(v),
        }

        for (&content_type, value) in &patch.rt_plus {
            if is_rt_plus_field(content_type) {
                self.rt_plus[content_type as usize] = value.clone();
            }
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Response {
    pub ok: bool,
    pub data: String,
}

impl Response {
    pub fn ok(data: impl Into<String>) -> Self {
        Self {
            ok: true,
            data: data.into(),
        }
    }

    pub fn err(data: impl Into<String>) -> Self {
        Self {
            ok: false,
            data: data.into(),
        }
    }
}

pub trait EventSink: Send + Sync {
    fn send_radio_state_patch(&self, patch: &RadioStatePatch) -> bool;
    fn send_native_event(&self, event_type: &str) -> bool;
    fn send_search_progress(&self, count: usize) -> bool;
    fn send_search_done(&self, frequencies_khz: &[i32]) -> bool;
}

#[cfg(test)]
pub struct RecordingEventSink {
    cache: std::sync::Mutex<RadioStateCache>,
    lines: std::sync::Mutex<Vec<String>>,
}

#[cfg(test)]
impl RecordingEventSink {
    pub fn new() -> std::sync::Arc<Self> {
        std::sync::Arc::new(Self {
            cache: std::sync::Mutex::new(RadioStateCache::default()),
            lines: std::sync::Mutex::new(Vec::new()),
        })
    }

    pub fn take_lines(&self) -> Vec<String> {
        std::mem::take(&mut *self.lines.lock().unwrap())
    }

    pub fn lines(&self) -> Vec<String> {
        self.lines.lock().unwrap().clone()
    }
}

#[cfg(test)]
impl EventSink for RecordingEventSink {
    fn send_radio_state_patch(&self, patch: &RadioStatePatch) -> bool {
        let mut cache = self.cache.lock().unwrap();

        let Some(json) = crate::protocol::json::build_radio_state_patch_json(&cache, patch) else {
            return false;
        };

        cache.apply(patch);
        self.lines.lock().unwrap().push(json);
        true
    }

    fn send_native_event(&self, event_type: &str) -> bool {
        let Some(json) = crate::protocol::json::build_native_event_json(event_type) else {
            return false;
        };

        self.lines.lock().unwrap().push(json);
        true
    }

    fn send_search_progress(&self, count: usize) -> bool {
        let json = crate::protocol::json::build_search_progress_json(count);
        self.lines.lock().unwrap().push(json);
        true
    }

    fn send_search_done(&self, frequencies_khz: &[i32]) -> bool {
        let json = crate::protocol::json::build_search_done_json(frequencies_khz);
        self.lines.lock().unwrap().push(json);
        true
    }
}
