#include "hci_qcom_backend.h"

#include <algorithm>
#include <chrono>
#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <dlfcn.h>

#include "../../ctl_server.h"
#include "../../frequency_format.h"
#include "../../hex_dump.h"
#include "../../rds_parser.h"
#include "../../region_profile.h"
#include "../../rmssi.h"
#include "../qcom_rds_log.h"

namespace {

constexpr Logger kHciLog{"hci"};
constexpr int kCmdTimeoutMs = 2000;
constexpr int kEnableTimeoutMs = 3000;
constexpr int kShutdownTimeoutMs = 2000;
constexpr int kCloseTimeoutMs = 500;
constexpr uint64_t kMetricTimeoutMs = 5000;

constexpr const char *kFmHciLoadPaths[] = {
        "/system_ext/lib64/libfm-hci.so",
        "/vendor/lib64/libfm-hci.so",
        "/system/vendor/lib64/libfm-hci.so",
        "/odm/lib64/libfm-hci.so",
        "/system/lib64/libfm-hci.so",
        "/system_ext/lib/libfm-hci.so",
        "/vendor/lib/libfm-hci.so",
        "/system/vendor/lib/libfm-hci.so",
        "/odm/lib/libfm-hci.so",
        "/system/lib/libfm-hci.so",
        "libfm-hci.so",
};

char map_spacing_to_hci(int spacing_khz) {
    switch (spacing_khz) {
        case 50:
            return kHciSpacing50Khz;
        case 200:
            return kHciSpacing200Khz;
        case 100:
        default:
            return kHciSpacing100Khz;
    }
}

}  // namespace

HciQcomBackend *HciQcomBackend::active_instance_ = nullptr;

fm_hci_callbacks_t HciQcomBackend::kHciCallbacks = {
        .process_event = &HciQcomBackend::hci_event_cb,
        .fm_hci_close_done = &HciQcomBackend::hci_close_done_cb,
};

HciQcomBackend::HciQcomBackend() : Backend(kHciLog), rt_plus_(kHciLog) {
    active_instance_ = this;
}

HciQcomBackend::~HciQcomBackend() {
    if (active_instance_ == this) {
        active_instance_ = nullptr;
    }
}

int HciQcomBackend::hci_event_cb(unsigned char *buf) {
    if (active_instance_ != nullptr && buf != nullptr) {
        active_instance_->handle_hci_event(buf);
    }
    return 0;
}

int HciQcomBackend::hci_close_done_cb(void) {
    if (active_instance_ != nullptr) {
        active_instance_->handle_close_done();
    }
    return 0;
}

void HciQcomBackend::set_error_locked(const char *message) {
    const char *safe_message = message ? message : "unknown error";
    log("error", "%s", safe_message);
    last_error_ = safe_message;
}

void HciQcomBackend::clear_error_locked() {
    last_error_.clear();
}

bool HciQcomBackend::set_status(bool ok) {
    if (ok) {
        std::lock_guard<std::mutex> lock(state_lock_);
        clear_error_locked();
        return true;
    }
    return false;
}

void HciQcomBackend::apply_region_profile_locked(StartupRegion region) {
    const RegionProfile &profile = get_region_profile(region);
    region_ = region;
    lower_band_khz_ = static_cast<int>(profile.lower_frequency_khz);
    upper_band_khz_ = static_cast<int>(profile.upper_frequency_khz);
    emphasis_ = profile.emphasis;
    rds_standard_ = profile.rds_standard;
}

void HciQcomBackend::reset_scan_locked() {
    scan_active_ = false;
    last_scan_frequency_khz_ = 0;
    scan_result_.reset();
}

void HciQcomBackend::reset_rds_locked() {
    rt_plus_.reset();
    ptyn_assembler_.reset();
    last_ct_[0] = '\0';
    last_rt_plus_valid_ = false;
    last_ecc_valid_ = false;
    last_tp_ = -1;
    last_ta_ = -1;
    last_ms_ = -1;
}

bool HciQcomBackend::is_rds_event_active_locked() const {
    return enabled_ && !scan_active_ && !seek_active_ && !tune_pending_;
}

bool HciQcomBackend::update_tp_locked(int tp, radio_state_patch_t &patch) {
    if (tp == last_tp_) {
        return false;
    }
    last_tp_ = tp;
    patch.tp = tp;
    return true;
}

bool HciQcomBackend::send_cmd_raw(uint16_t opcode, const void *payload, uint8_t len) {
    fn_fm_hci_transmit tx = nullptr;
    void *hci = nullptr;
    {
        std::lock_guard<std::mutex> lock(state_lock_);
        tx = transport_.transmit;
        hci = hci_hal_.hci;
    }
    if (tx == nullptr || hci == nullptr) {
        std::lock_guard<std::mutex> lock(state_lock_);
        set_error_locked("FM HCI transport unavailable");
        return false;
    }

    auto *hdr = static_cast<fm_command_header_t *>(std::calloc(1, sizeof(fm_command_header_t) + len));
    if (hdr == nullptr) {
        std::lock_guard<std::mutex> lock(state_lock_);
        set_error_locked("failed to allocate HCI command packet");
        return false;
    }
    hdr->opcode = opcode;
    hdr->len = len;
    if (len > 0 && payload != nullptr) {
        std::memcpy(hdr->params, payload, len);
    }

    const int ret = tx(hci, hdr);
    if (ret != kFmHcStatusSuccess) {
        // libfm-hci frees hdr only after successful enqueue.
        std::free(hdr);
        log("hci", "tx failed opcode=0x%04x len=%u ret=%d", opcode, len, ret);
        return false;
    }
    return true;
}

bool HciQcomBackend::send_cmd_sync(
        uint16_t opcode,
        const void *payload,
        uint8_t len,
        int timeout_ms,
        uint8_t *out_status,
        std::vector<uint8_t> *out_payload
) {
    std::lock_guard<std::mutex> tx_guard(cmd_tx_lock_);
    {
        std::lock_guard<std::mutex> lock(state_lock_);
        pending_cmd_ = PendingCmd{};
        pending_cmd_.active = true;
        pending_cmd_.opcode = opcode;
    }

    if (!send_cmd_raw(opcode, payload, len)) {
        std::lock_guard<std::mutex> lock(state_lock_);
        pending_cmd_.active = false;
        return false;
    }

    std::unique_lock<std::mutex> lock(state_lock_);
    const bool done = cmd_cond_.wait_for(
            lock,
            std::chrono::milliseconds(timeout_ms),
            [this] { return pending_cmd_.completed; }
    );
    const uint8_t status = pending_cmd_.status;
    if (done && out_payload != nullptr) {
        *out_payload = std::move(pending_cmd_.payload);
    }
    pending_cmd_.active = false;
    pending_cmd_.payload.clear();

    if (!done) {
        log("hci", "timeout waiting for CMD_COMPLETE opcode=0x%04x", opcode);
        return false;
    }
    if (out_status != nullptr) {
        *out_status = status;
    }
    return true;
}

