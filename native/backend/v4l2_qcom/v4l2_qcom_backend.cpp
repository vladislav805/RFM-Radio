#include "v4l2_qcom_backend.h"
#include "../qcom_fm_controls.h"
#include "../../ctl_server.h"
#include "../../monotonic_clock.h"
#include "../../region_profile.h"
#include "../../rmssi.h"
#include "../../system.h"

#include <algorithm>
#include <cstring>
#include <errno.h>
#include <fcntl.h>
#include <linux/videodev2.h>
#include <stdio.h>
#include <stdlib.h>
#include <sys/ioctl.h>
#include <sys/types.h>
#include <unistd.h>

namespace {

constexpr Logger kQcomLog{"qcv4l2"};
constexpr const char *kErrFailed = "ERR_FAILED";
constexpr const char *kErrAlreadyEnabled = "ERR_ALREADY_ENABLED";
constexpr const char *kErrInvalidAntenna = "ERR_UNV_ANT";
constexpr const char *kErrCantSetRegion = "ERR_CNS_REG";
constexpr const char *kIrisTransportModulePath = "/system/lib/modules/radio-iris-transport.ko";
constexpr uint64_t kMetricSettleMs = 750;
constexpr int kFirmwarePollMaxAttempts = 600;
constexpr int kDirectReadyWaitMaxAttempts = 300;
constexpr int kRtc6226TunerProbeMaxAttempts = 10;
constexpr int kLegacyReadyWaitMaxAttempts = 100;
constexpr int32_t kDefaultLegacyTunePowerLevel = 7;

// Sony production builds may deny reads of radio0/name while exposing the
// bound-driver symlink. Prefer that symlink so RTC6226 detection works there.
bool is_rtc6226_device() {
    char driver_target[256] = {};
    const ssize_t driver_length = readlink(
            "/sys/class/video4linux/radio0/device/driver",
            driver_target,
            sizeof(driver_target) - 1
    );
    if (driver_length > 0 && static_cast<size_t>(driver_length) < sizeof(driver_target)) {
        driver_target[driver_length] = '\0';
        if (std::strstr(driver_target, "rtc6226") != nullptr) {
            return true;
        }
    }

    FILE *name_file = std::fopen("/sys/class/video4linux/radio0/name", "r");
    if (name_file == nullptr) {
        return false;
    }

    char device_name[64] = {};
    const bool matched = std::fgets(device_name, sizeof(device_name), name_file) != nullptr &&
            std::strstr(device_name, "rtc6226") != nullptr;
    std::fclose(name_file);
    return matched;
}

// Bit 0 in V4L2/Qcom RDS options enabling RadioText (RT) processing.
constexpr uint8_t kRdsGroupOptionRtMask = 0x01;

// Bit 1 in V4L2/Qcom RDS options enabling Program Service (PS) processing.
constexpr uint8_t kRdsGroupOptionPsMask = 0x02;

// Bit 2 in V4L2/Qcom RDS options enabling Alternative Frequencies (AF) processing.
constexpr uint8_t kRdsGroupOptionAfMask = 0x04;

// Combined RT/PS/AF group-processing options mask (0x07).
constexpr uint8_t kRdsGroupProcOptionsMask = kRdsGroupOptionRtMask | kRdsGroupOptionPsMask | kRdsGroupOptionAfMask;

// Keep mask preserving non-option bits when updating RDSGROUP_PROC (clears bits 3..5).
constexpr uint8_t kRdsGroupProcPreserveMask = 0xC7;

// Bit shift placing kRdsGroupProcOptionsMask at bits 3..5 of RDSGROUP_PROC.
constexpr int kRdsGroupProcOptionsShift = 3;

// Bit shift placing PS_ALL enable flag at bit 4 of kV4l2QcomRdsMask.
constexpr int kRdsOptionPsAllShift = 4;

// Bit 4 enabling V4L2 CID PS_ALL mode.
constexpr int kRdsOptionPsAllBit = 1 << kRdsOptionPsAllShift;

// Composite legacy Qualcomm RDS control bitmask passed during setup.
constexpr int kV4l2QcomRdsMask = kRdsGroupProcOptionsMask | kRdsOptionPsAllBit;

constexpr size_t kPropertyValueBufferSize = 128;

// Maps frequency spacing in kHz to Qualcomm channel spacing enum.
channel_space_t map_spacing_to_vendor(int spacing_khz) {
    switch (spacing_khz) {
        case 50:
            return FM_RX_SPACE_50KHZ;
        case 200:
            return FM_RX_SPACE_200KHZ;
        case 100:
        default:
            return FM_RX_SPACE_100KHZ;
    }
}

// Checks if the Qualcomm FM patch downloader binary exists on disk.
bool has_fm_patch_downloader() {
    constexpr const char *paths[] = {
            "/system/bin/fm_qsoc_patches",
            "/vendor/bin/fm_qsoc_patches",
            "/system/xbin/fm_qsoc_patches",
    };

    for (const char *path : paths) {
        if (is_executable_file(path)) {
            return true;
        }
    }

    return false;
}

// Fills lower and upper frequency boundaries for a radio band.
void make_frequency_limit_by_band(radio_band_t band, band_limit_freq *limits) {
    switch (band) {
        case FM_RX_JAPAN_STANDARD: {
            limits->lower_limit = 76000;
            limits->upper_limit = 95000;
            break;
        }

        case FM_RX_JAPAN_WIDE: {
            limits->lower_limit = 76000;
            limits->upper_limit = 108000;
            break;
        }

        case FM_RX_US_EUROPE:
        default: {
            limits->lower_limit = 87500;
            limits->upper_limit = 108000;
            break;
        }
    }
}

}  // namespace

V4l2BootstrapMode classify_v4l2_bootstrap_mode(
        const char *fm_dl_service_state,
        bool has_patch_downloader
) {
    const bool has_fm_dl_service = (
            fm_dl_service_state != nullptr &&
            fm_dl_service_state[0] != '\0'
    );

    if (!has_fm_dl_service && !has_patch_downloader) {
        return V4l2BootstrapMode::kDirect;
    }

    return V4l2BootstrapMode::kFirmwareThenDirect;
}

V4l2BootstrapMode select_v4l2_bootstrap_mode() {
    char service[kSystemPropertyBufferSize] = {};

    read_system_property("init.svc.fm_dl", service);

    return classify_v4l2_bootstrap_mode(service, has_fm_patch_downloader());
}

