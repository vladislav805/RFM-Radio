#include "hal_helium_backend.h"

#include <cstring>

#include "../../hex_dump.h"

namespace {

constexpr Logger kHeliumCallbackLog{"helium"};
constexpr size_t kHeliumRdsGroupCounterCount = 9;

}  // namespace

const fm_hal_callbacks_t HalHeliumBackend::kCallbacks = {
    sizeof(fm_hal_callbacks_t),
    HalHeliumBackend::enabled_cb,
    HalHeliumBackend::tune_cb,
    HalHeliumBackend::seek_complete_cb,
    HalHeliumBackend::scan_next_cb,
    HalHeliumBackend::search_list_cb,
    HalHeliumBackend::stereo_status_cb,
    HalHeliumBackend::rds_avail_status_cb,
    HalHeliumBackend::af_update_cb,
    HalHeliumBackend::rt_update_cb,
    HalHeliumBackend::ps_update_cb,
    HalHeliumBackend::oda_update_cb,
    HalHeliumBackend::rt_plus_update_cb,
    HalHeliumBackend::ert_update_cb,
    HalHeliumBackend::disabled_cb,
    HalHeliumBackend::rds_grp_cntrs_rsp_cb,
    HalHeliumBackend::rds_grp_cntrs_ext_rsp_cb,
    HalHeliumBackend::fm_peek_rsp_cb,
    HalHeliumBackend::fm_ssbi_peek_rsp_cb,
    HalHeliumBackend::fm_agc_gain_rsp_cb,
    HalHeliumBackend::fm_ch_det_th_rsp_cb,
    HalHeliumBackend::ext_country_code_cb,
    HalHeliumBackend::thread_evt_cb,
    HalHeliumBackend::fm_get_sig_thres_cb,
    HalHeliumBackend::fm_get_ch_det_thr_cb,
    HalHeliumBackend::fm_def_data_read_cb,
    HalHeliumBackend::fm_get_blend_cb,
    HalHeliumBackend::fm_set_ch_det_thr_cb,
    HalHeliumBackend::fm_def_data_write_cb,
    HalHeliumBackend::fm_set_blend_cb,
    HalHeliumBackend::fm_get_station_param_cb,
    HalHeliumBackend::fm_get_station_debug_param_cb,
    HalHeliumBackend::enable_slimbus_cb,
    HalHeliumBackend::enable_softmute_cb,
};

void HalHeliumBackend::log_length_prefixed_payload(
        const char *scope,
        const char *name,
        const char *payload,
        int extra_len
) {
    if (payload == nullptr) {
        kHeliumCallbackLog(scope, "%s got null", name);
        return;
    }

    const int len = static_cast<unsigned char>(payload[0]) + extra_len;
    char dump[3 * 32 + 1];
    format_hex_dump(payload, len, dump, sizeof(dump));
    kHeliumCallbackLog(scope, "%s len=%d data=%s%s", name, len, dump, len > 32 ? " ..." : "");
}

void HalHeliumBackend::enabled_cb() {
    if (HalHeliumBackend *self = active_instance_) {
        self->on_enabled();
    }
}

void HalHeliumBackend::disabled_cb() {
    if (HalHeliumBackend *self = active_instance_) {
        self->on_disabled();
    }
}

void HalHeliumBackend::tune_cb(int freq) {
    if (HalHeliumBackend *self = active_instance_) {
        self->on_tune(freq);
    }
}

void HalHeliumBackend::seek_complete_cb(int freq) {
    if (HalHeliumBackend *self = active_instance_) {
        self->on_seek_complete(freq);
    }
}

void HalHeliumBackend::scan_next_cb() {
    if (HalHeliumBackend *self = active_instance_) {
        self->on_scan_next();
    }
}

void HalHeliumBackend::search_list_cb(uint16_t *raw) {
    if (HalHeliumBackend *self = active_instance_) {
        self->on_search_list(raw);
    }
}

void HalHeliumBackend::stereo_status_cb(bool stereo) {
    if (HalHeliumBackend *self = active_instance_) {
        self->on_stereo_status(stereo);
    }
}

void HalHeliumBackend::rds_avail_status_cb(bool rds_available) {
    if (HalHeliumBackend *self = active_instance_) {
        self->on_rds_avail_status(rds_available);
    }
}

void HalHeliumBackend::af_update_cb(uint16_t *raw) {
    if (HalHeliumBackend *self = active_instance_) {
        self->on_af_update(raw);
    }
}

void HalHeliumBackend::rt_update_cb(char *rt) {
    if (HalHeliumBackend *self = active_instance_) {
        self->on_rt_update(rt);
    }
}