bool HciQcomBackend::send_cmd_sync_ok(
        uint16_t opcode,
        const void *payload,
        uint8_t len,
        const char *error_message,
        int timeout_ms
) {
    uint8_t status = 0xFF;
    if (!send_cmd_sync(opcode, payload, len, timeout_ms, &status)) {
        std::lock_guard<std::mutex> lock(state_lock_);
        set_error_locked(error_message);
        return false;
    }
    if (status != kFmHcStatusSuccess) {
        log("hci", "opcode=0x%04x failed controller status=%u", opcode, status);
        std::lock_guard<std::mutex> lock(state_lock_);
        set_error_locked(error_message);
        return false;
    }
    return true;
}

bool HciQcomBackend::init() {
    {
        std::lock_guard<std::mutex> lock(state_lock_);
        if (initialized_) {
            log("open", "already initialized");
            return true;
        }
        clear_error_locked();
        close_done_ = false;
    }

    void *handle = nullptr;
    const char *loaded_path = nullptr;
    for (const char *path : kFmHciLoadPaths) {
        handle = dlopen(path, RTLD_NOW);
        if (handle != nullptr) {
            loaded_path = path;
            break;
        }
    }
    if (handle == nullptr) {
        const char *err = dlerror();
        log("open", "dlopen failed for libfm-hci.so: %s", err ? err : "(unknown)");
        std::lock_guard<std::mutex> lock(state_lock_);
        set_error_locked(err ? err : "failed to load libfm-hci.so");
        return false;
    }

    FmHciTransport resolved{};
    resolved.init = reinterpret_cast<fn_fm_hci_init>(dlsym(handle, "fm_hci_init"));
    resolved.transmit = reinterpret_cast<fn_fm_hci_transmit>(dlsym(handle, "fm_hci_transmit"));
    resolved.close = reinterpret_cast<fn_fm_hci_close>(dlsym(handle, "fm_hci_close"));
    if (resolved.init == nullptr || resolved.transmit == nullptr || resolved.close == nullptr) {
        log("open", "missing libfm-hci.so symbols");
        dlclose(handle);
        std::lock_guard<std::mutex> lock(state_lock_);
        set_error_locked("libfm-hci.so missing required symbols");
        return false;
    }

    {
        std::lock_guard<std::mutex> lock(state_lock_);
        lib_handle_ = handle;
        transport_ = resolved;
        hci_hal_.hci = nullptr;
        hci_hal_.hal = this;
        hci_hal_.cb = &kHciCallbacks;
    }

    log("open", "calling fm_hci_init via %s", loaded_path);
    const int ret = resolved.init(&hci_hal_);
    if (ret != kFmHcStatusSuccess || hci_hal_.hci == nullptr) {
        log("open", "fm_hci_init failed ret=%d hci=%p", ret, hci_hal_.hci);
        std::lock_guard<std::mutex> lock(state_lock_);
        transport_ = FmHciTransport{};
        hci_hal_ = fm_hci_hal_t{};
        dlclose(handle);
        lib_handle_ = nullptr;
        set_error_locked("fm_hci_init failed");
        return false;
    }

    {
        std::lock_guard<std::mutex> lock(state_lock_);
        initialized_ = true;
    }
    log("open", "fm_hci_init ok");
    return true;
}

bool HciQcomBackend::apply_recv_conf() {
    hci_fm_recv_conf_req conf{};
    {
        std::lock_guard<std::mutex> lock(state_lock_);
        conf.emphasis = static_cast<char>(emphasis_);
        conf.ch_spacing = map_spacing_to_hci(spacing_khz_);
        conf.rds_std = static_cast<char>(rds_standard_);
        conf.hlsi = 0;
        conf.band_low_limit = lower_band_khz_;
        conf.band_high_limit = upper_band_khz_;
    }

    log(
            "setup",
            "set recv_conf band=%d..%d spacing=%d emphasis=%d rds_std=%d",
            conf.band_low_limit,
            conf.band_high_limit,
            static_cast<int>(conf.ch_spacing),
            static_cast<int>(conf.emphasis),
            static_cast<int>(conf.rds_std)
    );
    return send_cmd_sync_ok(
            kHciOpSetRecvConf,
            &conf,
            sizeof(conf),
            "failed to apply receiver configuration"
    );
}

bool HciQcomBackend::apply_rds_config(bool low_power, bool auto_af) {
    const uint8_t event_mask = low_power ? 0x00U : kHciEventMaskNormal;
    if (!send_cmd_sync_ok(
            kHciOpSetEventMask,
            &event_mask,
            sizeof(event_mask),
            "failed to set HCI event mask"
    )) {
        return false;
    }

    hci_fm_rds_grp_req raw_req{};
    raw_req.rds_grp_enable_mask = low_power ? 0 : static_cast<int32_t>(kHciRawRdsGroupMaskDefault);
    raw_req.rds_buf_size = 1;
    raw_req.en_rds_change_filter = 0;
    if (!send_cmd_sync_ok(
            kHciOpSetRdsGrpMask,
            &raw_req,
            sizeof(raw_req),
            "failed to set raw RDS group mask"
    )) {
        return false;
    }

    int32_t proc_mask = auto_af ? kHciRdsProcAfJumpBit : 0;
    if (!low_power) {
        proc_mask |= kHciRdsProcNormalMask;
    }
    return send_cmd_sync_ok(
            kHciOpSetRdsGrpProc,
            &proc_mask,
            sizeof(proc_mask),
            "failed to set RDS group processing"
    );
}

bool HciQcomBackend::apply_signal_threshold() {
    SignalThreshold threshold;
    {
        std::lock_guard<std::mutex> lock(state_lock_);
        threshold = signal_threshold_;
    }

    const SignalThresholdPreset preset = resolve_signal_threshold_preset(threshold);
    log(
            "search",
            "set signal_threshold=%s qcom_level=%d sinr_db=%d",
            signal_threshold_name(threshold),
            preset.qcom_signal_level,
            preset.sinr_threshold_db
    );

    const char sig_level = static_cast<char>(preset.qcom_signal_level);
    if (!send_cmd_sync_ok(
            kHciOpSetSignalThreshold,
            &sig_level,
            sizeof(sig_level),
            "failed to set signal threshold"
    )) {
        return false;
    }

    // Best-effort read-modify-write of channel detection SINR threshold.
    uint8_t get_status = 0xFF;
    std::vector<uint8_t> rsp;
    if (
            send_cmd_sync(kHciOpGetChDetThreshold, nullptr, 0, kCmdTimeoutMs, &get_status, &rsp) &&
            get_status == kFmHcStatusSuccess &&
            rsp.size() >= sizeof(hci_fm_ch_det_threshold)
    ) {
        hci_fm_ch_det_threshold det{};
        std::memcpy(&det, rsp.data(), sizeof(det));
        det.sinr = static_cast<int8_t>(preset.sinr_threshold_db);
        uint8_t set_status = 0xFF;
        send_cmd_sync(kHciOpSetChDetThreshold, &det, sizeof(det), kCmdTimeoutMs, &set_status);
    }

    return true;
}

