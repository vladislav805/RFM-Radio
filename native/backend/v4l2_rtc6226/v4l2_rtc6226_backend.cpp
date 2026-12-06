#include "v4l2_rtc6226_backend.h"
#include "../qcom_fm_controls.h"
#include "../../ctl_server.h"
#include "../../region_profile.h"
#include "../../rmssi.h"

#include <cstdio>
#include <cstring>
#include <errno.h>
#include <linux/videodev2.h>
#include <unistd.h>

namespace {

constexpr Logger kRtc6226Log{"rtc6226"};
constexpr const char *kErrFailed = "ERR_FAILED";
constexpr int kRtc6226TunerProbeMaxAttempts = 10;
constexpr uint32_t kRtc6226MaxReadBytes = 256;

// RTC6226 read() uses the syscall count as a FIFO selector, not a byte limit.
bool is_rtc6226_read_fifo_supported(int index) {
    switch (index) {
        case kTavaruaBufEvents:
        case kTavaruaBufRtRds:
        case kTavaruaBufPsRds:
        case kTavaruaBufRawRds:
        case kTavaruaBufAfList:
        case kTavaruaBufRtPlus:
        case kTavaruaBufErt:
            return true;
        default:
            return false;
    }
}

}  // namespace

V4l2Rtc6226Backend::V4l2Rtc6226Backend() : V4l2QcomBackend(kRtc6226Log) {
}

bool V4l2Rtc6226Backend::enable(const StartupConfig &config) {
    // Reception status is session-specific and must be reported on the first RTC6226 poll.
    reported_stereo_.store(-1);
    return V4l2QcomBackend::enable(config);
}

// RTC6226 V4L2_CID_PRIVATE_RTC6226_SIGNAL_TH writes SEEKCFG1[11:8] = rssi / 4
// (4 dBuV step, range 0..60 dBuV, driver DEFAULT_RSSI_TH = 8 dBuV).
bool V4l2Rtc6226Backend::set_signal_threshold(SignalThreshold threshold) {
    const SignalThresholdPreset preset = resolve_signal_threshold_preset(threshold);
    log(
            "search",
            "set signal_threshold=%s rssi_dbuv=%d",
            signal_threshold_name(threshold),
            preset.rtc6226_rssi_dbuv
    );
    return set_status(set_v4l2_ctrl(kV4l2CtrlSignalThreshold, preset.rtc6226_rssi_dbuv), kErrFailed);
}

// RTC6226 exposes signal strength and actual stereo reception through
// VIDIOC_G_TUNER; the Qualcomm/Iris SINR control is not its status API.
bool V4l2Rtc6226Backend::request_signal_metric() {
    if (!can_request_signal_metric()) {
        return false;
    }

    return command_publish_rmssi();
}

// Reads one RTC6226 FIFO using the driver's count-as-selector read() ABI.
ssize_t V4l2Rtc6226Backend::read_device(int fd, void *buffer, size_t /*buffer_size*/, int fifo_index) {
    return ::read(fd, buffer, static_cast<size_t>(fifo_index));
}

// RTC6226 is a standalone I2C V4L2 tuner; Qualcomm's fm_dl bootstrap
// belongs to the legacy Tavarua/Iris path and must not run for it.
bool V4l2Rtc6226Backend::should_use_direct_transport_on_open() {
    read_fallback_ = false;
    log("open", "mode=direct_v4l2 reason=rtc6226_driver_detected");
    return true;
}

// Completes startup for RTC6226, which does not wait on Qualcomm RADIO_READY events.
bool V4l2Rtc6226Backend::wait_for_power_on_ready() {
    struct v4l2_tuner tuner = {
            .index = 0,
            .type = V4L2_TUNER_RADIO,
    };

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

    log(
            "setup",
            "RTC6226 tuner probe ioctl_ok=%d attempts=%d signal=%u last_errno=%d; continuing",
            tuner_ioctl_ok ? 1 : 0,
            probe_attempts,
            tuner.signal,
            last_ioctl_errno
    );

    fm_storage_.state = RX;
    power_on_completed_ = true;
    return true;
}

// Updates the RTC6226 band limits while preserving the configured audmode.
bool V4l2Rtc6226Backend::receiver_set_band(StartupRegion region) {
    const RegionProfile &profile = get_region_profile(region);

    struct v4l2_tuner tuner = {
            .index = 0,
            .type = V4L2_TUNER_RADIO,
            .rangelow = khz_to_freq(profile.lower_frequency_khz),
            .rangehigh = khz_to_freq(profile.upper_frequency_khz),
            .audmode = fm_storage_.stereo_type == FM_RX_STEREO
                    ? static_cast<uint32_t>(V4L2_TUNER_MODE_STEREO)
                    : static_cast<uint32_t>(V4L2_TUNER_MODE_MONO),
    };

    if (v4l2_ioctl(fd_radio_, VIDIOC_S_TUNER, &tuner) < 0) {
        const int saved_errno = errno;
        log("v4l2", "RTC6226 set tuner range failed, errno=%d (%s)", saved_errno, strerror(saved_errno));
        return false;
    }

    current_region_ = region;
    return true;
}

