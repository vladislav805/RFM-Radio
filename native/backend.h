#pragma once

#include <stdint.h>

#include <mutex>
#include <string_view>

#include "startup_config.h"
#include "backend_log.h"

enum class BackendKind {
    kNone = 0,
    kV4l2Qcom,
    kV4l2Rtc6226,
    kV4l2Exynos,
    kHciQcom,
};

// Seek/scan sensitivity presets exposed by the native command protocol.
enum class SignalThreshold {
    kVeryWeak,
    kWeak,
    kStrong,
    kVeryStrong,
};

// Seek/scan threshold tuning values for one sensitivity preset level.
struct SignalThresholdPreset {
    int qcom_signal_level;
    int sinr_threshold_db;
    int rtc6226_rssi_dbuv;
    int s610_rssi_dbm;
};

inline bool parse_signal_threshold_name(std::string_view value, SignalThreshold *out) {
    if (out == nullptr) {
        return false;
    }
    if (value == "very_weak") {
        *out = SignalThreshold::kVeryWeak;
        return true;
    }
    if (value == "weak") {
        *out = SignalThreshold::kWeak;
        return true;
    }
    if (value == "strong") {
        *out = SignalThreshold::kStrong;
        return true;
    }
    if (value == "very_strong") {
        *out = SignalThreshold::kVeryStrong;
        return true;
    }
    return false;
}

inline const char *signal_threshold_name(SignalThreshold threshold) {
    switch (threshold) {
        case SignalThreshold::kVeryWeak: {
            return "very_weak";
        }

        case SignalThreshold::kWeak: {
            return "weak";
        }

        case SignalThreshold::kStrong: {
            return "strong";
        }

        case SignalThreshold::kVeryStrong: {
            return "very_strong";
        }
    }

    return "weak";
}

// Maps seek sensitivity preset to backend-specific hardware thresholds.
inline SignalThresholdPreset resolve_signal_threshold_preset(SignalThreshold threshold) {
    switch (threshold) {
        case SignalThreshold::kVeryWeak: {
            return {
                    .qcom_signal_level = 0,
                    .sinr_threshold_db = 0,
                    .rtc6226_rssi_dbuv = 4,
                    .s610_rssi_dbm = -105,
            };
        }

        case SignalThreshold::kStrong: {
            return {
                    .qcom_signal_level = 2,
                    .sinr_threshold_db = 8,
                    .rtc6226_rssi_dbuv = 16,
                    .s610_rssi_dbm = -96,
            };
        }

        case SignalThreshold::kVeryStrong: {
            return {
                    .qcom_signal_level = 3,
                    .sinr_threshold_db = 16,
                    .rtc6226_rssi_dbuv = 24,
                    .s610_rssi_dbm = -90,
            };
        }

        case SignalThreshold::kWeak:
        default: {
            return {
                    .qcom_signal_level = 1,
                    .sinr_threshold_db = 3,
                    .rtc6226_rssi_dbuv = 8,
                    .s610_rssi_dbm = -100,
            };
        }
    }
}

class Backend {
public:
    virtual ~Backend() = default;

    virtual BackendKind kind() const = 0;
    virtual bool init() = 0;
    virtual bool enable(const StartupConfig &config) = 0;
    virtual bool disable() = 0;
    virtual bool set_frequency(uint32_t frequency_khz) = 0;
    virtual bool jump(int direction, uint32_t *new_frequency) = 0;
    virtual bool seek(int direction) = 0;
    virtual bool set_power_mode(bool low_power) = 0;
    virtual bool set_stereo(bool enabled) = 0;
    virtual bool set_volume(int /*volume*/) { return true; }
    virtual bool set_antenna(int antenna) = 0;
    virtual bool set_region(StartupRegion region) = 0;
    virtual bool set_spacing(int spacing_khz) = 0;
    virtual bool search() = 0;
    virtual bool cancel_search() = 0;
    virtual bool set_auto_af(bool enabled) = 0;
    virtual bool set_soft_mute(bool enabled) = 0;
    virtual bool set_notch_filter(int mode) = 0;
    virtual bool set_signal_threshold(SignalThreshold threshold) = 0;
    virtual bool set_slimbus(bool enabled) = 0;
    virtual bool request_signal_metric() = 0;
    virtual void shutdown() = 0;
    virtual const char *last_error() const = 0;

protected:
    explicit Backend(const Logger &logger) : log(logger) {}

    const Logger &log;

    // Shared mutex protecting backend state across command and callback/event threads.
    mutable std::mutex state_lock_;
};