bool HciQcomBackend::enable(const StartupConfig &config) {
    if (!init()) {
        return false;
    }

    {
        std::lock_guard<std::mutex> lock(state_lock_);
        clear_error_locked();
        apply_region_profile_locked(config.region);
        spacing_khz_ = config.spacing_khz;
        stereo_requested_ = config.stereo;
        soft_mute_ = config.soft_mute;
        antenna_ = config.antenna;
        auto_af_ = config.auto_af;
        current_frequency_khz_ = config.frequency_khz;
        disable_pending_ = false;
        tune_pending_ = false;
        seek_active_ = false;
        seek_complete_received_ = false;
        seek_tune_received_ = false;
        metric_pending_ = false;
        reset_scan_locked();
        reset_rds_locked();
    }

    log(
            "enable",
            "startup freq=%u region=%s spacing=%d stereo=%d soft_mute=%d antenna=%d af=%d",
            config.frequency_khz,
            get_region_name(config.region),
            config.spacing_khz,
            config.stereo ? 1 : 0,
            config.soft_mute ? 1 : 0,
            config.antenna,
            config.auto_af ? 1 : 0
    );

    if (!set_slimbus(true)) {
        log("enable", "slimbus enable failed before receiver enable, continuing");
    }

    if (!send_cmd_sync_ok(
            kHciOpEnableRecv,
            nullptr,
            0,
            "failed to enable FM receiver",
            kEnableTimeoutMs
    )) {
        set_slimbus(false);
        return false;
    }

    {
        std::lock_guard<std::mutex> lock(state_lock_);
        enabled_ = true;
        receiver_cleanup_needed_ = true;
    }

    bool configured = apply_recv_conf();
    if (configured) {
        configured = set_stereo(config.stereo);
    }
    if (configured) {
        // Some Qualcomm controllers reject SetAntenna when antenna selection is fixed in HW.
        if (!set_antenna(config.antenna)) {
            log("enable", "antenna=%d rejected by controller, continuing", config.antenna);
            std::lock_guard<std::mutex> lock(state_lock_);
            clear_error_locked();
        }
        configured = set_soft_mute(config.soft_mute);
    }
    if (configured) {
        configured = apply_signal_threshold();
    }
    if (configured && notch_filter_mode_ != 0) {
        if (!set_notch_filter(notch_filter_mode_)) {
            log("enable", "notch_filter=%d rejected by controller, continuing", notch_filter_mode_);
            std::lock_guard<std::mutex> lock(state_lock_);
            clear_error_locked();
        }
    }
    if (configured) {
        bool lp = false;
        bool af = false;
        {
            std::lock_guard<std::mutex> lock(state_lock_);
            lp = low_power_;
            af = auto_af_;
        }
        configured = apply_rds_config(lp, af);
    }
    if (configured) {
        configured = set_frequency(config.frequency_khz);
    }

    if (!configured) {
        std::string saved_error;
        {
            std::lock_guard<std::mutex> lock(state_lock_);
            saved_error = last_error_;
        }
        disable();
        std::lock_guard<std::mutex> lock(state_lock_);
        last_error_ = saved_error;
        return false;
    }

    return set_status(true);
}

bool HciQcomBackend::disable() {
    {
        std::lock_guard<std::mutex> lock(state_lock_);
        if (!initialized_) {
            set_error_locked("FM HCI backend is not initialized");
            return false;
        }
        if (!enabled_ && !receiver_cleanup_needed_) {
            log("disable", "already disabled");
            return true;
        }
        disable_pending_ = true;
        tune_pending_ = false;
        seek_active_ = false;
        seek_complete_received_ = false;
        seek_tune_received_ = false;
        metric_pending_ = false;
        reset_scan_locked();
        reset_rds_locked();
    }

    uint8_t status = 0xFF;
    const bool cmd_ok = send_cmd_sync(
            kHciOpDisableRecv,
            nullptr,
            0,
            kShutdownTimeoutMs,
            &status
    );
    const bool disabled_ok = cmd_ok && status == kFmHcStatusSuccess;

    set_slimbus(false);

    if (disabled_ok) {
        {
            std::lock_guard<std::mutex> lock(state_lock_);
            enabled_ = false;
            disable_pending_ = false;
            receiver_cleanup_needed_ = false;
        }
        event_cond_.notify_all();
        send_native_event("disabled");
        return set_status(true);
    }

    {
        std::lock_guard<std::mutex> lock(state_lock_);
        set_error_locked("failed to disable FM receiver");
    }
    return false;
}

bool HciQcomBackend::set_frequency(uint32_t frequency_khz) {
    {
        std::lock_guard<std::mutex> lock(state_lock_);
        if (!enabled_) {
            set_error_locked("FM receiver is not enabled");
            return false;
        }
        current_frequency_khz_ = frequency_khz;
        tune_pending_ = true;
        reset_rds_locked();
    }

    const int32_t freq_param = static_cast<int32_t>(frequency_khz);
    if (!send_cmd_raw(kHciOpTuneStation, &freq_param, sizeof(freq_param))) {
        std::lock_guard<std::mutex> lock(state_lock_);
        tune_pending_ = false;
        set_error_locked("failed to transmit tune command");
        return false;
    }

    return set_status(true);
}

bool HciQcomBackend::jump(int direction, uint32_t *new_frequency) {
    uint32_t target = 0;
    {
        std::lock_guard<std::mutex> lock(state_lock_);
        if (!enabled_) {
            set_error_locked("FM receiver is not enabled");
            return false;
        }
        const int step = spacing_khz_ > 0 ? spacing_khz_ : 100;
        int next = static_cast<int>(current_frequency_khz_) + (direction >= 0 ? step : -step);
        if (next > upper_band_khz_) {
            next = lower_band_khz_;
        } else if (next < lower_band_khz_) {
            next = upper_band_khz_;
        }
        target = static_cast<uint32_t>(next);
    }

    if (!set_frequency(target)) {
        return false;
    }
    if (new_frequency != nullptr) {
        *new_frequency = target;
    }
    return true;
}

bool HciQcomBackend::seek(int direction) {
    {
        std::lock_guard<std::mutex> lock(state_lock_);
        if (!enabled_) {
            set_error_locked("FM receiver is not enabled");
            return false;
        }
        seek_active_ = true;
        seek_complete_received_ = false;
        seek_tune_received_ = false;
        reset_scan_locked();
        reset_rds_locked();
    }

    hci_fm_search_station_req req{};
    req.srch_mode = kHciSearchModeSeek;
    req.scan_time = 0;
    req.srch_dir = direction >= 0 ? kHciSearchDirUp : kHciSearchDirDown;

    if (!send_cmd_raw(kHciOpSearchStations, &req, sizeof(req))) {
        std::lock_guard<std::mutex> lock(state_lock_);
        seek_active_ = false;
        set_error_locked("failed to start seek");
        return false;
    }
    return set_status(true);
}

