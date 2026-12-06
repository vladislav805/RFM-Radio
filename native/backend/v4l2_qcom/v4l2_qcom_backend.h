#pragma once

#include "../v4l2_base/v4l2_backend_base.h"
#include "../../rt_plus_context.h"
#include "v4l2_qcom_types.h"
#include "v4l2_scan_state.h"

#include <atomic>
#include <mutex>
#include <pthread.h>
#include <string>

// Bootstrap transport selection strategy for Qualcomm V4L2 receivers.
enum class V4l2BootstrapMode {
    kDirect,
    kFirmwareThenDirect,
};

// Classifies the V4L2 bootstrap mode from pure probe inputs.
V4l2BootstrapMode classify_v4l2_bootstrap_mode(
        const char *fm_dl_service_state,
        bool has_patch_downloader
);

// Selects the V4L2 bootstrap mode from init.svc.fm_dl and fm_qsoc_patches presence.
V4l2BootstrapMode select_v4l2_bootstrap_mode();

// Qualcomm V4L2 implementation of Backend for Iris/Tavarua receivers.
class V4l2QcomBackend : public V4l2BackendBase {
public:
    V4l2QcomBackend();
    ~V4l2QcomBackend() override;

    BackendKind kind() const override {
        return BackendKind::kV4l2Qcom;
    }

    bool init() override;
    bool enable(const StartupConfig &config) override;
    bool disable() override;
    bool set_frequency(uint32_t frequency_khz) override;
    bool jump(int direction, uint32_t *new_frequency) override;
    bool seek(int direction) override;
    bool set_power_mode(bool low_power) override;
    bool set_stereo(bool enabled) override;
    bool set_antenna(int antenna) override;
    bool set_region(StartupRegion region) override;
    bool set_spacing(int spacing_khz) override;
    bool search() override;
    bool cancel_search() override;
    bool set_auto_af(bool enabled) override;
    bool set_soft_mute(bool enabled) override;
    bool set_notch_filter(int mode) override;
    bool set_signal_threshold(SignalThreshold threshold) override;
    bool set_slimbus(bool enabled) override;
    bool request_signal_metric() override;
    void shutdown() override;
    const char *last_error() const override { return last_error_; }

protected:
    explicit V4l2QcomBackend(const Logger &logger);

    // Sleeps for the requested microseconds; virtual for host test seams.
    virtual void sleep_us(unsigned int usec) {
        usleep(usec);
    }

    // Interrupts an in-flight event read on the event thread; virtual for host test seams.
    virtual void interrupt_event_read();

    // Extension points for V4L2/Tavarua-compatible subclasses (e.g., Richwave RTC6226).
    virtual bool should_use_direct_transport_on_open();
    virtual bool wait_for_power_on_ready();
    virtual bool receiver_set_band(StartupRegion region);
    virtual bool receiver_get_rmssi(int *rmssi);
    virtual bool receiver_set_stereo_mode(stereo_t mode);
    virtual int32_t read_buffer(uint8_t *buf, uint32_t buffer_size, int index);
    virtual bool should_ignore_premature_disabled_event() const { return false; }
    virtual void on_stereo_mode_event(bool is_stereo);

    bool can_request_signal_metric();
    bool command_publish_rmssi();

    // Reports whether an event thread handle is currently joinable.
    bool is_event_thread_started() const {
        return event_thread_started_;
    }

    // Clears the post-tune metric settle deadline for host tests.
    void clear_metric_settle_for_test() {
        metric_resume_at_ms_ = 0;
    }

    std::atomic<bool> power_on_completed_{false};
    std::atomic<bool> thread_running_{false};
    StartupRegion current_region_ = StartupRegion::kEurope;
    fm_current_storage fm_storage_{};

private:
    bool rollback_enable();

    // Command layer
    bool command_open();
    bool command_prepare(fm_config_data *config_ptr);
    bool command_setup_receiver(fm_config_data *ptr);
    bool command_setup_rds(rds_system_t system);
    bool command_disable();
    void command_shutdown(bool disable_receiver);
    bool command_tune_frequency(uint32_t frequency);
    uint32_t command_get_tuned_frequency();
    bool command_publish_sinr();
    bool command_start_seek(int8_t direction, uint8_t dwell_period);
    bool command_start_scan();
    bool command_cancel_scan();
    bool command_search_busy();
    void command_abandon_search();
    bool command_set_mute_mode(mute_t mode);
    bool command_set_stereo_mode(stereo_t is_stereo);

    // Receiver / V4L2 layer
    bool receiver_open();
    bool receiver_set_state(fm_tuner_state tuner_state);
    bool receiver_set_emphasis(emphasis_t emp_type);
    bool receiver_set_spacing(channel_space_t spacing);
    bool receiver_set_rds_state(bool enable);
    bool receiver_set_rds_system(rds_system_t system);
    bool receiver_set_antenna(uint8_t antenna);
    bool receiver_set_tuned_frequency(uint32_t frequency_khz);
    uint32_t receiver_get_tuned_frequency();
    bool receiver_get_sinr(int *sinr);
    bool receiver_set_mute_mode(mute_t mode);
    bool receiver_toggle_af_jump(uint8_t enable);
    bool receiver_set_power_mode(power_mode_t mode);
    bool receiver_search_station_seek(search_t mode, int8_t search_dir, uint8_t dwell_period);
    bool receiver_search_station_list(fm_search_list_stations options);
    bool receiver_cancel_search();
    void receiver_close();

    // RDS extraction
    bool extract_program_service(fm_rds_storage *storage);
    bool extract_radio_text(fm_rds_storage *storage);
    bool extract_raw_rds();
    bool extract_rt_plus();
    bool extract_ert();
    uint8_t extract_rds_af_list(uint32_t *list);
    uint8_t extract_search_station_list(uint32_t *list);

    // Hardware detector helpers
    static bool is_smd_transport_layer();
    static bool is_rome_chip();
    void clear_direct_init_marker();

    // Event thread
    static void *event_thread_stub(void *arg);
    void event_thread();
    bool stop_event_thread();

    // Member State
    std::atomic<bool> enabled_{false};
    uint64_t metric_resume_at_ms_ = 0;
    bool sinr_supported_ = true;

    char qsoc_poweron_cmd_[64] = {};
    bool firmware_bootstrap_failed_ = false;
    bool direct_v4l2_transport_ = false;
    V4l2ScanState legacy_scan_;
    pthread_t q_event_thread_ = 0;
    bool event_thread_started_ = false;
    std::atomic<bool> event_thread_running_{false};

    RtPlusContext rt_plus_;
};