V4l2QcomBackend::V4l2QcomBackend() : V4l2BackendBase(kQcomLog), rt_plus_(log) {
    fm_storage_.frequency = 0;
    fm_storage_.mute_mode = FM_RX_NO_MUTE;
    fm_storage_.stereo_type = FM_RX_STEREO;
    fm_storage_.space_type = FM_RX_SPACE_100KHZ;
    fm_storage_.band_type = FM_RX_US_EUROPE;
    fm_storage_.state = OFF;
    fm_storage_.rds.program_id = 0;
    fm_storage_.rds.program_type = 0;
    fm_storage_.rds.program_name[0] = '\0';
    fm_storage_.rds.radio_text[0] = '\0';
}

V4l2QcomBackend::~V4l2QcomBackend() {
    shutdown();
}

// Uses the kernel's bound-driver metadata to identify RTC6226 devices.
bool V4l2QcomBackend::detect_rtc6226_device() {
    return is_rtc6226_device();
}

void V4l2QcomBackend::clear_direct_init_marker() {
    if (direct_v4l2_transport_ && !write_system_property("hw.fm.init", "0")) {
        log("setup", "failed to clear hw.fm.init");
    }
}

// Checks if Bluetooth HCI transport is SMD.
bool V4l2QcomBackend::is_smd_transport_layer() {
    char buf[kPropertyValueBufferSize] = {0};
    read_system_property("ro.qualcomm.bt.hci_transport", buf);
    return std::strcmp(buf, "smd") == 0;
}

// Checks if Bluetooth chip is Rome.
bool V4l2QcomBackend::is_rome_chip() {
    char buf[kPropertyValueBufferSize] = {0};

    read_system_property("vendor.bluetooth.soc", buf);
    if (std::strcmp(buf, "rome") == 0) {
        return true;
    }

    buf[0] = '\0';
    read_system_property("qcom.bluetooth.soc", buf);
    return std::strcmp(buf, "rome") == 0;
}

// Initializes the backend and opens the device node.
bool V4l2QcomBackend::init() {
    return set_status(command_open() == FM_CMD_SUCCESS, kErrFailed);
}

// Enables the FM receiver with the given startup configuration.
bool V4l2QcomBackend::enable(const StartupConfig &config) {
    if (enabled_) {
        log("enable", "rejected: already enabled");
        return set_status(false, kErrAlreadyEnabled);
    }

    if (event_thread_started_ && !stop_event_thread()) {
        log("enable", "rejected: previous event thread still active");
        return set_status(false, kErrFailed);
    }

    if (fd_radio_ < 0 && !set_status(command_open() == FM_CMD_SUCCESS, kErrFailed)) {
        return false;
    }

    // Reception status is session-specific and must be reported on the first RTC6226 poll.
    rtc6226_reported_stereo_.store(-1);

    const RegionProfile &profile = get_region_profile(config.region);
    fm_config_data cfg_data = {
            .emphasis = static_cast<emphasis_t>(profile.emphasis),
            .spacing = map_spacing_to_vendor(config.spacing_khz),
            .antenna = static_cast<uint8_t>(config.antenna),
    };

    log("enable", "requested");
    log("setup", "runtime region_vendor=%d lower_khz=%u upper_khz=%u spacing_vendor=%d emphasis=%d rds_vendor=%d stereo=%d soft_mute=%d antenna=%d",
            profile.legacy_band,
            profile.lower_frequency_khz,
            profile.upper_frequency_khz,
            cfg_data.spacing,
            cfg_data.emphasis,
            profile.rds_standard,
            config.stereo ? 1 : 0,
            config.soft_mute ? 1 : 0,
            config.antenna);

    if (!set_status(command_prepare(&cfg_data) == FM_CMD_SUCCESS, kErrFailed)) {
        return rollback_enable();
    }

    // Driver rejects RDS_ON if the band is configured first. Keep RDS
    // setup before receiver_set_band(), then tune and unmute last.
    if (!set_status(command_setup_rds(static_cast<rds_system_t>(profile.rds_standard)) == FM_CMD_SUCCESS, kErrFailed)) {
        return rollback_enable();
    }

    if (!set_status(
            receiver_set_band(static_cast<radio_band_t>(profile.legacy_band)),
            kErrCantSetRegion
    ) || !set_stereo(config.stereo)) {
        return rollback_enable();
    }

    if (!set_auto_af(config.auto_af) ||
        !set_soft_mute(config.soft_mute) ||
        !set_frequency(config.frequency_khz)) {
        return rollback_enable();
    }

    if (!set_status(command_set_mute_mode(FM_RX_NO_MUTE) == FM_CMD_SUCCESS, kErrFailed)) {
        return rollback_enable();
    }

    log("enable", "accepted");
    enabled_ = true;
    return true;
}

// Disables the FM receiver and stops active searches.
bool V4l2QcomBackend::disable() {
    const bool accepted = command_disable() == FM_CMD_SUCCESS;

    if (accepted) {
        enabled_ = false;
        command_abandon_search();
    }

    return set_status(accepted, kErrFailed);
}

// Tunes the receiver to a specific frequency in kHz.
bool V4l2QcomBackend::set_frequency(uint32_t frequency_khz) {
    if (command_search_busy()) {
        return set_status(false, kErrFailed);
    }

    const bool accepted = command_tune_frequency(frequency_khz) == FM_CMD_SUCCESS;

    if (accepted) {
        metric_resume_at_ms_ = monotonic_ms() + kMetricSettleMs;
    }

    return set_status(accepted, kErrFailed);
}

// Moves frequency by one channel step in the requested direction.
bool V4l2QcomBackend::jump(int direction, uint32_t *new_frequency) {
    if (command_search_busy()) {
        return set_status(false, kErrFailed);
    }

    const uint32_t current_khz = command_get_tuned_frequency();
    if (current_khz == 0) {
        return set_status(false, kErrFailed);
    }

    uint32_t step_khz = 100;
    switch (fm_storage_.space_type) {
        case FM_RX_SPACE_200KHZ: step_khz = 200; break;
        case FM_RX_SPACE_100KHZ: break;
        case FM_RX_SPACE_50KHZ: step_khz = 50; break;
    }

    const uint32_t target_khz = direction >= 0 ? current_khz + step_khz : current_khz - step_khz;
    if (command_tune_frequency(target_khz) != FM_CMD_SUCCESS) {
        return set_status(false, kErrFailed);
    }

    metric_resume_at_ms_ = monotonic_ms() + kMetricSettleMs;
    if (new_frequency != nullptr) {
        // TUNE_SUCC reports the tuned frequency once the asynchronous retune completes.
        *new_frequency = target_khz;
    }
    return set_status(true, nullptr);
}