bool HciQcomBackend::search() {
    uint32_t start_freq = 0;
    {
        std::lock_guard<std::mutex> lock(state_lock_);
        if (!enabled_) {
            set_error_locked("FM receiver is not enabled");
            return false;
        }
        seek_active_ = false;
        seek_complete_received_ = false;
        seek_tune_received_ = false;
        reset_scan_locked();
        start_freq = static_cast<uint32_t>(lower_band_khz_);
        tune_pending_ = true;
        reset_rds_locked();
    }

    const int32_t freq_param = static_cast<int32_t>(start_freq);
    if (!send_cmd_raw(kHciOpTuneStation, &freq_param, sizeof(freq_param))) {
        std::lock_guard<std::mutex> lock(state_lock_);
        tune_pending_ = false;
        set_error_locked("failed to tune scan start frequency");
        return false;
    }

    // Wait for the initial band-edge tune so its EV_TUNE_STATUS is not recorded as a station.
    {
        std::unique_lock<std::mutex> lock(state_lock_);
        event_cond_.wait_for(
                lock,
                std::chrono::milliseconds(kCmdTimeoutMs),
                [this] { return !tune_pending_; }
        );
        tune_pending_ = false;
        scan_active_ = true;
    }

    hci_fm_search_station_req req{};
    req.srch_mode = kHciSearchModeScan;
    req.scan_time = 1;
    req.srch_dir = kHciSearchDirUp;

    if (!send_cmd_raw(kHciOpSearchStations, &req, sizeof(req))) {
        std::lock_guard<std::mutex> lock(state_lock_);
        reset_scan_locked();
        set_error_locked("failed to start scan");
        return false;
    }
    return set_status(true);
}

bool HciQcomBackend::cancel_search() {
    {
        std::lock_guard<std::mutex> lock(state_lock_);
        if (!enabled_) {
            return set_status(true);
        }
        seek_active_ = false;
        seek_complete_received_ = false;
        seek_tune_received_ = false;
        reset_scan_locked();
    }
    return set_status(send_cmd_sync_ok(
            kHciOpCancelSearch,
            nullptr,
            0,
            "failed to cancel search"
    ));
}

bool HciQcomBackend::set_power_mode(bool low_power) {
    bool is_enabled = false;
    bool af = false;
    {
        std::lock_guard<std::mutex> lock(state_lock_);
        low_power_ = low_power;
        is_enabled = enabled_;
        af = auto_af_;
    }
    if (!is_enabled) {
        return set_status(true);
    }
    return set_status(apply_rds_config(low_power, af));
}

bool HciQcomBackend::set_stereo(bool enabled) {
    bool is_enabled = false;
    {
        std::lock_guard<std::mutex> lock(state_lock_);
        stereo_requested_ = enabled;
        is_enabled = enabled_;
    }
    if (!is_enabled) {
        return set_status(true);
    }

    hci_fm_stereo_mode_req req{};
    // Helium HCI encodes 0 = stereo, 1 = mono.
    req.stereo_mode = enabled ? 0 : 1;
    req.sig_blend = 1;
    req.intf_blend = 0;
    req.most_switch = 0;
    return set_status(send_cmd_sync_ok(
            kHciOpSetStereoMode,
            &req,
            sizeof(req),
            "failed to set stereo mode"
    ));
}

bool HciQcomBackend::set_antenna(int antenna) {
    bool is_enabled = false;
    {
        std::lock_guard<std::mutex> lock(state_lock_);
        antenna_ = antenna;
        is_enabled = enabled_;
    }
    if (!is_enabled) {
        return set_status(true);
    }
    const char ant = static_cast<char>(antenna);
    return set_status(send_cmd_sync_ok(
            kHciOpSetAntenna,
            &ant,
            sizeof(ant),
            "failed to set antenna"
    ));
}

bool HciQcomBackend::set_region(StartupRegion region) {
    bool is_enabled = false;
    {
        std::lock_guard<std::mutex> lock(state_lock_);
        apply_region_profile_locked(region);
        is_enabled = enabled_;
    }
    if (!is_enabled) {
        return set_status(true);
    }
    return set_status(apply_recv_conf());
}

bool HciQcomBackend::set_spacing(int spacing_khz) {
    bool is_enabled = false;
    {
        std::lock_guard<std::mutex> lock(state_lock_);
        spacing_khz_ = spacing_khz;
        is_enabled = enabled_;
    }
    if (!is_enabled) {
        return set_status(true);
    }
    return set_status(apply_recv_conf());
}

bool HciQcomBackend::set_auto_af(bool enabled) {
    bool is_enabled = false;
    bool lp = false;
    {
        std::lock_guard<std::mutex> lock(state_lock_);
        auto_af_ = enabled;
        is_enabled = enabled_;
        lp = low_power_;
    }
    if (!is_enabled) {
        return set_status(true);
    }
    return set_status(apply_rds_config(lp, enabled));
}

bool HciQcomBackend::set_soft_mute(bool enabled) {
    bool is_enabled = false;
    {
        std::lock_guard<std::mutex> lock(state_lock_);
        soft_mute_ = enabled;
        is_enabled = enabled_;
    }
    if (!is_enabled) {
        return set_status(true);
    }

    hci_fm_mute_mode_req req{};
    req.hard_mute = 0;
    req.soft_mute = enabled ? 1 : 0;
    return set_status(send_cmd_sync_ok(
            kHciOpSetMuteMode,
            &req,
            sizeof(req),
            "failed to set soft mute"
    ));
}

bool HciQcomBackend::set_notch_filter(int mode) {
    bool is_enabled = false;
    {
        std::lock_guard<std::mutex> lock(state_lock_);
        notch_filter_mode_ = mode;
        is_enabled = enabled_;
    }
    if (!is_enabled) {
        return set_status(true);
    }

    const int32_t value = mode;
    uint8_t status = 0xFF;
    if (!send_cmd_sync(kHciOpSetNotchFilter, &value, sizeof(value), kCmdTimeoutMs, &status)) {
        std::lock_guard<std::mutex> lock(state_lock_);
        set_error_locked("failed to set notch filter");
        return false;
    }
    if (status != kFmHcStatusSuccess) {
        log("setup", "notch_filter=%d controller status=%u", mode, status);
    }
    return set_status(true);
}

bool HciQcomBackend::set_signal_threshold(SignalThreshold threshold) {
    bool is_enabled = false;
    {
        std::lock_guard<std::mutex> lock(state_lock_);
        signal_threshold_ = threshold;
        is_enabled = enabled_;
    }
    if (!is_enabled) {
        return set_status(true);
    }
    return set_status(apply_signal_threshold());
}

bool HciQcomBackend::set_slimbus(bool enabled) {
    log("setup", "set slimbus=%d", enabled ? 1 : 0);
    const uint8_t value = enabled ? 1U : 0U;
    uint8_t status = 0xFF;
    const bool ok = send_cmd_sync(
            kHciOpEnableSlimbus,
            &value,
            sizeof(value),
            kCmdTimeoutMs,
            &status
    ) && status == kFmHcStatusSuccess;
    if (ok) {
        std::lock_guard<std::mutex> lock(state_lock_);
        slimbus_enabled_ = enabled;
        clear_error_locked();
        return true;
    }
    log("setup", "slimbus=%d failed status=%u", enabled ? 1 : 0, status);
    return false;
}

