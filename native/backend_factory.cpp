#include "backend_factory.h"

#include <atomic>
#include <cctype>
#include <cstdio>
#include <fstream>
#include <string>
#include <unistd.h>

Backend *create_v4l2_qcom_backend();
Backend *create_v4l2_rtc6226_backend();
Backend *create_v4l2_exynos_backend();
Backend *create_hci_qcom_backend();

namespace {

constexpr const char *kSysfsRadio0NamePath = "/sys/class/video4linux/radio0/name";
constexpr const char *kSysfsRadio0DriverLinkPath = "/sys/class/video4linux/radio0/device/driver";

constexpr const char *kFmHciPaths[] = {
        "/system_ext/lib64/libfm-hci.so",
        "/system_ext/lib/libfm-hci.so",
        "/vendor/lib64/libfm-hci.so",
        "/vendor/lib/libfm-hci.so",
        "/system/vendor/lib64/libfm-hci.so",
        "/system/vendor/lib/libfm-hci.so",
        "/odm/lib64/libfm-hci.so",
        "/odm/lib/libfm-hci.so",
        "/system/lib64/libfm-hci.so",
        "/system/lib/libfm-hci.so",
};

std::string to_lower_ascii(std::string_view input) {
    std::string lowered(input);
    for (char &ch : lowered) {
        ch = static_cast<char>(std::tolower(static_cast<unsigned char>(ch)));
    }
    return lowered;
}

std::optional<std::string> read_sysfs_radio0_name() {
    std::ifstream file(kSysfsRadio0NamePath);
    if (!file.is_open()) {
        return std::nullopt;
    }

    std::string line;
    if (!std::getline(file, line)) {
        return std::string();
    }

    while (
            !line.empty() &&
            (line.back() == '\r' || line.back() == '\n' || line.back() == ' ' || line.back() == '\t')
    ) {
        line.pop_back();
    }

    return line;
}

// Sony production builds may deny reads of radio0/name while exposing the
// bound-driver symlink. Read it so RTC6226 detection works there.
std::optional<std::string> read_sysfs_radio0_driver_link() {
    char driver_target[256] = {};
    const ssize_t driver_length = readlink(
            kSysfsRadio0DriverLinkPath,
            driver_target,
            sizeof(driver_target) - 1
    );
    if (
            driver_length <= 0 ||
            static_cast<size_t>(driver_length) >= sizeof(driver_target)
    ) {
        return std::nullopt;
    }

    driver_target[driver_length] = '\0';
    return std::string(driver_target);
}

}  // namespace

// Matches Qualcomm V4L2 driver families ("iris", "tavarua") by allowlist.
bool is_qualcomm_v4l2_driver_name(std::string_view name) {
    if (name.empty()) {
        return false;
    }

    const std::string lowered = to_lower_ascii(name);
    return (
            lowered.find("iris") != std::string::npos ||
            lowered.find("tavarua") != std::string::npos
    );
}

// Matches Richwave RTC6226 V4L2 driver names and bound-driver symlinks.
bool is_rtc6226_driver_name(std::string_view name) {
    if (name.empty()) {
        return false;
    }

    return to_lower_ascii(name).find("rtc6226") != std::string::npos;
}

// Matches Samsung Exynos S610 FM driver ("s610-radio").
bool is_samsung_s610_driver_name(std::string_view name) {
    if (name.empty()) {
        return false;
    }

    return to_lower_ascii(name).find("s610") != std::string::npos;
}

BackendKind classify_backend_kind(
        std::optional<std::string_view> v4l2_driver_name,
        bool has_dev_radio0,
        bool has_fm_hci_lib
) {
    if (v4l2_driver_name.has_value()) {
        if (has_dev_radio0 && is_rtc6226_driver_name(*v4l2_driver_name)) {
            return BackendKind::kV4l2Rtc6226;
        }
        if (has_dev_radio0 && is_qualcomm_v4l2_driver_name(*v4l2_driver_name)) {
            return BackendKind::kV4l2Qcom;
        }
        if (has_dev_radio0 && is_samsung_s610_driver_name(*v4l2_driver_name)) {
            return BackendKind::kV4l2Exynos;
        }
        return has_fm_hci_lib ? BackendKind::kHciQcom : BackendKind::kNone;
    }

    // Legacy compatibility fallback when the sysfs name node is absent.
    if (has_dev_radio0) {
        return BackendKind::kV4l2Qcom;
    }

    return has_fm_hci_lib ? BackendKind::kHciQcom : BackendKind::kNone;
}

bool has_fm_hci() {
    for (const char *path : kFmHciPaths) {
        if (access(path, F_OK) == 0) {
            return true;
        }
    }

    return false;
}

const char *backend_kind_name(const BackendKind kind) {
    switch (kind) {
        case BackendKind::kV4l2Qcom:
            return "v4l2_qcom";
        case BackendKind::kV4l2Rtc6226:
            return "v4l2_rtc6226";
        case BackendKind::kV4l2Exynos:
            return "v4l2_exynos";
        case BackendKind::kHciQcom:
            return "hci_qcom";
        case BackendKind::kNone:
        default:
            return "none";
    }
}

BackendKind detect_backend_kind() {
    static std::atomic<bool> logged{false};
    const std::optional<std::string> driver_link = read_sysfs_radio0_driver_link();
    const std::optional<std::string> sysfs_name = read_sysfs_radio0_name();
    const bool has_radio0 = access("/dev/radio0", F_OK) == 0;
    const bool has_fm_hci_lib = has_fm_hci();

    std::optional<std::string_view> detected_name;
    if (driver_link.has_value() && is_rtc6226_driver_name(*driver_link)) {
        detected_name = *driver_link;
    } else if (sysfs_name.has_value()) {
        detected_name = *sysfs_name;
    }

    const BackendKind kind = classify_backend_kind(
            detected_name,
            has_radio0,
            has_fm_hci_lib
    );

    if (!logged.exchange(true)) {
        std::fprintf(
                stderr,
                "drv/detect : sysfs=%d v4l2_name=\"%s\" driver_link=\"%s\" radio0=%d fm_hci=%d -> kind=%d\n",
                sysfs_name.has_value() ? 1 : 0,
                sysfs_name.has_value() ? sysfs_name->c_str() : "<absent>",
                driver_link.has_value() ? driver_link->c_str() : "<absent>",
                has_radio0 ? 1 : 0,
                has_fm_hci_lib ? 1 : 0,
                static_cast<int>(kind)
        );
    }

    return kind;
}

Backend *create_backend(const BackendKind kind) {
    switch (kind) {
        case BackendKind::kV4l2Exynos: {
            return create_v4l2_exynos_backend();
        }

        case BackendKind::kV4l2Qcom: {
            return create_v4l2_qcom_backend();
        }

        case BackendKind::kV4l2Rtc6226: {
            return create_v4l2_rtc6226_backend();
        }

        case BackendKind::kHciQcom: {
            return create_hci_qcom_backend();
        }

        case BackendKind::kNone:
        default: {
            return nullptr;
        }
    }
}

Backend *create_detected_backend() {
    return create_backend(detect_backend_kind());
}
