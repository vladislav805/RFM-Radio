#include "ctl_json.h"
#include "rds_parser.h"

#include <stdio.h>
#include <string.h>

namespace {

std::string json_escape(const char *value) {
    std::string out = "\"";
    if (value == nullptr) {
        out += "\"";
        return out;
    }

    for (const unsigned char *it = reinterpret_cast<const unsigned char *>(value); *it != '\0'; ++it) {
        switch (*it) {
            case '\\':
                out += "\\\\";
                break;
            case '"':
                out += "\\\"";
                break;
            case '\b':
                out += "\\b";
                break;
            case '\f':
                out += "\\f";
                break;
            case '\n':
                out += "\\n";
                break;
            case '\r':
                out += "\\r";
                break;
            case '\t':
                out += "\\t";
                break;
            default:
                if (*it < 0x20) {
                    char escaped[8];
                    snprintf(escaped, sizeof(escaped), "\\u%04x", *it);
                    out += escaped;
                } else {
                    out += static_cast<char>(*it);
                }
                break;
        }
    }

    out += "\"";
    return out;
}

std::string json_escape(const std::string &value) {
    return json_escape(value.c_str());
}

void append_field(std::string &json, bool &first, const char *name, const std::string &value) {
    if (!first) {
        json += ',';
    }
    first = false;
    json += json_escape(name);
    json += ':';
    json += value;
}

bool append_metric_patch(
        std::string &json,
        bool &first_top,
        const char *key,
        int patch_value,
        int cache_value
) {
    if (patch_value == RADIO_PATCH_ABSENT_METRIC || patch_value == cache_value) {
        return false;
    }

    if (patch_value == RADIO_PATCH_CLEAR_METRIC) {
        if (cache_value == RADIO_PATCH_ABSENT_METRIC) {
            return false;
        }
        append_field(json, first_top, key, "null");
        return true;
    }

    append_field(json, first_top, key, std::to_string(patch_value));
    return true;
}

bool af_equals_cache(const RadioStateJsonCache &cache, const int *af_khz, int af_count) {
    if (af_count != cache.af_count) {
        return false;
    }
    if (af_count <= 0) {
        return true;
    }
    if (af_khz == nullptr) {
        return false;
    }
    return memcmp(af_khz, cache.af_khz, static_cast<size_t>(af_count) * sizeof(af_khz[0])) == 0;
}

} // namespace

std::string build_native_event_json(const char *type) {
    if (type == nullptr || type[0] == '\0') {
        return "";
    }
    return "{\"type\":" + json_escape(type) + "}";
}

std::string build_ready_json(int pid, const char *backend) {
    std::string json = "{\"type\":\"ready\",\"pid\":" + std::to_string(pid);
    if (backend != nullptr && backend[0] != '\0') {
        json += ",\"backend\":";
        json += json_escape(backend);
    }
    json += "}";
    return json;
}

std::string build_response_json(uint64_t id, const response_t &response) {
    return "{\"type\":\"response\",\"id\":" + std::to_string(id) +
            ",\"ok\":" + (response.code == 0 ? "true" : "false") +
            ",\"data\":" + json_escape(response.data) + "}";
}

bool build_search_progress_json(int count, std::string *json) {
    if (json == nullptr || count < 0) {
        return false;
    }

    *json = "{\"type\":\"search_progress\",\"count\":" + std::to_string(count) + "}";
    return true;
}

bool build_search_done_json(const int *frequencies_khz, int count, std::string *json) {
    if (json == nullptr || count < 0 || (count > 0 && frequencies_khz == nullptr)) {
        return false;
    }

    *json = "{\"type\":\"search_done\",\"stations\":[";
    for (int i = 0; i < count; ++i) {
        if (i > 0) {
            *json += ',';
        }
        *json += std::to_string(frequencies_khz[i]);
    }
    *json += "]}";
    return true;
}