bool HciQcomBackend::request_signal_metric() {
    {
        std::lock_guard<std::mutex> lock(state_lock_);
        if (!enabled_ || disable_pending_ || tune_pending_ || seek_active_ || scan_active_) {
            return false;
        }
        const auto now = std::chrono::steady_clock::now();
        if (metric_pending_) {
            const auto elapsed_ms = std::chrono::duration_cast<std::chrono::milliseconds>(
                    now - metric_started_at_
            ).count();
            if (elapsed_ms < static_cast<long long>(kMetricTimeoutMs)) {
                return false;
            }
            log(
                    "metric",
                    "previous station param request timed out after %lld ms",
                    static_cast<long long>(elapsed_ms)
            );
        }
        metric_pending_ = true;
        metric_started_at_ = now;
    }

    if (!send_cmd_raw(kHciOpGetStationParam, nullptr, 0)) {
        std::lock_guard<std::mutex> lock(state_lock_);
        metric_pending_ = false;
        return false;
    }
    return true;
}

bool HciQcomBackend::shutdown_with_timeout(int timeout_ms) {
    bool need_off = false;
    bool need_wait = false;
    fn_fm_hci_close close_fn = nullptr;
    void *hci = nullptr;

    {
        std::lock_guard<std::mutex> lock(state_lock_);
        if (receiver_cleanup_needed_) {
            need_wait = true;
            if (!disable_pending_) {
                disable_pending_ = true;
                need_off = true;
            }
        }
        close_fn = transport_.close;
        hci = hci_hal_.hci;
    }

    if (need_off) {
        if (!send_cmd_raw(kHciOpDisableRecv, nullptr, 0)) {
            std::lock_guard<std::mutex> lock(state_lock_);
            disable_pending_ = false;
            set_error_locked("failed to transmit disable command during shutdown");
            return false;
        }
        const uint8_t slimbus_off = 0;
        send_cmd_raw(kHciOpEnableSlimbus, &slimbus_off, sizeof(slimbus_off));
    }

    bool clean = true;
    if (need_wait) {
        std::unique_lock<std::mutex> lock(state_lock_);
        clean = event_cond_.wait_for(
                lock,
                std::chrono::milliseconds(timeout_ms),
                [this] { return !receiver_cleanup_needed_; }
        );
        if (!clean) {
            set_error_locked("timed out waiting for HCI disable completion");
        }
    }

    if (clean && close_fn != nullptr && hci != nullptr) {
        close_fn(hci);
        std::unique_lock<std::mutex> lock(state_lock_);
        event_cond_.wait_for(
                lock,
                std::chrono::milliseconds(kCloseTimeoutMs),
                [this] { return close_done_; }
        );
        hci_hal_.hci = nullptr;
        initialized_ = false;
    }

    return clean;
}

void HciQcomBackend::shutdown() {
    shutdown_with_timeout(kShutdownTimeoutMs);
}

void HciQcomBackend::handle_hci_event(const uint8_t *buf) {
    const auto *hdr = reinterpret_cast<const fm_event_header_t *>(buf);
    const uint8_t code = hdr->evt_code;
    const uint8_t len = hdr->evt_len;
    const uint8_t *params = hdr->params;

    switch (code) {
        case kHciEvCmdComplete:
            handle_cmd_complete(params, len);
            break;
        case kHciEvCmdStatus:
            handle_cmd_status(params, len);
            break;
        case kHciEvTuneStatus:
            handle_tune_status(params, len);
            break;
        case kHciEvStereoStatus:
            handle_stereo_status(params, len);
            break;
        case kHciEvRdsLockStatus:
            handle_rds_lock_status(params, len);
            break;
        case kHciEvRdsRxData:
            handle_raw_rds(params, len);
            break;
        case kHciEvProgramService:
            handle_program_service(params, len);
            break;
        case kHciEvRadioText:
            handle_radio_text(params, len);
            break;
        case kHciEvAfList:
            handle_af_list(params, len);
            break;
        case kHciEvExtCountryCode:
            handle_ext_country_code(params, len);
            break;
        case kHciEvRtPlusTag:
            handle_rt_plus_tag(params, len);
            break;
        case kHciEvRtPlusId:
            // Announces the RT+ ODA group number; actual tag descriptors arrive in kHciEvRtPlusTag.
            break;
        case kHciEvSearchComplete:
            handle_search_complete();
            break;
        case kHciEvSearchProgress:
        case kHciEvServiceAvailable:
            break;
        case kHciEvHwErr:
            log("error", "controller reported HCI_EV_HW_ERR_EVENT");
            break;
        default:
            break;
    }
}

void HciQcomBackend::handle_cmd_complete(const uint8_t *params, uint8_t len) {
    if (len < 4) {
        return;
    }
    const uint16_t opcode = static_cast<uint16_t>(params[1] | (params[2] << 8U));
    const uint8_t status = params[3];

    if (opcode == kHciOpGetStationParam) {
        handle_station_param_response(params + 3, static_cast<uint8_t>(len - 3));
    }

    bool notify_disable = false;
    bool notify_cmd = false;
    {
        std::lock_guard<std::mutex> lock(state_lock_);
        if (opcode == kHciOpDisableRecv && status == kFmHcStatusSuccess) {
            const bool was_cleanup = receiver_cleanup_needed_;
            enabled_ = false;
            disable_pending_ = false;
            receiver_cleanup_needed_ = false;
            notify_disable = was_cleanup;
        }
        if (pending_cmd_.active && pending_cmd_.opcode == opcode) {
            pending_cmd_.status = status;
            if (len > 4) {
                pending_cmd_.payload.assign(params + 4, params + len);
            }
            pending_cmd_.completed = true;
            notify_cmd = true;
        }
    }

    if (notify_cmd) {
        cmd_cond_.notify_all();
    }
    if (notify_disable) {
        event_cond_.notify_all();
    }
}

void HciQcomBackend::handle_cmd_status(const uint8_t *params, uint8_t len) {
    if (len < 4) {
        return;
    }
    const uint8_t status = params[0];
    const uint16_t opcode = static_cast<uint16_t>(params[2] | (params[3] << 8U));
    if (status != kFmHcStatusSuccess) {
        log("hci", "CMD_STATUS error opcode=0x%04x status=%u", opcode, status);
    }

    bool notify_cmd = false;
    {
        std::lock_guard<std::mutex> lock(state_lock_);
        if (pending_cmd_.active && pending_cmd_.opcode == opcode && status != kFmHcStatusSuccess) {
            pending_cmd_.status = status;
            pending_cmd_.completed = true;
            notify_cmd = true;
        }
    }
    if (notify_cmd) {
        cmd_cond_.notify_all();
    }
}

