#pragma once

#include "../v4l2_qcom/v4l2_qcom_backend.h"

#include <atomic>
#include <cstddef>
#include <sys/types.h>

// Richwave RTC6226 V4L2 backend extending V4l2QcomBackend for its standalone
// I2C startup, FIFO-indexed read() ABI, tuner range preservation, and
// rxsubchans-based stereo reception reporting.
class V4l2Rtc6226Backend : public V4l2QcomBackend {
public:
    V4l2Rtc6226Backend();
    ~V4l2Rtc6226Backend() override = default;

    BackendKind kind() const override {
        return BackendKind::kV4l2Rtc6226;
    }

    bool enable(const StartupConfig &config) override;
    bool set_signal_threshold(SignalThreshold threshold) override;
    bool request_signal_metric() override;

protected:
    // Reads one RTC6226 FIFO using the driver's count-as-selector read() ABI;
    // virtual so host tests can model the RTC6226 read() transport.
    virtual ssize_t read_device(int fd, void *buffer, size_t buffer_size, int fifo_index);

    bool should_use_direct_transport_on_open() override;
    bool wait_for_power_on_ready() override;
    bool receiver_set_band(StartupRegion region) override;
    bool receiver_get_rmssi(int *rmssi) override;
    bool receiver_set_stereo_mode(stereo_t mode) override;
    int32_t read_buffer(uint8_t *buf, uint32_t buffer_size, int index) override;
    bool should_ignore_premature_disabled_event() const override { return !power_on_completed_; }
    void on_stereo_mode_event(bool is_stereo) override;

private:
    // Actual RTC6226 reception state; separate from the configured MPX mode.
    std::atomic<int> reported_stereo_{-1};
    bool read_fallback_ = false;
};

Backend *create_v4l2_rtc6226_backend();