// Starts hardware seek up or down.
bool V4l2QcomBackend::seek(int direction) {
    return set_status(command_start_seek(direction >= 0 ? 1 : 0, 7), kErrFailed);
}

// Sets power mode (normal vs low power).
bool V4l2QcomBackend::set_power_mode(bool low_power) {
    if (command_search_busy()) {
        return set_status(false, kErrFailed);
    }

    log("setup", "set low_power=%d", low_power ? 1 : 0);
    return set_status(
            receiver_set_power_mode(low_power ? FM_RX_POWER_MODE_LOW : FM_RX_POWER_MODE_NORMAL),
            kErrFailed
    );
}

// Sets stereo vs mono audio reception.
bool V4l2QcomBackend::set_stereo(bool enabled) {
    log("audio", "set stereo=%d", enabled ? 1 : 0);
    return set_status(
            command_set_stereo_mode(enabled ? FM_RX_STEREO : FM_RX_MONO) == FM_CMD_SUCCESS,
            kErrFailed
    );
}

// Sets antenna type.
bool V4l2QcomBackend::set_antenna(int antenna) {
    log("setup", "set antenna=%d", antenna);
    return set_status(receiver_set_antenna(static_cast<uint8_t>(antenna)), kErrInvalidAntenna);
}

// Configures radio region, frequency bounds, and emphasis.
bool V4l2QcomBackend::set_region(StartupRegion region) {
    if (command_search_busy()) {
        return set_status(false, kErrFailed);
    }

    const RegionProfile &profile = get_region_profile(region);
    log("setup", "set region=%s", get_region_name(region));
    log("setup", "apply region_vendor=%d lower_khz=%u upper_khz=%u emphasis=%d rds_vendor=%d",
            profile.legacy_band,
            profile.lower_frequency_khz,
            profile.upper_frequency_khz,
            profile.emphasis,
            profile.rds_standard);

    if (!set_status(
            receiver_set_band(static_cast<radio_band_t>(profile.legacy_band)),
            kErrCantSetRegion
    )) {
        return false;
    }

    if (!set_status(
            receiver_set_emphasis(static_cast<emphasis_t>(profile.emphasis)),
            kErrFailed
    )) {
        return false;
    }

    if (!set_status(
            receiver_set_rds_system(static_cast<rds_system_t>(profile.rds_standard)),
            kErrFailed
    )) {
        return false;
    }

    const uint32_t current_frequency = command_get_tuned_frequency();

    if (current_frequency == 0) {
        return true;
    }

    const uint32_t target_frequency = clamp_frequency_to_region(profile, current_frequency);
    return target_frequency == current_frequency || set_frequency(target_frequency);
}

// Sets channel spacing in kHz.
bool V4l2QcomBackend::set_spacing(int spacing_khz) {
    if (command_search_busy()) {
        return set_status(false, kErrFailed);
    }

    log("setup", "set spacing_khz=%d", spacing_khz);
    return set_status(receiver_set_spacing(map_spacing_to_vendor(spacing_khz)), kErrFailed);
}

// Starts full scan across the band.
bool V4l2QcomBackend::search() {
    return set_status(command_start_scan(), kErrFailed);
}

// Cancels ongoing scan or seek operation.
bool V4l2QcomBackend::cancel_search() {
    return set_status(command_cancel_scan(), kErrFailed);
}

// Enables or disables automatic AF jump.
bool V4l2QcomBackend::set_auto_af(bool enabled) {
    log("af", "set auto=%d", enabled ? 1 : 0);
    return set_status(receiver_toggle_af_jump(enabled ? 1 : 0), kErrFailed);
}

// Enables or disables soft mute.
bool V4l2QcomBackend::set_soft_mute(bool enabled) {
    log("audio", "set soft_mute=%d", enabled ? 1 : 0);
    return set_status(set_v4l2_ctrl(kV4l2CtrlSoftMute, enabled ? 1 : 0), kErrFailed);
}

// Configures hardware notch filter (0 = auto, 1 = low, 2 = high).
bool V4l2QcomBackend::set_notch_filter(int mode) {
    if (mode < 0 || mode > 2) {
        return set_status(false, kErrFailed);
    }
    log("audio", "set notch_filter=%d", mode);
    return set_status(set_v4l2_ctrl(kV4l2CtrlSetNotchFilter, mode), kErrFailed);
}

// Toggles slimbus transport (no-op on V4L2).
bool V4l2QcomBackend::set_slimbus(bool /*enabled*/) {
    return set_status(true, nullptr);
}

// Requests signal metrics (SINR or RMSSI) from the hardware.
bool V4l2QcomBackend::request_signal_metric() {
    if (!enabled_ || fd_radio_ < 0 || command_search_busy() || monotonic_ms() < metric_resume_at_ms_) {
        return false;
    }

    // RTC6226 exposes signal strength and actual stereo reception through
    // VIDIOC_G_TUNER; the Qualcomm/Iris SINR control is not its status API.
    if (rtc6226_device_) {
        return command_publish_rmssi();
    }

    bool cleared_sinr_on_fallback = false;
    if (sinr_supported_) {
        if (command_publish_sinr()) {
            return true;
        }
        log("legacy", "SINR not supported via V4L2, falling back to RMSSI");
        sinr_supported_ = false;
        cleared_sinr_on_fallback = true;
    }

    if (command_publish_rmssi()) {
        return true;
    }

    if (cleared_sinr_on_fallback) {
        radio_state_patch_t patch = radio_state_patch_empty();
        patch.sinr = RADIO_PATCH_CLEAR_METRIC;
        send_radio_state_patch(&patch);
    }

    return false;
}

// Performs process teardown and turns off the receiver.
void V4l2QcomBackend::shutdown() {
    command_shutdown(enabled_);
    enabled_ = false;
}

// Restores state when enable sequence fails midway.
bool V4l2QcomBackend::rollback_enable() {
    enabled_ = false;
    const char *error = last_error_;

    if (command_disable() != FM_CMD_SUCCESS) {
        receiver_set_state(OFF);
    }

    stop_event_thread();
    last_error_ = error;
    return false;
}

// Opens the V4L2 device node.
bool V4l2QcomBackend::receiver_open() {
    return open_device("/dev/radio0");
}

// Closes the V4L2 device node.
void V4l2QcomBackend::receiver_close() {
    close_device();
}