void HciQcomBackend::handle_tune_status(const uint8_t *params, uint8_t len) {
    if (len < sizeof(hci_ev_tune_status)) {
        return;
    }

    hci_ev_tune_status st{};
    std::memcpy(&st, params, sizeof(st));
    const int freq_khz = st.station_freq;
    if (freq_khz <= 0) {
        return;
    }

    bool in_scan = false;
    bool in_seek = false;
    bool emit_seek_done = false;
    bool stop_scan = false;
    size_t progress_count = 0;

    {
        std::lock_guard<std::mutex> lock(state_lock_);
        current_frequency_khz_ = static_cast<uint32_t>(freq_khz);
        tune_pending_ = false;
        in_scan = scan_active_;
        in_seek = seek_active_;

        if (in_scan) {
            if (last_scan_frequency_khz_ > 0 && freq_khz <= last_scan_frequency_khz_) {
                stop_scan = true;
            } else if (freq_khz >= lower_band_khz_ && freq_khz <= upper_band_khz_) {
                last_scan_frequency_khz_ = freq_khz;
                const ScanAddResult add_res = scan_result_.add(freq_khz);
                if (add_res == ScanAddResult::kAdded) {
                    progress_count = static_cast<size_t>(scan_result_.count());
                    if (scan_result_.count() >= kMaxScanStations) {
                        stop_scan = true;
                    }
                } else if (add_res == ScanAddResult::kFull) {
                    stop_scan = true;
                }
            }
        } else {
            reset_rds_locked();
            if (in_seek) {
                seek_tune_received_ = true;
                if (seek_complete_received_) {
                    seek_active_ = false;
                    seek_complete_received_ = false;
                    seek_tune_received_ = false;
                    emit_seek_done = true;
                }
            }
        }
    }
    event_cond_.notify_all();

    if (in_scan) {
        if (progress_count > 0) {
            send_search_progress(static_cast<int>(progress_count));
        }
        if (stop_scan) {
            send_cmd_raw(kHciOpCancelSearch, nullptr, 0);
        }
        return;
    }

    log(
            "event",
            "tune freq=%d stereo=%d rds_sync=%d sinr=%d rmssi=%d",
            freq_khz,
            static_cast<int>(st.stereo_prg),
            static_cast<int>(st.rds_sync_status),
            static_cast<int>(st.sinr),
            static_cast<int>(st.rssi)
    );
    radio_state_patch_t patch = make_station_metadata_reset_patch();
    patch.frequency_khz = freq_khz;
    patch.stereo = st.stereo_prg != 0 ? 1 : 0;
    patch.sinr = static_cast<int>(st.sinr);
    patch.rmssi = RADIO_PATCH_CLEAR_METRIC;
    send_radio_state_patch(&patch);

    if (emit_seek_done) {
        log("search", "seek done freq=%d", freq_khz);
        send_native_event("seek_done");
    }
}

void HciQcomBackend::handle_stereo_status(const uint8_t *params, uint8_t len) {
    if (len < 1) {
        return;
    }
    const bool stereo = params[0] != 0;
    {
        std::lock_guard<std::mutex> lock(state_lock_);
        if (scan_active_ || seek_active_) {
            return;
        }
    }
    radio_state_patch_t patch = radio_state_patch_empty();
    patch.stereo = stereo ? 1 : 0;
    send_radio_state_patch(&patch);
}

void HciQcomBackend::handle_rds_lock_status(const uint8_t *params, uint8_t len) {
    if (len < 1) {
        return;
    }
    log("event", "rds_sync=%d", params[0] != 0 ? 1 : 0);
}

void HciQcomBackend::handle_program_service(const uint8_t *params, uint8_t len) {
    constexpr int kPsMinCount = 1;
    constexpr int kPsMaxCount = 12;
    constexpr int kPsHeaderLen = 8;
    constexpr int kPsEntryLen = 8;

    if (len < kPsHeaderLen + kPsEntryLen) {
        return;
    }
    const int ps_num = params[7];
    if (ps_num < kPsMinCount || ps_num > kPsMaxCount) {
        return;
    }
    const int data_bytes = ps_num * kPsEntryLen;
    if (len < kPsHeaderLen + data_bytes) {
        return;
    }

    // Repack HCI_EV_PROGRAM_SERVICE into the shared Qualcomm RDS text header:
    // [0]=ps_num, [1]=PTY, [2]=PI MSB, [3]=PI LSB, [4]=0, [5..]=PS blocks.
    uint8_t repacked[kRdsTextHeaderSize + kPsMaxCount * kPsEntryLen] = {};
    repacked[0] = static_cast<uint8_t>(ps_num);
    repacked[1] = params[2];
    repacked[2] = params[1];
    repacked[3] = params[0];
    repacked[4] = 0;
    std::memcpy(repacked + kRdsTextHeaderSize, params + kPsHeaderLen, static_cast<size_t>(data_bytes));

    RdsTextPayload parsed;
    if (!parse_rds_text_payload(
            repacked,
            kRdsTextHeaderSize + data_bytes,
            RdsTextPayloadKind::kProgramService,
            sizeof(parsed.text) - 1,
            &parsed
    )) {
        return;
    }

    const int tp = params[3] != 0 ? 1 : 0;
    const int ta = params[4] != 0 ? 1 : 0;
    const int ms = params[5] != 0 ? 1 : 0;

    radio_state_patch_t patch = radio_state_patch_empty();
    bool log_flags = false;
    {
        std::lock_guard<std::mutex> lock(state_lock_);
        if (!is_rds_event_active_locked()) {
            return;
        }
        const bool tp_changed = update_tp_locked(tp, patch);
        bool ta_changed = false;
        if (ta != last_ta_) {
            last_ta_ = ta;
            patch.ta = ta;
            ta_changed = true;
        }
        bool ms_changed = false;
        if (ms != last_ms_) {
            last_ms_ = ms;
            patch.ms = ms != 0 ? "music" : "speech";
            ms_changed = true;
        }
        log_flags = tp_changed || ta_changed || ms_changed;
    }

    if (log_flags) {
        log("rds", "flags pi=%04x TP=%d TA=%d MS=%d", parsed.pi, tp, ta, ms);
    }
    log_qcom_rds_text(log, "ps", repacked, parsed);

    char pi[16];
    std::snprintf(pi, sizeof(pi), "%04X", parsed.pi);
    patch.ps = parsed.text;
    patch.pty = parsed.pty;
    patch.pi = pi;
    send_radio_state_patch(&patch);
}

void HciQcomBackend::handle_radio_text(const uint8_t *params, uint8_t len) {
    constexpr int kRtMaxChars = 64;
    if (len <= kRdsTextHeaderSize) {
        return;
    }

    const int max_src = std::min(static_cast<int>(len) - kRdsTextHeaderSize, kRtMaxChars);
    int text_len = 0;
    while (text_len < max_src && params[kRdsTextHeaderSize + text_len] != 0x0D) {
        ++text_len;
    }
    if (text_len == 0) {
        return;
    }

    // Repack HCI_EV_RADIO_TEXT into the shared Qualcomm RDS text header:
    // [0]=len, [1]=PTY, [2]=PI MSB, [3]=PI LSB, [4]=A/B flag, [5..]=RT chars.
    uint8_t repacked[kRdsTextHeaderSize + kRtMaxChars] = {};
    repacked[0] = static_cast<uint8_t>(text_len);
    repacked[1] = params[2];
    repacked[2] = params[1];
    repacked[3] = params[0];
    repacked[4] = params[4];
    std::memcpy(repacked + kRdsTextHeaderSize, params + kRdsTextHeaderSize, static_cast<size_t>(text_len));

    RdsTextPayload parsed;
    if (!parse_rds_text_payload(
            repacked,
            kRdsTextHeaderSize + text_len,
            RdsTextPayloadKind::kRadioText,
            sizeof(parsed.text) - 1,
            &parsed
    ) || parsed.text_len == 0) {
        return;
    }

    radio_state_patch_t patch = radio_state_patch_empty();
    RtPlusFields fields;
    {
        std::lock_guard<std::mutex> lock(state_lock_);
        if (!is_rds_event_active_locked()) {
            return;
        }
        if (rt_plus_.set_text(parsed)) {
            last_rt_plus_valid_ = false;
        }
        fields = rt_plus_.fields();
    }

    log_qcom_rds_text(log, "rt", repacked, parsed);
    patch.rt = parsed.text;
    fields.write_patch(patch);
    send_radio_state_patch(&patch);
}