// Reads RMSSI and publishes actual stereo reception from rxsubchans on change.
bool V4l2Rtc6226Backend::receiver_get_rmssi(int *rmssi) {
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

    // RTC6226 reports actual stereo reception in rxsubchans. Its
    // STEREO/MONO event only mirrors the configured MPX audio mode.
    const bool stereo_available = (tuner.rxsubchans & V4L2_TUNER_SUB_STEREO) != 0;
    const int stereo_value = stereo_available ? 1 : 0;
    const int previous_stereo = reported_stereo_.exchange(stereo_value);

    if (previous_stereo != stereo_value) {
        radio_state_patch_t patch = radio_state_patch_empty();
        patch.stereo = stereo_value;
        send_radio_state_patch(&patch);
        log(
                "audio",
                "RTC6226 receive stereo=%d rxsubchans=0x%x",
                stereo_value,
                tuner.rxsubchans
        );
    }

    return true;
}

// Preserves the RTC6226 frequency range when changing only audmode.
bool V4l2Rtc6226Backend::receiver_set_stereo_mode(stereo_t mode) {
    if (fd_radio_ < 0) {
        return false;
    }

    struct v4l2_tuner tuner = {
            .index = 0,
            .type = V4L2_TUNER_RADIO,
    };

    if (
            v4l2_ioctl(fd_radio_, VIDIOC_G_TUNER, &tuner) < 0 ||
            tuner.rangelow == 0 ||
            tuner.rangehigh == 0
    ) {
        const RegionProfile &profile = get_region_profile(current_region_);
        tuner.rangelow = khz_to_freq(profile.lower_frequency_khz);
        tuner.rangehigh = khz_to_freq(profile.upper_frequency_khz);
    }

    tuner.audmode = mode == FM_RX_STEREO
            ? V4L2_TUNER_MODE_STEREO
            : V4L2_TUNER_MODE_MONO;

    if (v4l2_ioctl(fd_radio_, VIDIOC_S_TUNER, &tuner) < 0) {
        const int saved_errno = errno;
        log("audio", "set stereo failed, errno=%d (%s)", saved_errno, strerror(saved_errno));
        return false;
    }

    fm_storage_.stereo_type = mode;
    return true;
}

// Switches from VIDIOC_DQBUF to RTC6226's FIFO-indexed read() ABI on ENOTTY.
int32_t V4l2Rtc6226Backend::read_buffer(uint8_t *buf, uint32_t buffer_size, int index) {
    const int fd = fd_radio_.load();
    if (fd < 0 || buf == nullptr || buffer_size == 0) {
        return -1;
    }

    if (index == kTavaruaBufEvents && !thread_running_) {
        errno = EINTR;
        return -1;
    }

    if (!is_rtc6226_read_fifo_supported(index)) {
        // In particular, SearchList is FIFO 0. read(fd, ..., 0) is rejected by VFS
        // before the driver can inspect its FIFO selector, so do not fake support.
        errno = EOPNOTSUPP;
        log("v4l2", "RTC6226 FIFO index=%d is unsupported by read() transport", index);
        return -1;
    }

    if (!read_fallback_) {
        const int32_t dqbuf_bytes = V4l2QcomBackend::read_buffer(buf, buffer_size, index);
        if (dqbuf_bytes >= 0) {
            return dqbuf_bytes;
        }

        const int saved_errno = errno;
        if (saved_errno != ENOTTY) {
            errno = saved_errno;
            return -1;
        }

        read_fallback_ = true;
        log("v4l2", "VIDIOC_DQBUF returned ENOTTY; using RTC6226 FIFO read() transport");
    }

    // The driver can copy up to STD_BUF_SIZE (256 bytes) regardless of the FIFO
    // selector passed as count. Never pass a smaller caller-owned stack buffer.
    uint8_t staging[kRtc6226MaxReadBytes] = {};

    // RTC6226 poll() watches the raw RDS ring, not the event FIFO.
    // read(EVENTS) waits on the driver's separate event_queue, so read it
    // directly instead of polling an unrelated queue first.
    const ssize_t bytes = read_device(fd, staging, sizeof(staging), index);
    if (bytes < 0) {
        const int saved_errno = errno;
        if (saved_errno == EAGAIN || saved_errno == EWOULDBLOCK || saved_errno == EINTR) {
            return 0;
        }

        errno = saved_errno;
        log(
                "v4l2",
                "RTC6226 FIFO read index=%d failed, errno=%d (%s)",
                index,
                saved_errno,
                strerror(saved_errno)
        );
        return -1;
    }

    if (bytes == 0) {
        return 0;
    }

    if (
            static_cast<size_t>(bytes) > sizeof(staging) ||
            static_cast<uint32_t>(bytes) > buffer_size
    ) {
        errno = EMSGSIZE;
        log(
                "v4l2",
                "RTC6226 FIFO index=%d returned %zd bytes for caller buffer=%u",
                index,
                bytes,
                buffer_size
        );
        return -1;
    }

    std::memcpy(buf, staging, static_cast<size_t>(bytes));
    log("v4l2", "RTC6226 FIFO read index=%d bytes=%zd", index, bytes);
    return static_cast<int32_t>(bytes);
}

// RTC6226 emits STEREO/MONO events from the selected MPX mode, not actual reception.
void V4l2Rtc6226Backend::on_stereo_mode_event(bool is_stereo) {
    log(
            "event",
            "RTC6226 %s mode event ignored; receive status comes from G_TUNER",
            is_stereo ? "stereo" : "mono"
    );
}

Backend *create_v4l2_rtc6226_backend() {
    return new V4l2Rtc6226Backend();
}