// Sets the V4L2 tuner state.
bool V4l2QcomBackend::receiver_set_state(fm_tuner_state tuner_state) {
    return set_v4l2_ctrl(kV4l2CtrlState, tuner_state);
}

// Sets De-emphasis filter.
bool V4l2QcomBackend::receiver_set_emphasis(emphasis_t emp_type) {
    return set_v4l2_ctrl(kV4l2CtrlEmphasis, emp_type);
}

// Sets channel spacing.
bool V4l2QcomBackend::receiver_set_spacing(channel_space_t spacing) {
    if (!set_v4l2_ctrl(kV4l2CtrlChannelSpacing, spacing)) {
        return false;
    }

    fm_storage_.space_type = spacing;
    return true;
}

// Toggles RDS reception.
bool V4l2QcomBackend::receiver_set_rds_state(bool enable) {
    return set_v4l2_ctrl(kV4l2CtrlRdsOn, enable);
}

// Sets radio band limits and region control.
bool V4l2QcomBackend::receiver_set_band(radio_band_t band) {
    band_limit_freq limits = {};
    make_frequency_limit_by_band(band, &limits);

    if (rtc6226_device_) {
        struct v4l2_tuner tuner = {};
        tuner.index = 0;
        tuner.type = V4L2_TUNER_RADIO;

        // RTC6226 can clear tuner fields when S_TUNER receives a zeroed struct.
        // Query first, and initialize only the range fields if the driver has no range.
        if (v4l2_ioctl(fd_radio_, VIDIOC_G_TUNER, &tuner) < 0 ||
            tuner.rangelow == 0 || tuner.rangehigh == 0) {
            tuner = {};
            tuner.index = 0;
            tuner.type = V4L2_TUNER_RADIO;
        }

        tuner.rangelow = khz_to_freq(limits.lower_limit);
        tuner.rangehigh = khz_to_freq(limits.upper_limit);
        tuner.audmode = fm_storage_.stereo_type == FM_RX_STEREO
                ? V4L2_TUNER_MODE_STEREO
                : V4L2_TUNER_MODE_MONO;

        if (v4l2_ioctl(fd_radio_, VIDIOC_S_TUNER, &tuner) < 0) {
            const int saved_errno = errno;
            log("v4l2", "RTC6226 set tuner range failed, errno=%d (%s)", saved_errno, strerror(saved_errno));
            return false;
        }

        fm_storage_.band_type = band;
        return true;
    }

    // Tavarua/Iris use this private control to select their hardware region.
    struct v4l2_tuner tuner = {
            .index = 0,
            .type = V4L2_TUNER_RADIO,
            .rangelow = khz_to_freq(limits.lower_limit),
            .rangehigh = khz_to_freq(limits.upper_limit),
            .signal = 0,
    };

    if (v4l2_ioctl(fd_radio_, VIDIOC_S_TUNER, &tuner) < 0) {
        return false;
    }

    if (set_v4l2_ctrl(kV4l2CtrlRegion, band)) {
        fm_storage_.band_type = band;
        return true;
    }

    return false;
}

// Configures RDS system standard.
bool V4l2QcomBackend::receiver_set_rds_system(rds_system_t system) {
    return set_v4l2_ctrl(kV4l2CtrlRdsStandard, system);
}

// Sets active antenna.
bool V4l2QcomBackend::receiver_set_antenna(uint8_t antenna) {
    return set_v4l2_ctrl(kV4l2CtrlAntenna, antenna);
}

// Sets tuned frequency via VIDIOC_S_FREQUENCY.
bool V4l2QcomBackend::receiver_set_tuned_frequency(uint32_t frequency_khz) {
    if (fd_radio_ < 0) {
        return false;
    }

    struct v4l2_frequency freq_struct = {
            .type = V4L2_TUNER_RADIO,
            .frequency = khz_to_freq(frequency_khz),
    };

    if (v4l2_ioctl(fd_radio_, VIDIOC_S_FREQUENCY, &freq_struct) < 0) {
        const int saved_errno = errno;
        log("tune", "set frequency_khz=%d failed, errno=%d (%s)", frequency_khz, saved_errno, strerror(saved_errno));
        return false;
    }

    return true;
}

// Reads tuned frequency via VIDIOC_G_FREQUENCY.
uint32_t V4l2QcomBackend::receiver_get_tuned_frequency() {
    if (fd_radio_ < 0) {
        return 0;
    }

    struct v4l2_frequency freq_struct = {
            .type = V4L2_TUNER_RADIO,
    };

    if (v4l2_ioctl(fd_radio_, VIDIOC_G_FREQUENCY, &freq_struct) == 0) {
        return freq_to_khz(freq_struct.frequency);
    }

    const int saved_errno = errno;
    log("tune", "get frequency failed, errno=%d (%s)", saved_errno, strerror(saved_errno));
    return 0;
}

// Reads RMSSI value from VIDIOC_G_TUNER.
bool V4l2QcomBackend::receiver_get_rmssi(int *rmssi) {
    if (fd_radio_ < 0 || rmssi == nullptr) {
        return false;
    }

    struct v4l2_tuner tuner = {
            .index = 0,
            .type = V4L2_TUNER_RADIO,
    };

    if (v4l2_ioctl(fd_radio_, VIDIOC_G_TUNER, &tuner) < 0) {
        const int saved_errno = errno;
        log("metric", "get rmssi failed, errno=%d (%s)", saved_errno, strerror(saved_errno));
        return false;
    }

    *rmssi = decode_rmssi(tuner.signal);

    if (rtc6226_device_) {
        // RTC6226 reports actual stereo reception in rxsubchans. Its
        // STEREO/MONO event only mirrors the configured MPX audio mode.
        const bool stereo_available = (tuner.rxsubchans & V4L2_TUNER_SUB_STEREO) != 0;
        const int stereo_value = stereo_available ? 1 : 0;
        const int previous_stereo = rtc6226_reported_stereo_.exchange(stereo_value);
        if (previous_stereo != stereo_value) {
            radio_state_patch_t patch = radio_state_patch_empty();
            patch.stereo = stereo_value;
            send_radio_state_patch(&patch);
            log("audio", "RTC6226 receive stereo=%d rxsubchans=0x%x",
                    stereo_value,
                    tuner.rxsubchans);
        }
    }

    return true;
}

// Reads SINR value from private control.
bool V4l2QcomBackend::receiver_get_sinr(int *sinr) {
    if (fd_radio_ < 0 || sinr == nullptr) {
        return false;
    }

    int32_t val = 0;
    if (!get_v4l2_ctrl(kV4l2CtrlIrisSinr, &val)) {
        const int saved_errno = errno;
        log("metric", "get sinr failed, errno=%d (%s)", saved_errno, strerror(saved_errno));
        return false;
    }

    *sinr = static_cast<int8_t>(static_cast<unsigned char>(val));
    return true;
}

