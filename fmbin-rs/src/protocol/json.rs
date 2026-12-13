use serde::Serialize;
use serde_json::{Map, Value};

use crate::protocol::state::{
    MetricPatch, RADIO_JSON_MAX_AF_COUNT, RadioStateCache, RadioStatePatch, Response,
};
use crate::rds::parser::{get_rds_rt_plus_content_type_name, is_rt_plus_field};

#[derive(Serialize)]
struct NativeEventMsg<'a> {
    #[serde(rename = "type")]
    event_type: &'a str,
}

#[derive(Serialize)]
struct ReadyMsg<'a> {
    #[serde(rename = "type")]
    event_type: &'static str,
    pid: i32,
    #[serde(skip_serializing_if = "Option::is_none")]
    backend: Option<&'a str>,
}

#[derive(Serialize)]
struct ResponseMsg<'a> {
    #[serde(rename = "type")]
    event_type: &'static str,
    id: u64,
    ok: bool,
    data: &'a str,
}

#[derive(Serialize)]
struct SearchProgressMsg {
    #[serde(rename = "type")]
    event_type: &'static str,
    count: usize,
}

#[derive(Serialize)]
struct SearchDoneMsg<'a> {
    #[serde(rename = "type")]
    event_type: &'static str,
    stations: &'a [i32],
}

pub fn build_native_event_json(event_type: &str) -> Option<String> {
    if event_type.is_empty() {
        return None;
    }

    serde_json::to_string(&NativeEventMsg { event_type }).ok()
}

pub fn build_ready_json(pid: i32, backend: Option<&str>) -> String {
    let backend = backend.filter(|s| !s.is_empty());
    serde_json::to_string(&ReadyMsg {
        event_type: "ready",
        pid,
        backend,
    })
    .expect("ReadyMsg serialization cannot fail")
}

pub fn build_response_json(id: u64, response: &Response) -> String {
    serde_json::to_string(&ResponseMsg {
        event_type: "response",
        id,
        ok: response.ok,
        data: &response.data,
    })
    .expect("ResponseMsg serialization cannot fail")
}

pub fn build_search_progress_json(count: usize) -> String {
    serde_json::to_string(&SearchProgressMsg {
        event_type: "search_progress",
        count,
    })
    .expect("SearchProgressMsg serialization cannot fail")
}

pub fn build_search_done_json(frequencies_khz: &[i32]) -> String {
    serde_json::to_string(&SearchDoneMsg {
        event_type: "search_done",
        stations: frequencies_khz,
    })
    .expect("SearchDoneMsg serialization cannot fail")
}

#[derive(Serialize)]
struct RdsPatchMsg<'a> {
    #[serde(skip_serializing_if = "Option::is_none")]
    ps: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    rt: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pi: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    country: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pty: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    ptyn: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    ct: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    tp: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    ta: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    ms: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    rt_plus: Option<Map<String, Value>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    af: Option<&'a [i32]>,
}

impl RdsPatchMsg<'_> {
    fn is_empty(&self) -> bool {
        self.ps.is_none()
            && self.rt.is_none()
            && self.pi.is_none()
            && self.country.is_none()
            && self.pty.is_none()
            && self.ptyn.is_none()
            && self.ct.is_none()
            && self.tp.is_none()
            && self.ta.is_none()
            && self.ms.is_none()
            && self.rt_plus.is_none()
            && self.af.is_none()
    }
}

#[derive(Serialize)]
struct StatePatchMsg<'a> {
    #[serde(rename = "type")]
    event_type: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    frequency: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    stereo: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    rmssi: Option<Option<i32>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    sinr: Option<Option<i32>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    rds: Option<RdsPatchMsg<'a>>,
}

fn diff_metric(patch: MetricPatch, cached: Option<i32>) -> Option<Option<i32>> {
    match patch {
        MetricPatch::Absent => None,
        MetricPatch::Clear => cached.map(|_| None),
        MetricPatch::Value(v) => (cached != Some(v)).then_some(Some(v)),
    }
}

/// Builds a deduplicated JSON `"state"` patch relative to `cache`, or returns `None` if nothing changed.
pub fn build_radio_state_patch_json(
    cache: &RadioStateCache,
    patch: &RadioStatePatch,
) -> Option<String> {
    let frequency = patch
        .frequency_khz
        .filter(|&f| cache.frequency_khz != Some(f));
    let stereo = patch.stereo.filter(|&s| cache.stereo != Some(s));
    let rmssi = diff_metric(patch.rmssi, cache.rmssi);
    let sinr = diff_metric(patch.sinr, cache.sinr);

    let ps = patch.ps.as_deref().filter(|&v| cache.ps.as_str() != v);
    let rt = patch.rt.as_deref().filter(|&v| cache.rt.as_str() != v);
    let pi = patch.pi.as_deref().filter(|&v| cache.pi.as_str() != v);
    let country = patch
        .country
        .as_deref()
        .filter(|&v| cache.country.as_str() != v);
    let pty = patch.pty.filter(|&v| cache.pty != Some(v));
    let ptyn = patch.ptyn.as_deref().filter(|&v| cache.ptyn.as_str() != v);
    let ct = patch.ct.as_deref().filter(|&v| cache.ct.as_str() != v);
    let tp = patch.tp.filter(|&v| cache.tp != v);
    let ta = patch.ta.filter(|&v| cache.ta != v);
    let ms = patch.ms.as_deref().filter(|&v| cache.ms.as_str() != v);

    let mut rt_plus_map = Map::new();

    for (&content_type, value) in &patch.rt_plus {
        if is_rt_plus_field(content_type) && cache.rt_plus[content_type as usize] != *value {
            rt_plus_map.insert(
                get_rds_rt_plus_content_type_name(content_type).to_owned(),
                Value::String(value.clone()),
            );
        }
    }

    let rt_plus = (!rt_plus_map.is_empty()).then_some(rt_plus_map);

    let af = patch.af_khz.as_deref().and_then(|slice| {
        let capped = &slice[..slice.len().min(RADIO_JSON_MAX_AF_COUNT)];
        let same = cache.af_khz.as_deref() == Some(capped);
        (!same).then_some(capped)
    });

    let rds_msg = RdsPatchMsg {
        ps,
        rt,
        pi,
        country,
        pty,
        ptyn,
        ct,
        tp,
        ta,
        ms,
        rt_plus,
        af,
    };
    let rds = (!rds_msg.is_empty()).then_some(rds_msg);

    let unchanged = frequency.is_none()
        && stereo.is_none()
        && rmssi.is_none()
        && sinr.is_none()
        && rds.is_none();

    if unchanged {
        return None;
    }

    serde_json::to_string(&StatePatchMsg {
        event_type: "state",
        frequency,
        stereo,
        rmssi,
        sinr,
        rds,
    })
    .ok()
}