bool build_radio_state_patch_json(
        const RadioStateJsonCache &cache,
        const radio_state_patch_t *patch,
        std::string *json
) {
    if (patch == nullptr || json == nullptr) {
        return false;
    }

    *json = "{\"type\":\"state\"";
    std::string rds;
    bool first_top = false;
    bool first_rds = true;
    bool changed = false;

    if (patch->frequency_khz != RADIO_PATCH_ABSENT_INT && patch->frequency_khz != cache.frequency_khz) {
        append_field(*json, first_top, "frequency", std::to_string(patch->frequency_khz));
        changed = true;
    }

    if (patch->stereo != RADIO_PATCH_ABSENT_INT && patch->stereo != cache.stereo) {
        append_field(*json, first_top, "stereo", patch->stereo == 1 ? "true" : "false");
        changed = true;
    }

    if (append_metric_patch(*json, first_top, "rmssi", patch->rmssi, cache.rmssi)) {
        changed = true;
    }

    if (append_metric_patch(*json, first_top, "sinr", patch->sinr, cache.sinr)) {
        changed = true;
    }

    if (patch->ps != nullptr && cache.ps != patch->ps) {
        append_field(rds, first_rds, "ps", json_escape(patch->ps));
    }

    if (patch->rt != nullptr && cache.rt != patch->rt) {
        append_field(rds, first_rds, "rt", json_escape(patch->rt));
    }

    if (patch->pi != nullptr && cache.pi != patch->pi) {
        append_field(rds, first_rds, "pi", json_escape(patch->pi));
    }

    if (patch->country != nullptr && cache.country != patch->country) {
        append_field(rds, first_rds, "country", json_escape(patch->country));
    }

    if (patch->pty != RADIO_PATCH_ABSENT_INT && patch->pty != cache.pty) {
        append_field(rds, first_rds, "pty", std::to_string(patch->pty));
    }

    if (patch->ptyn != nullptr && cache.ptyn != patch->ptyn) {
        append_field(rds, first_rds, "ptyn", json_escape(patch->ptyn));
    }

    if (patch->ct != nullptr && cache.ct != patch->ct) {
        append_field(rds, first_rds, "ct", json_escape(patch->ct));
    }

    if (patch->tp != RADIO_PATCH_ABSENT_INT && patch->tp != cache.tp) {
        append_field(rds, first_rds, "tp", patch->tp == 1 ? "true" : "false");
    }

    if (patch->ta != RADIO_PATCH_ABSENT_INT && patch->ta != cache.ta) {
        append_field(rds, first_rds, "ta", patch->ta == 1 ? "true" : "false");
    }

    if (patch->ms != nullptr && cache.ms != patch->ms) {
        append_field(rds, first_rds, "ms", json_escape(patch->ms));
    }

    std::string rt_plus;
    bool first_rt_plus = true;
    for (int type = 1; type < kRdsRtpContentTypeTableSize; ++type) {
        const char *value = patch->rt_plus[type];

        if (value && is_rt_plus_field(type) && cache.rt_plus[type] != value) {
            append_field(
                    rt_plus,
                    first_rt_plus,
                    get_rds_rt_plus_content_type_name(type),
                    json_escape(value)
            );
        }
    }
    if (!rt_plus.empty()) {
        append_field(rds, first_rds, "rt_plus", "{" + rt_plus + "}");
    }

    if (patch->af_count != RADIO_PATCH_ABSENT_INT && patch->af_count < 0) {
        return false;
    }

    if (patch->af_count > 0 && patch->af_khz == nullptr) {
        return false;
    }

    if (patch->af_count != RADIO_PATCH_ABSENT_INT && !af_equals_cache(cache, patch->af_khz, patch->af_count)) {
        const int count = patch->af_count > kRadioJsonMaxAfCount ? kRadioJsonMaxAfCount : patch->af_count;
        std::string af = "[";
        for (int i = 0; i < count; ++i) {
            if (i > 0) {
                af += ',';
            }
            af += std::to_string(patch->af_khz[i]);
        }
        af += ']';
        append_field(rds, first_rds, "af", af);
    }

    if (!rds.empty()) {
        append_field(*json, first_top, "rds", "{" + rds + "}");
        changed = true;
    }

    *json += '}';

    if (!changed) {
        json->clear();
        return false;
    }

    return true;
}

void apply_radio_state_patch(RadioStateJsonCache *cache, const radio_state_patch_t *patch) {
    if (cache == nullptr || patch == nullptr) {
        return;
    }

    if (patch->frequency_khz != RADIO_PATCH_ABSENT_INT) {
        if (patch->frequency_khz != cache->frequency_khz) {
            cache->rmssi = RADIO_PATCH_ABSENT_METRIC;
            cache->sinr = RADIO_PATCH_ABSENT_METRIC;
        }
        cache->frequency_khz = patch->frequency_khz;
    }

    if (patch->ps != nullptr) {
        cache->ps = patch->ps;
    }

    if (patch->rt != nullptr) {
        cache->rt = patch->rt;
    }

    if (patch->pi != nullptr) {
        cache->pi = patch->pi;
    }

    if (patch->country != nullptr) {
        cache->country = patch->country;
    }

    if (patch->pty != RADIO_PATCH_ABSENT_INT) {
        cache->pty = patch->pty;
    }
    if (patch->ptyn != nullptr) {
        cache->ptyn = patch->ptyn;
    }
    if (patch->ct != nullptr) {
        cache->ct = patch->ct;
    }
    if (patch->tp != RADIO_PATCH_ABSENT_INT) {
        cache->tp = patch->tp;
    }
    if (patch->ta != RADIO_PATCH_ABSENT_INT) {
        cache->ta = patch->ta;
    }
    if (patch->ms != nullptr) {
        cache->ms = patch->ms;
    }

    if (patch->af_count != RADIO_PATCH_ABSENT_INT) {
        const int count = patch->af_count > kRadioJsonMaxAfCount ? kRadioJsonMaxAfCount : patch->af_count;
        cache->af_count = count;
        if (count > 0 && patch->af_khz != nullptr) {
            memcpy(cache->af_khz, patch->af_khz, static_cast<size_t>(count) * sizeof(cache->af_khz[0]));
        }
    }

    if (patch->stereo != RADIO_PATCH_ABSENT_INT) {
        cache->stereo = patch->stereo;
    }

    if (patch->rmssi != RADIO_PATCH_ABSENT_METRIC) {
        cache->rmssi = patch->rmssi == RADIO_PATCH_CLEAR_METRIC
                ? RADIO_PATCH_ABSENT_METRIC
                : patch->rmssi;
    }

    if (patch->sinr != RADIO_PATCH_ABSENT_METRIC) {
        cache->sinr = patch->sinr == RADIO_PATCH_CLEAR_METRIC
                ? RADIO_PATCH_ABSENT_METRIC
                : patch->sinr;
    }

    for (int type = 1; type < kRdsRtpContentTypeTableSize; ++type) {
        if (patch->rt_plus[type] && is_rt_plus_field(type)) {
            cache->rt_plus[type] = patch->rt_plus[type];
        }
    }
}