// Sets audio mute mode via standard V4L2 CID.
bool V4l2QcomBackend::receiver_set_mute_mode(mute_t mode) {
    return set_v4l2_ctrl(V4L2_CID_AUDIO_MUTE, mode);
}

// Toggles automatic AF jump.
bool V4l2QcomBackend::receiver_toggle_af_jump(uint8_t enable) {
    return set_v4l2_ctrl(kV4l2CtrlAfJump, enable);
}

// Sets power mode.
bool V4l2QcomBackend::receiver_set_power_mode(power_mode_t mode) {
    return set_v4l2_ctrl(kV4l2CtrlLowPowerMode, mode);
}

// Sets stereo/mono mode.
bool V4l2QcomBackend::receiver_set_stereo_mode(stereo_t mode) {
    if (fd_radio_ < 0) {
        return false;
    }

    struct v4l2_tuner tuner = {};
    tuner.index = 0;
    tuner.type = V4L2_TUNER_RADIO;

    if (rtc6226_device_) {
        // Preserve the RTC6226 frequency range when changing only audmode.
        if (v4l2_ioctl(fd_radio_, VIDIOC_G_TUNER, &tuner) < 0 ||
            tuner.rangelow == 0 || tuner.rangehigh == 0) {
            band_limit_freq limits = {};
            make_frequency_limit_by_band(fm_storage_.band_type, &limits);
            tuner = {};
            tuner.index = 0;
            tuner.type = V4L2_TUNER_RADIO;
            tuner.rangelow = khz_to_freq(limits.lower_limit);
            tuner.rangehigh = khz_to_freq(limits.upper_limit);
        }

        tuner.audmode = mode == FM_RX_STEREO
                ? V4L2_TUNER_MODE_STEREO
                : V4L2_TUNER_MODE_MONO;
    } else {
        // Keep the existing Tavarua/Iris ioctl behavior unchanged.
        tuner.audmode = mode;
    }

    if (v4l2_ioctl(fd_radio_, VIDIOC_S_TUNER, &tuner) < 0) {
        const int saved_errno = errno;
        log("audio", "set stereo failed, errno=%d (%s)", saved_errno, strerror(saved_errno));
        return false;
    }

    fm_storage_.stereo_type = mode;
    return true;
}

// Starts hardware frequency seek.
bool V4l2QcomBackend::receiver_search_station_seek(search_t mode, int8_t search_dir, uint8_t dwell_period) {
    log("search", "seek requested direction=%d dwell=%d", search_dir, dwell_period);

    if (fd_radio_ < 0) {
        return false;
    }

    if (!set_v4l2_ctrl(kV4l2CtrlSearchMode, mode)) {
        log("search", "set seek mode failed");
        return false;
    }

    if (!set_v4l2_ctrl(kV4l2CtrlScanDwell, dwell_period)) {
        log("search", "set scan dwell failed");
        return false;
    }

    struct v4l2_hw_freq_seek hw_seek = {
            .type = V4L2_TUNER_RADIO,
            .seek_upward = static_cast<uint32_t>(search_dir),
    };

    if (v4l2_ioctl(fd_radio_, VIDIOC_S_HW_FREQ_SEEK, &hw_seek) < 0) {
        const int saved_errno = errno;
        log("search", "seek failed, errno=%d (%s)", saved_errno, strerror(saved_errno));
        return false;
    }

    log("search", "seek direction=%d accepted", search_dir);
    return true;
}

// Requests hardware scan for station lists.
bool V4l2QcomBackend::receiver_search_station_list(fm_search_list_stations options) {
    log("search", "scan requested mode=%d direction=%d count=%d pty=%d",
            options.search_mode, options.search_dir, options.srch_list_max, options.program_type);

    if (fd_radio_ < 0) {
        return false;
    }

    if (!set_v4l2_ctrl(kV4l2CtrlSearchMode, options.search_mode)) {
        log("search", "set list scan mode failed");
        return false;
    }

    if (!set_v4l2_ctrl(kV4l2CtrlSearchCount, options.srch_list_max)) {
        log("search", "set list scan count failed");
        return false;
    }

    if (!set_v4l2_ctrl(kV4l2CtrlSearchPty, options.program_type)) {
        log("search", "set list scan PTY failed");
        return false;
    }

    struct v4l2_hw_freq_seek hwseek = {
            .type = V4L2_TUNER_RADIO,
            .seek_upward = static_cast<uint32_t>(options.search_dir),
    };

    if (v4l2_ioctl(fd_radio_, VIDIOC_S_HW_FREQ_SEEK, &hwseek) < 0) {
        const int saved_errno = errno;
        log("search", "scan failed, errno=%d (%s)", saved_errno, strerror(saved_errno));
        return false;
    }

    log("search", "scan accepted");
    return true;
}

// Cancels active hardware search.
bool V4l2QcomBackend::receiver_cancel_search() {
    return set_v4l2_ctrl(kV4l2CtrlSearchOn, 0);
}