void HciQcomBackend::handle_ext_country_code(const uint8_t *params, uint8_t len) {
    constexpr int kEccPayloadLen = 12;
    constexpr int kEccMinEventLen = 9;
    if (len < kEccMinEventLen) {
        return;
    }

    uint8_t repacked[kEccPayloadLen] = {};
    repacked[0] = kEccPayloadLen;
    repacked[1] = params[2];
    repacked[2] = params[1];
    repacked[3] = params[0];
    repacked[4] = params[3];
    const size_t tail_len = std::min<size_t>(
            static_cast<size_t>(len) - 4U,
            static_cast<size_t>(kEccPayloadLen - kRdsTextHeaderSize)
    );
    std::memcpy(repacked + kRdsTextHeaderSize, params + 4, tail_len);

    char country[3] = "";
    bool has_country = false;
    radio_state_patch_t patch = radio_state_patch_empty();
    {
        std::lock_guard<std::mutex> lock(state_lock_);
        if (!is_rds_event_active_locked()) {
            return;
        }
        if (last_ecc_valid_ && std::memcmp(last_ecc_, repacked, sizeof(last_ecc_)) == 0) {
            return;
        }
        std::memcpy(last_ecc_, repacked, sizeof(last_ecc_));
        last_ecc_valid_ = true;

        update_tp_locked(repacked[4] & 1, patch);
        has_country = parse_rds_ecc_payload(repacked, kEccPayloadLen, country);
    }

    if (has_country || patch.tp != RADIO_PATCH_ABSENT_INT) {
        patch.country = has_country ? country : nullptr;
        send_radio_state_patch(&patch);
    }

    char dump[3 * kEccPayloadLen + 1];
    format_hex_dump(reinterpret_cast<const char *>(repacked), kEccPayloadLen, dump, sizeof(dump));
    log("rds", "ecc country=%s data=%s", has_country ? country : "-", dump);
}

void HciQcomBackend::handle_rt_plus_tag(const uint8_t *params, uint8_t len) {
    constexpr int kRtPlusPayloadLen = 15;
    // Controller HCI_EV_RADIO_TEXT_PLUS_TAG carries 13 bytes ([0..12]); the 15th
    // byte in Qualcomm's legacy HAL buffer is trailing zero padding.
    constexpr int kRtPlusMinEventLen = 13;
    if (len < kRtPlusMinEventLen) {
        return;
    }

    uint8_t repacked[kRtPlusPayloadLen] = {};
    repacked[0] = kRtPlusPayloadLen;
    repacked[1] = params[2];
    repacked[2] = params[1];
    repacked[3] = params[0];
    repacked[4] = params[3];
    const size_t tail_len = std::min<size_t>(
            static_cast<size_t>(len) - 4U,
            static_cast<size_t>(kRtPlusPayloadLen - kRdsTextHeaderSize)
    );
    std::memcpy(repacked + kRdsTextHeaderSize, params + 4, tail_len);

    {
        std::lock_guard<std::mutex> lock(state_lock_);
        if (!is_rds_event_active_locked()) {
            return;
        }
        if (last_rt_plus_valid_ && std::memcmp(last_rt_plus_, repacked, sizeof(last_rt_plus_)) == 0) {
            return;
        }
        std::memcpy(last_rt_plus_, repacked, sizeof(last_rt_plus_));
        last_rt_plus_valid_ = true;
    }

    RdsRtPlusPayload parsed;
    if (!parse_rds_rt_plus_payload(repacked, kRtPlusPayloadLen, RdsRtPlusKind::kHelium, &parsed)) {
        return;
    }

    radio_state_patch_t patch = radio_state_patch_empty();
    RtPlusFields fields;
    {
        std::lock_guard<std::mutex> lock(state_lock_);
        if (!is_rds_event_active_locked()) {
            return;
        }
        rt_plus_.set_tags(parsed);
        fields = rt_plus_.fields();
        update_tp_locked(repacked[4] & 1, patch);
    }

    char dump[3 * kRtPlusPayloadLen + 1];
    format_hex_dump(reinterpret_cast<const char *>(repacked), kRtPlusPayloadLen, dump, sizeof(dump));
    log(
            "rds",
            "rt+ pi=%04x toggle=%d running=%d tags=%d data=%s",
            rds_read_be16(repacked, kRdsTextPiOffset),
            parsed.toggle ? 1 : 0,
            parsed.running ? 1 : 0,
            parsed.tag_count,
            dump
    );

    fields.write_patch(patch);
    send_radio_state_patch(&patch);
}