void HalHeliumBackend::ps_update_cb(char *ps) {
    if (HalHeliumBackend *self = active_instance_) {
        self->on_ps_update(ps);
    }
}

void HalHeliumBackend::oda_update_cb() {
    if (HalHeliumBackend *self = active_instance_) {
        self->on_oda_update();
    }
}

void HalHeliumBackend::rt_plus_update_cb(char *payload) {
    if (HalHeliumBackend *self = active_instance_) {
        self->on_rt_plus_update(payload);
    }
}

void HalHeliumBackend::ert_update_cb(char *payload) {
    if (HalHeliumBackend *self = active_instance_) {
        self->on_ert_update(payload);
    }
}

void HalHeliumBackend::rds_grp_cntrs_rsp_cb(char *payload) {
    if (payload == nullptr) {
        kHeliumCallbackLog("rds", "rds_grp_cntrs_rsp_cb got null");
        return;
    }

    int counters[kHeliumRdsGroupCounterCount] = {};
    std::memcpy(counters, payload, sizeof(counters));
    kHeliumCallbackLog(
            "rds",
            "rds_grp_cntrs_rsp_cb values=%d,%d,%d,%d,%d,%d,%d,%d,%d",
            counters[0],
            counters[1],
            counters[2],
            counters[3],
            counters[4],
            counters[5],
            counters[6],
            counters[7],
            counters[8]
    );
}

void HalHeliumBackend::rds_grp_cntrs_ext_rsp_cb(char *payload) {
    kHeliumCallbackLog(
            "rds",
            "rds_grp_cntrs_ext_rsp_cb ignored payload=%s",
            payload != nullptr ? "present" : "null"
    );
}

void HalHeliumBackend::fm_peek_rsp_cb(char *payload) {
    log_length_prefixed_payload("vendor", "fm_peek_rsp_cb", payload);
}

void HalHeliumBackend::fm_ssbi_peek_rsp_cb(char *payload) {
    log_length_prefixed_payload("vendor", "fm_ssbi_peek_rsp_cb", payload);
}

void HalHeliumBackend::fm_agc_gain_rsp_cb(char *payload) {
    log_length_prefixed_payload("vendor", "fm_agc_gain_rsp_cb", payload);
}

void HalHeliumBackend::fm_ch_det_th_rsp_cb(char *payload) {
    log_length_prefixed_payload("vendor", "fm_ch_det_th_rsp_cb", payload);
}

void HalHeliumBackend::ext_country_code_cb(char *payload) {
    if (HalHeliumBackend *self = active_instance_) {
        self->on_ext_country_code(payload);
    }
}

void HalHeliumBackend::thread_evt_cb(unsigned int evt) {
    kHeliumCallbackLog("event", "thread event=%u", evt);
}

void HalHeliumBackend::fm_get_sig_thres_cb(int value, int status) {
    kHeliumCallbackLog("vendor", "fm_get_sig_thres_cb value=%d status=%d", value, status);
}

void HalHeliumBackend::fm_get_ch_det_thr_cb(int value, int status) {
    kHeliumCallbackLog("vendor", "fm_get_ch_det_thr_cb value=%d status=%d", value, status);
}

void HalHeliumBackend::fm_def_data_read_cb(int value, int status) {
    kHeliumCallbackLog("vendor", "fm_def_data_read_cb value=%d status=%d", value, status);
}

void HalHeliumBackend::fm_get_blend_cb(int value, int status) {
    kHeliumCallbackLog("vendor", "fm_get_blend_cb value=%d status=%d", value, status);
}

void HalHeliumBackend::fm_set_ch_det_thr_cb(int status) {
    kHeliumCallbackLog("vendor", "fm_set_ch_det_thr_cb status=%d", status);
}

void HalHeliumBackend::fm_def_data_write_cb(int status) {
    kHeliumCallbackLog("vendor", "fm_def_data_write_cb status=%d", status);
}

void HalHeliumBackend::fm_set_blend_cb(int status) {
    kHeliumCallbackLog("vendor", "fm_set_blend_cb status=%d", status);
}

void HalHeliumBackend::fm_get_station_param_cb(int value, int status) {
    if (HalHeliumBackend *self = active_instance_) {
        self->on_station_param(value, status);
    }
}

void HalHeliumBackend::fm_get_station_debug_param_cb(int value, int status) {
    kHeliumCallbackLog("vendor", "fm_get_station_debug_param_cb value=%d status=%d", value, status);
}

void HalHeliumBackend::enable_slimbus_cb(int status) {
    if (HalHeliumBackend *self = active_instance_) {
        self->on_enable_slimbus(status);
    }
}

void HalHeliumBackend::enable_softmute_cb(int status) {
    kHeliumCallbackLog("audio", "soft_mute status=%d", status);
}