// Opens the V4L2 device and initiates firmware bootstrap if needed.
fm_cmd_status_t V4l2QcomBackend::command_open() {
    direct_v4l2_transport_ = false;
    rtc6226_device_ = detect_rtc6226_device();
    rtc6226_read_fallback_ = false;

    // The legacy backend was already selected from /dev/radio0. If neither
    // bootstrap mechanism exists, use the stock no-firmware path. Decide this
    // before reading hw.fm.init because a killed previous direct session may
    // have left that process-external marker at 1.
    const V4l2BootstrapMode mode = select_v4l2_bootstrap_mode();

    if (rtc6226_device_) {
        // RTC6226 is a standalone I2C V4L2 tuner; Qualcomm's fm_dl bootstrap
        // belongs to the legacy Tavarua/Iris path and must not run for it.
        direct_v4l2_transport_ = true;
        log("open", "mode=direct_v4l2 reason=rtc6226_driver_detected");
    } else if (mode == V4l2BootstrapMode::kDirect) {
        direct_v4l2_transport_ = true;
        log("open", "mode=direct_v4l2 reason=fm_dl_absent");
    } else if (firmware_bootstrap_failed_) {
        direct_v4l2_transport_ = true;
        log("open", "mode=direct_v4l2 reason=previous_firmware_failed");
    } else {
        log("open", "mode=firmware_then_direct");

        // Pre-clear hw.fm.init=0 before starting fm_dl so a stale 1 from an earlier
        // session cannot satisfy the readiness poll prematurely.
        write_system_property("hw.fm.init", "0");
        write_system_property("hw.fm.mode", "normal");
        write_system_property("hw.fm.version", "0");
        write_system_property("ctl.start", "fm_dl");
        log("open", "started fm_dl with pre-cleared hw.fm.init=0");

        if (file_exists(kIrisTransportModulePath)) {
            log("open", "found %s, loading", kIrisTransportModulePath);
            char insmod_cmd[128] = {};
            snprintf(
                    insmod_cmd,
                    sizeof(insmod_cmd),
                    "insmod %s >/dev/null 2>/dev/null",
                    kIrisTransportModulePath
            );
            run_shell_command(insmod_cmd);
        }

        char value[kPropertyValueBufferSize] = {};
        int attempt = 0;
        bool init_success = false;

        for (attempt = 0; attempt < kFirmwarePollMaxAttempts; ++attempt) {
            read_system_property("hw.fm.init", value);
            if (value[0] == '1') {
                init_success = true;
                break;
            }
            sleep_us(10000);
        }

        if (!init_success) {
            log("open", "mode=firmware_failed reason=hw_fm_init_timeout attempts=%d", attempt);
            firmware_bootstrap_failed_ = true;
            direct_v4l2_transport_ = true;
            log("open", "hw.fm.init=1 never observed — continuing in direct mode");
        }
    }

    sleep_us(500000);
    log("open", "opening /dev/radio0");

    if (!receiver_open()) {
        log("open", "failed to open /dev/radio0");
        return FM_CMD_FAILURE;
    }

    sleep_us(700000);
    return FM_CMD_SUCCESS;
}

// Reads driver version capabilities and triggers patch download.
fm_cmd_status_t V4l2QcomBackend::command_prepare(fm_config_data *config_ptr) {
    char version_str[40] = {'\0'};
    struct v4l2_capability cap = {};

    log("prepare", "reading driver version");

    if (v4l2_ioctl(fd_radio_, VIDIOC_QUERYCAP, &cap) < 0) {
        log("prepare", "query capabilities failed");
        return FM_CMD_FAILURE;
    }

    log("prepare", "VIDIOC_QUERYCAP version=0x%x", cap.version);

    int ret = snprintf(version_str, sizeof(version_str), "%d", cap.version);

    if (ret >= static_cast<int>(sizeof(version_str))) {
        log("prepare", "version string overflow");
        receiver_close();
        return FM_CMD_FAILURE;
    }

    write_system_property("hw.fm.version", version_str);
    log("prepare", "hw.fm.version=%s", version_str);

    snprintf(qsoc_poweron_cmd_, sizeof(qsoc_poweron_cmd_), "fm_qsoc_patches %u 0", cap.version);
    log("prepare", "qsoc_onpath=%s", qsoc_poweron_cmd_);

    log("prepare", "completed");
    return command_setup_receiver(config_ptr);
}

// Configures initial receiver params and launches async event loop.
fm_cmd_status_t V4l2QcomBackend::command_setup_receiver(fm_config_data *ptr) {
    int thread_ret = 0;
    power_on_completed_ = false;
    if (event_thread_started_ && !stop_event_thread()) {
        return FM_CMD_FAILURE;
    }

    if (!direct_v4l2_transport_) {
        if (is_smd_transport_layer()) {
            write_system_property("ctl.start", "fm_dl");
            sleep_us(1000000);
        } else if (!is_rome_chip()) {
            if (qsoc_poweron_cmd_[0] == '\0') {
                return FM_CMD_FAILURE;
            }

            int res = run_shell_command(qsoc_poweron_cmd_);

            if (res != 0) {
                log("setup", "mode=firmware_failed reason=qsoc_patches_failed ret=%d", res);
                firmware_bootstrap_failed_ = true;
                direct_v4l2_transport_ = true;
                log("setup", "fm_qsoc_patches failed (ret=%d) — falling back to direct mode", res);
            }
        }
    }

    if (direct_v4l2_transport_) {
        if (!write_system_property("hw.fm.init", "1")) {
            log("setup", "failed to set hw.fm.init");
            return FM_CMD_FAILURE;
        }

        // Stock no-firmware libfmjni.so waits for the transport to settle
        // after publishing readiness and before starting the event listener.
        sleep_us(200000);
    }

    thread_running_ = true;

    // The newer no-firmware Qualcomm path starts a blocking event listener
    // before STATE=RX and then waits for RADIO_READY. Start it before the
    // power control here; the established legacy path keeps its old ordering.
    if (direct_v4l2_transport_) {
        event_thread_running_ = true;
        thread_ret = pthread_create(&q_event_thread_, nullptr, event_thread_stub, this);

        if (thread_ret != 0) {
            log("event", "pthread_create failed ret=%d (%s)", thread_ret, strerror(thread_ret));
            thread_running_ = false;
            event_thread_running_ = false;
            clear_direct_init_marker();
            return FM_CMD_FAILURE;
        }
        event_thread_started_ = true;
    }

    if (!receiver_set_state(RX)) {
        log("setup", "set radio state failed");
        clear_direct_init_marker();
        stop_event_thread();
        return FM_CMD_FAILURE;
    }

    if (rtc6226_device_) {
        complete_rtc6226_power_on();
    } else if (direct_v4l2_transport_) {
        int ready_attempt = 0;

        while (!power_on_completed_ && ready_attempt < kDirectReadyWaitMaxAttempts) {
            sleep_us(10000);
            ++ready_attempt;
        }

        if (!power_on_completed_) {
            log("setup", "RADIO_READY timeout mode=direct attempts=%d state=%d", ready_attempt, fm_storage_.state);
            clear_direct_init_marker();
            return FM_CMD_FAILURE;
        }
    } else {
        const bool power_level_ok = set_v4l2_ctrl(V4L2_CID_TUNE_POWER_LEVEL, kDefaultLegacyTunePowerLevel);
        log("setup", "quirk tune_power_level=%d ok=%d", kDefaultLegacyTunePowerLevel, power_level_ok ? 1 : 0);

        struct v4l2_tuner probe_tuner = {
                .index = 0,
                .type = V4L2_TUNER_RADIO,
        };
        const bool probe_ok = v4l2_ioctl(fd_radio_.load(), VIDIOC_G_TUNER, &probe_tuner) == 0;
        log("setup", "quirk g_tuner_probe ok=%d rangelow=%u rangehigh=%u",
                probe_ok ? 1 : 0,
                probe_tuner.rangelow,
                probe_tuner.rangehigh);
    }

    if (!receiver_set_mute_mode(FM_RX_MUTE_BOTH)) {
        log("setup", "failed to mute receiver during setup");
        return FM_CMD_FAILURE;
    }

    log("setup", "emphasis=%d", ptr->emphasis);
    if (!receiver_set_emphasis(ptr->emphasis)) {
        log("setup", "failed to change emphasis");
        return FM_CMD_FAILURE;
    }

    log("setup", "spacing=%d", ptr->spacing);
    if (!receiver_set_spacing(ptr->spacing)) {
        log("setup", "failed to change channel spacing");
        return FM_CMD_FAILURE;
    }

    if (!receiver_set_antenna(ptr->antenna)) {
        log("setup", "failed to change antenna");
        return FM_CMD_FAILURE;
    }

    if (!direct_v4l2_transport_) {
        event_thread_running_ = true;
        thread_ret = pthread_create(&q_event_thread_, nullptr, event_thread_stub, this);

        if (thread_ret != 0) {
            log("event", "pthread_create failed ret=%d (%s)", thread_ret, strerror(thread_ret));
            thread_running_ = false;
            event_thread_running_ = false;
            return FM_CMD_FAILURE;
        }
        event_thread_started_ = true;

        int ready_attempt = 0;
        while (!power_on_completed_ && ready_attempt < kLegacyReadyWaitMaxAttempts) {
            sleep_us(10000);
            ++ready_attempt;
        }

        if (power_on_completed_) {
            log("setup", "RADIO_READY observed mode=firmware attempts=%d", ready_attempt);
        } else {
            log("setup", "RADIO_READY timeout mode=firmware attempts=%d — continuing (non-fatal)", ready_attempt);
            power_on_completed_ = true;
        }
    }

    return FM_CMD_SUCCESS;
}