void HciQcomBackend::handle_raw_rds(const uint8_t *params, uint8_t len) {
    if (len < 1U + kHciRawRdsGroupBytesWithStatus) {
        return;
    }
    int num_groups = params[0];
    const int available = static_cast<int>((len - 1U) / kHciRawRdsGroupBytesWithStatus);
    if (num_groups <= 0 || num_groups > available) {
        num_groups = available;
    }

    char ct_out[20] = {};
    bool emit_ct = false;
    uint16_t ct_pi = 0;

    char ptyn_out[32] = {};
    bool emit_ptyn = false;
    uint16_t ptyn_pi = 0;

    {
        std::lock_guard<std::mutex> lock(state_lock_);
        if (!is_rds_event_active_locked()) {
            return;
        }

        for (int i = 0; i < num_groups; ++i) {
            const uint8_t *group = params + 1 + static_cast<size_t>(i) * kHciRawRdsGroupBytesWithStatus;
            const uint8_t status_a = group[8];
            const uint8_t status_b = group[9];
            const uint8_t status_c = group[10];
            const uint8_t status_d = group[11];

            const bool valid_a = (status_a & kHciRawRdsBlockStatusMask) == kHciRawRdsBlockStatusValid;
            const bool valid_b = (status_b & kHciRawRdsBlockStatusMask) == kHciRawRdsBlockStatusValid;
            const bool valid_c = (status_c & kHciRawRdsBlockStatusMask) == kHciRawRdsBlockStatusValid;
            const bool valid_d = (status_d & kHciRawRdsBlockStatusMask) == kHciRawRdsBlockStatusValid;
            if (!valid_a || !valid_b || !valid_c || !valid_d) {
                continue;
            }

            const uint16_t a = static_cast<uint16_t>(group[0] | (group[1] << 8U));
            const uint16_t b = static_cast<uint16_t>(group[2] | (group[3] << 8U));
            const uint16_t c = static_cast<uint16_t>(group[4] | (group[5] << 8U));
            const uint16_t d = static_cast<uint16_t>(group[6] | (group[7] << 8U));
            if (a == 0) {
                continue;
            }

            const int group_type = (b >> 12U) & 0x0FU;
            const bool version_b = ((b >> 11U) & 0x01U) != 0;

            if (group_type == 4 && !version_b) {
                char decoded[20] = {};
                if (decode_rds_clock_time(b, c, d, decoded) && std::strcmp(last_ct_, decoded) != 0) {
                    std::snprintf(last_ct_, sizeof(last_ct_), "%s", decoded);
                    std::snprintf(ct_out, sizeof(ct_out), "%s", decoded);
                    ct_pi = a;
                    emit_ct = true;
                }
            } else if (group_type == 10 && !version_b) {
                char decoded[32] = {};
                if (ptyn_assembler_.feed(b, c, d, decoded)) {
                    std::snprintf(ptyn_out, sizeof(ptyn_out), "%s", decoded);
                    ptyn_pi = a;
                    emit_ptyn = true;
                }
            }
        }
    }

    if (emit_ct || emit_ptyn) {
        radio_state_patch_t patch = radio_state_patch_empty();
        if (emit_ct) {
            log("rds", "ct pi=%04x time=%s", ct_pi, ct_out);
            patch.ct = ct_out;
        }
        if (emit_ptyn) {
            log("rds", "ptyn pi=%04x text=`%s`", ptyn_pi, ptyn_out);
            patch.ptyn = ptyn_out;
        }
        send_radio_state_patch(&patch);
    }
}

void HciQcomBackend::handle_af_list(const uint8_t *params, uint8_t len) {
    {
        std::lock_guard<std::mutex> lock(state_lock_);
        if (!enabled_ || scan_active_ || seek_active_ || tune_pending_) {
            return;
        }
    }

    RdsAfList af{};
    if (!parse_rds_af_payload(params, len, &af)) {
        return;
    }

    const std::string frequencies = format_frequency_list_khz(af.frequencies_khz, af.count);
    log("af", "result count=%d frequencies_khz=%s", af.count, frequencies.c_str());

    radio_state_patch_t patch = radio_state_patch_empty();
    patch.af_khz = af.frequencies_khz;
    patch.af_count = af.count;
    send_radio_state_patch(&patch);
}

void HciQcomBackend::handle_search_complete() {
    bool was_scan = false;
    bool emit_seek_done = false;
    uint32_t current_freq = 0;
    ScanResult scanned{};

    {
        std::lock_guard<std::mutex> lock(state_lock_);
        was_scan = scan_active_;
        current_freq = current_frequency_khz_;

        if (was_scan) {
            scan_result_.copy_sorted(&scanned);
            reset_scan_locked();
            reset_rds_locked();
        } else if (seek_active_) {
            seek_complete_received_ = true;
            if (seek_tune_received_) {
                seek_active_ = false;
                seek_complete_received_ = false;
                seek_tune_received_ = false;
                emit_seek_done = true;
            }
        }
    }

    if (was_scan) {
        log("search", "scan done count=%d", scanned.count);
        send_search_done(scanned.frequencies_khz, scanned.count);
        return;
    }

    if (emit_seek_done) {
        log("search", "seek done freq=%u", current_freq);
        send_native_event("seek_done");
    }
}

void HciQcomBackend::handle_station_param_response(const uint8_t *params, uint8_t len) {
    bool expected = false;
    {
        std::lock_guard<std::mutex> lock(state_lock_);
        expected = metric_pending_;
        metric_pending_ = false;
        if (!expected || !enabled_ || scan_active_ || seek_active_ || tune_pending_) {
            return;
        }
    }

    // Response layout: [0]=status, [1..11]=hci_ev_tune_status without sub_event.
    if (len < 12) {
        return;
    }
    const uint8_t status = params[0];
    if (status != kFmHcStatusSuccess) {
        log("metric", "station param status=%u", status);
        return;
    }

    const int sinr = static_cast<int>(static_cast<int8_t>(params[10]));
    const int rmssi = decode_rmssi(static_cast<int>(static_cast<uint8_t>(params[6])));
    log("metric", "sinr=%d rmssi=%d", sinr, rmssi);

    radio_state_patch_t patch = radio_state_patch_empty();
    patch.sinr = sinr;
    patch.rmssi = RADIO_PATCH_CLEAR_METRIC;
    send_radio_state_patch(&patch);
}

void HciQcomBackend::handle_close_done() {
    {
        std::lock_guard<std::mutex> lock(state_lock_);
        close_done_ = true;
    }
    event_cond_.notify_all();
}

void HciQcomBackend::reset_for_test(
        const FmHciTransport *transport,
        void *hci_handle,
        bool initialized,
        bool enabled,
        bool receiver_cleanup_needed
) {
    std::lock_guard<std::mutex> lock(state_lock_);
    active_instance_ = this;
    transport_ = transport != nullptr ? *transport : FmHciTransport{};
    hci_hal_.hci = hci_handle;
    hci_hal_.hal = this;
    hci_hal_.cb = &kHciCallbacks;
    initialized_ = initialized;
    enabled_ = enabled;
    disable_pending_ = false;
    receiver_cleanup_needed_ = receiver_cleanup_needed;
    close_done_ = false;
    slimbus_enabled_ = false;
    low_power_ = false;
    stereo_requested_ = true;
    auto_af_ = false;
    soft_mute_ = true;
    antenna_ = 0;
    notch_filter_mode_ = 0;
    signal_threshold_ = SignalThreshold::kWeak;
    apply_region_profile_locked(StartupRegion::kEurope);
    spacing_khz_ = 100;
    current_frequency_khz_ = 87500;
    tune_pending_ = false;
    seek_active_ = false;
    seek_complete_received_ = false;
    seek_tune_received_ = false;
    metric_pending_ = false;
    pending_cmd_ = PendingCmd{};
    reset_scan_locked();
    reset_rds_locked();
    clear_error_locked();
}

bool HciQcomBackend::is_enabled_for_test() const {
    std::lock_guard<std::mutex> lock(state_lock_);
    return enabled_;
}

bool HciQcomBackend::is_disable_pending_for_test() const {
    std::lock_guard<std::mutex> lock(state_lock_);
    return disable_pending_;
}

bool HciQcomBackend::is_receiver_cleanup_needed_for_test() const {
    std::lock_guard<std::mutex> lock(state_lock_);
    return receiver_cleanup_needed_;
}

void HciQcomBackend::set_enabled_for_test(bool enabled) {
    std::lock_guard<std::mutex> lock(state_lock_);
    enabled_ = enabled;
}

Backend *create_hci_qcom_backend() {
    static HciQcomBackend instance;
    return &instance;
}
