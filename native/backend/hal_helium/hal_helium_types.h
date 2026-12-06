#pragma once

#include <stdint.h>

#include <condition_variable>

#include "../../backend.h"
#include "../../rt_plus_context.h"
#include "../../region_profile.h"
#include "../../scan_result.h"
#include "../../startup_config.h"
#include "hal_helium_abi.h"

// Cached audio and transport flags for the Helium receiver.
struct HeliumAudioState {
    // Latest stereo/mono status reported by stereo_status_cb.
    bool stereo = true;

    // Tracks whether mode_stereo has been sent to the HAL successfully.
    bool mode_valid = false;

    // Desired stereo mode (true = stereo, false = mono).
    bool mode_stereo = true;

    // Desired weak-signal soft-mute setting.
    bool soft_mute = true;

    // Latest Slimbus audio transport state.
    bool slimbus_enabled = false;
};

// Sequential full-band scan and ordinary seek tracking state.
struct HeliumScanState {
    // True while a sequential scan is actively collecting stations.
    bool active = false;

    // True while an ordinary single-station seek is in flight.
    bool seeking = false;

    // True once scan_next_cb frequency wraps past the upper band edge.
    bool wrapped = false;

    // Lower band frequency where the current scan started, in kHz.
    int start_frequency_khz = 0;

    // Most recent frequency reported by scan_next_cb, in kHz.
    int last_frequency_khz = 0;

    // Bounded deduplicated collection of discovered station frequencies.
    ScanResultCollector stations;
};

// Active asynchronous signal-metric request type.
enum class HeliumMetricType {
    kNone,
    kSinr,
    kRmssi,
};

// Outcome of attempting to start a periodic SINR/RMSSI request.
enum class HeliumMetricRequestResult {
    kOk,
    kSkipped,
    kUnsupported,
};

// Tracks an in-flight asynchronous SINR or RMSSI request.
struct HeliumRmssiState {
    // Currently pending metric type, or kNone when idle.
    HeliumMetricType type = HeliumMetricType::kNone;

    // Monotonic timestamp when the active request was issued.
    uint64_t requested_at_ms = 0;

    // Tuned frequency in kHz when the request was issued.
    int request_frequency_khz = 0;

    // Prevents repeating the pending-request warning log.
    bool timeout_logged = false;

    // Suppresses metric requests while tuning, seeking, or disabled.
    bool paused = false;

    // Resets the active request fields to idle.
    void clear_request() {
        type = HeliumMetricType::kNone;
        requested_at_ms = 0;
        request_frequency_khz = 0;
        timeout_logged = false;
    }
};

// Complete runtime state of HalHeliumBackend, guarded by lock.
struct HeliumRuntimeState {
    explicit HeliumRuntimeState(const Logger &log) : rt_plus(log) {}

    // dlopen() handle for fm_helium.so.
    void *lib_handle = nullptr;

    // Resolved FM_HELIUM_LIB_INTERFACE pointer table.
    fm_interface_t *vendor = nullptr;

    // True after hal_init() succeeds.
    bool initialized = false;

    // True after enabled_cb arrives and before disabled_cb clears it.
    bool enabled = false;

    // enabled alone cannot describe an enable that timed out or an asynchronous
    // disable still in progress. Only disabled_cb confirms receiver cleanup.
    bool receiver_cleanup_needed = false;

    // True while STATE=OFF has been issued and disabled_cb is still pending.
    bool disable_pending = false;

    // Cached stereo, soft-mute, and Slimbus flags.
    HeliumAudioState audio;

    // Desired low-power mode flag.
    bool low_power = false;

    // Desired automatic AF jump flag.
    bool auto_af = false;

    // Selected antenna index.
    int antenna = 0;

    // Seek/scan signal threshold preset (default: weak).
    SignalThreshold signal_threshold = SignalThreshold::kWeak;

    // Active startup region profile.
    StartupRegion region = StartupRegion::kEurope;

    // Vendor region enum mapped from StartupRegion.
    int vendor_region = 0;

    // Lower band boundary in kHz.
    int lower_band_khz = 87500;

    // Upper band boundary in kHz.
    int upper_band_khz = 108000;

    // Channel spacing step in kHz.
    int spacing_khz = 100;

    // Vendor channel spacing enum mapped from spacing_khz.
    int vendor_spacing = 1;

    // De-emphasis constant for the active region.
    int emphasis = kFmEmphasis50Microseconds;

    // RDS/RBDS standard selector for the active region.
    int rds_standard = kFmRdsStandardRds;

    // Last requested or callback-reported frequency in kHz.
    int current_frequency_khz = 87500;

    // Monotonic timestamp of the last enabled_cb.
    uint64_t last_enabled_cb_ms = 0;

    // Monotonic timestamp of the last tune_cb.
    uint64_t last_tune_cb_ms = 0;

    // Monotonic timestamp of the last seek_cmpl_cb.
    uint64_t last_seek_cb_ms = 0;

    // Asynchronous SINR/RMSSI request state.
    HeliumRmssiState rmssi;

    // True when last_search_payload holds a previous station-list summary.
    bool last_search_payload_valid = false;

    // Formatted string of the previous station list for replay deduplication.
    char last_search_payload[5 * 20 + 1] = "";

    // Sequential scan collection state.
    HeliumScanState scan;

    // True when last_rt_plus holds a valid RT+ payload for deduplication.
    bool last_rt_plus_valid = false;

    // Previous raw RT+ payload bytes for deduplication.
    unsigned char last_rt_plus[15] = {};

    // True when last_ecc holds a valid ECC payload for deduplication.
    bool last_ecc_valid = false;

    // Previous raw ECC payload bytes for deduplication.
    unsigned char last_ecc[12] = {};

    RtPlusContext rt_plus;

    // Most recent backend error message for last_error().
    char last_error[128] = "";

    // Condition variable signaled by enabled_cb and disabled_cb.
    std::condition_variable cond;
};