// Completes startup for RTC6226, which does not use Qualcomm RADIO_READY events.
void V4l2QcomBackend::complete_rtc6226_power_on() {
    struct v4l2_tuner tuner = {};
    tuner.index = 0;
    tuner.type = V4L2_TUNER_RADIO;

    bool tuner_ioctl_ok = false;
    int last_ioctl_errno = 0;
    int probe_attempts = 0;

    // G_TUNER is only a best-effort probe: some RTC6226 drivers do not
    // implement it, and a zero signal level is valid when no station is tuned.
    // A successful query may enqueue a driver event, so never poll after success.
    for (int attempt = 0; attempt < kRtc6226TunerProbeMaxAttempts; ++attempt) {
        probe_attempts = attempt + 1;
        if (v4l2_ioctl(fd_radio_.load(), VIDIOC_G_TUNER, &tuner) == 0) {
            tuner_ioctl_ok = true;
            break;
        }

        last_ioctl_errno = errno;
        if (last_ioctl_errno == ENOTTY || last_ioctl_errno == EOPNOTSUPP) {
            break;
        }

        if (attempt + 1 < kRtc6226TunerProbeMaxAttempts) {
            sleep_us(10000);
        }
    }

    log("setup", "RTC6226 tuner probe ioctl_ok=%d attempts=%d signal=%u last_errno=%d; continuing",
            tuner_ioctl_ok ? 1 : 0,
            probe_attempts,
            tuner.signal,
            last_ioctl_errno);

    // RTC6226 startup is complete once RX has been requested; do not wait
    // for the Qualcomm-specific RADIO_READY event.
    fm_storage_.state = RX;
    power_on_completed_ = true;
}

// Configures RDS/RBDS group masks and raw buffers.
fm_cmd_status_t V4l2QcomBackend::command_setup_rds(rds_system_t system) {
    if (!receiver_set_rds_state(system != FM_RX_NO_RDS_SYSTEM) ||
        !receiver_set_rds_system(system)) {
        log("rds", "failed to setup RDS state or system");
        return FM_CMD_FAILURE;
    }

    log("rds", "system=%d", system);

    if (system != FM_RX_NO_RDS_SYSTEM) {
        // Qualcomm's legacy V4L2 path packs RT/PS/AF options into
        // RDSGROUP_PROC. RT+/ERT discovery starts from group 3A below; when
        // the driver discovers an ODA carrier it sends NEW_ODA and expects
        // userspace to set RDSGROUP_MASK again so it can OR in that carrier.
        int32_t group_proc = 0;
        if (!get_v4l2_ctrl(kV4l2CtrlRdsGroupProc, &group_proc)) {
            group_proc = 0;
        }

        // Set RT/PS/AF in both shifted (bits 3..5) and unshifted (bits 0..2)
        // positions: newer radio-iris kernels (e.g. Redmi 4A 4.9) check bits 0..2
        // while older drivers check bits 3..5.
        uint8_t rds_group_mask = static_cast<uint8_t>(group_proc);
        rds_group_mask &= kRdsGroupProcPreserveMask;
        rds_group_mask |= (kRdsGroupProcOptionsMask << kRdsGroupProcOptionsShift) | kRdsGroupProcOptionsMask;

        log("rds", "set group options=0x%x", rds_group_mask);
        if (!set_v4l2_ctrl(kV4l2CtrlRdsGroupProc, rds_group_mask)) {
            log("rds", "failed to change RDS group options");
            return FM_CMD_FAILURE;
        }

        log("rds", "set raw group mask=0x%x", kV4l2QcomRdsRawGroupMask);
        if (!set_v4l2_ctrl(kV4l2CtrlRdsGroupMask, kV4l2QcomRdsRawGroupMask)) {
            log("rds", "failed to change raw RDS group mask");
            return FM_CMD_FAILURE;
        }

        log("rds", "set raw data buffer=1");
        if (!set_v4l2_ctrl(kV4l2CtrlRdsDataBuffer, 1)) {
            log("rds", "failed to change raw RDS data buffer");
            return FM_CMD_FAILURE;
        }

        const uint32_t ps_all = (kV4l2QcomRdsMask & kRdsOptionPsAllBit) >> kRdsOptionPsAllShift;
        log("rds", "set ps all=0x%x", ps_all);
        if (!set_v4l2_ctrl(kV4l2CtrlPsAll, ps_all)) {
            log("rds", "failed to change ps all");
            return FM_CMD_FAILURE;
        }
    }

    return FM_CMD_SUCCESS;
}

// Sets radio state to OFF and stops patch downloader.
fm_cmd_status_t V4l2QcomBackend::command_disable() {
    log("disable", "requested");

    if (!power_on_completed_) {
        log("disable", "already disabled");
        return FM_CMD_FAILURE;
    }

    log("disable", "setting radio state off");

    if (!receiver_set_state(OFF)) {
        log("disable", "set radio state off failed");
        return FM_CMD_FAILURE;
    }

    if (!direct_v4l2_transport_) {
        write_system_property("ctl.stop", "fm_dl");
    } else {
        clear_direct_init_marker();
    }

    log("disable", "accepted");
    return FM_CMD_SUCCESS;
}

// Shuts down the backend and closes open handles.
void V4l2QcomBackend::command_shutdown(bool disable_receiver) {
    log("shutdown", "requested disable_receiver=%d", disable_receiver ? 1 : 0);
    command_abandon_search();

    if (disable_receiver && !receiver_set_state(OFF)) {
        log("shutdown", "failed to set radio state off");
    }

    if (!direct_v4l2_transport_) {
        write_system_property("ctl.stop", "fm_dl");
    } else {
        clear_direct_init_marker();
    }

    stop_event_thread();
    log("shutdown", "completed");
}

// Tunes to a target frequency.
fm_cmd_status_t V4l2QcomBackend::command_tune_frequency(uint32_t frequency) {
    log("tune", "request frequency_khz=%d", frequency);

    {
        std::lock_guard<std::mutex> lock(state_lock_);
        legacy_scan_.on_tune_requested();
    }

    if (!receiver_set_tuned_frequency(frequency)) {
        std::lock_guard<std::mutex> lock(state_lock_);
        legacy_scan_.tune_failed();
        log("tune", "request frequency_khz=%d failed", frequency);
        return FM_CMD_FAILURE;
    }

    log("tune", "request frequency_khz=%d accepted", frequency);
    return FM_CMD_SUCCESS;
}

// Returns current frequency in kHz.
uint32_t V4l2QcomBackend::command_get_tuned_frequency() {
    return receiver_get_tuned_frequency();
}

// Reads and publishes SINR signal quality metric.
bool V4l2QcomBackend::command_publish_sinr() {
    int sinr = 0;

    if (!receiver_get_sinr(&sinr)) {
        return false;
    }

    log("metric", "sinr=%d", sinr);
    radio_state_patch_t patch = radio_state_patch_empty();
    patch.sinr = sinr;
    patch.rmssi = RADIO_PATCH_CLEAR_METRIC;
    send_radio_state_patch(&patch);
    return true;
}

// Reads and publishes RMSSI signal strength metric.
bool V4l2QcomBackend::command_publish_rmssi() {
    int rmssi = 0;

    if (!receiver_get_rmssi(&rmssi)) {
        return false;
    }

    log("metric", "rmssi=%d", rmssi);
    radio_state_patch_t patch = radio_state_patch_empty();
    patch.rmssi = rmssi;
    patch.sinr = RADIO_PATCH_CLEAR_METRIC;
    send_radio_state_patch(&patch);
    return true;
}

// Starts full band scan.
bool V4l2QcomBackend::command_start_scan() {
    bool started = false;
    {
        std::lock_guard<std::mutex> lock(state_lock_);
        started = legacy_scan_.start();
    }

    if (!started) {
        log("search", "scan rejected because another scan is active");
        return false;
    }

    band_limit_freq limits = {};
    make_frequency_limit_by_band(fm_storage_.band_type, &limits);
    log("search", "scan start frequency_khz=%d", limits.lower_limit);

    if (command_tune_frequency(limits.lower_limit) != FM_CMD_SUCCESS) {
        std::lock_guard<std::mutex> lock(state_lock_);
        legacy_scan_.start_failed();
        return false;
    }

    log("search", "scan requested mode=%d direction=%d dwell=%d", SCAN, 1, 1);

    if (receiver_search_station_seek(SCAN, 1, 1)) {
        return true;
    }

    std::lock_guard<std::mutex> lock(state_lock_);
    legacy_scan_.start_failed();
    return false;
}

// Starts single seek operation.
bool V4l2QcomBackend::command_start_seek(int8_t direction, uint8_t dwell_period) {
    bool reserved = false;
    {
        std::lock_guard<std::mutex> lock(state_lock_);
        reserved = legacy_scan_.begin_seek();
    }

    if (!reserved) {
        log("search", "seek rejected because another search is active");
        return false;
    }

    if (receiver_search_station_seek(SEEK, direction, dwell_period)) {
        bool started = false;
        bool seek_completed = false;
        {
            std::lock_guard<std::mutex> lock(state_lock_);
            started = legacy_scan_.start_seek(&seek_completed);
        }
        if (seek_completed) {
            send_native_event("seek_done");
            command_publish_sinr() || command_publish_rmssi();
        }
        return started;
    }

    std::lock_guard<std::mutex> lock(state_lock_);
    legacy_scan_.seek_failed();
    return false;
}

// Cancels active search or scan.
bool V4l2QcomBackend::command_cancel_scan() {
    bool cancelling = false;
    {
        std::lock_guard<std::mutex> lock(state_lock_);
        cancelling = legacy_scan_.begin_cancel();
    }

    log("search", "cancel requested");

    if (receiver_cancel_search()) {
        return true;
    }

    if (cancelling) {
        std::lock_guard<std::mutex> lock(state_lock_);
        legacy_scan_.cancel_failed();
    }

    return false;
}

// Returns true if a search operation is in progress.
bool V4l2QcomBackend::command_search_busy() {
    std::lock_guard<std::mutex> lock(state_lock_);
    return legacy_scan_.busy();
}

// Abandons current search and resets scan state.
void V4l2QcomBackend::command_abandon_search() {
    std::lock_guard<std::mutex> lock(state_lock_);
    legacy_scan_.reset();
}

// Sets audio mute mode.
fm_cmd_status_t V4l2QcomBackend::command_set_mute_mode(mute_t mode) {
    if (receiver_set_mute_mode(mode)) {
        log("audio", "set mute=%d accepted", mode);
        return FM_CMD_SUCCESS;
    }

    return FM_CMD_FAILURE;
}

// Sets stereo reception mode.
fm_cmd_status_t V4l2QcomBackend::command_set_stereo_mode(stereo_t is_stereo) {
    return receiver_set_stereo_mode(is_stereo) ? FM_CMD_SUCCESS : FM_CMD_FAILURE;
}

// Factory function.
Backend *create_v4l2_qcom_backend() {
    static V4l2QcomBackend backend;
    return &backend;
}
