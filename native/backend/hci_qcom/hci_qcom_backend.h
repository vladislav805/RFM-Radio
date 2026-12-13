#pragma once

#include <chrono>
#include <condition_variable>
#include <cstdint>
#include <string>
#include <vector>

#include "../../backend.h"
#include "../../rt_plus_context.h"
#include "../../scan_result.h"
#include "hci_qcom_protocol.h"

// Qualcomm FM backend talking directly to libfm-hci.so via the Helium HCI
// protocol, using controller-processed RDS events for PS/RT/AF/ECC/RT+ and
// blockStatus-validated raw HCI_EV_RDS_RX_DATA for extra groups (4A/10A).
class HciQcomBackend final : public Backend {
public:
    HciQcomBackend();
    ~HciQcomBackend() override;

    HciQcomBackend(const HciQcomBackend &) = delete;
    HciQcomBackend &operator=(const HciQcomBackend &) = delete;
    HciQcomBackend(HciQcomBackend &&) = delete;
    HciQcomBackend &operator=(HciQcomBackend &&) = delete;

    BackendKind kind() const override {
        return BackendKind::kHciQcom;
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
    const char *last_error() const override {
        return last_error_.c_str();
    }

    bool shutdown_with_timeout(int timeout_ms);

    // Test seams for host GoogleTest coverage with fake HCI transport.
    void reset_for_test(
            const FmHciTransport *transport,
            void *hci_handle,
            bool initialized,
            bool enabled,
            bool receiver_cleanup_needed
    );
    bool is_enabled_for_test() const;
    bool is_disable_pending_for_test() const;
    bool is_receiver_cleanup_needed_for_test() const;
    void set_enabled_for_test(bool enabled);
    std::mutex &state_lock_for_test() {
        return state_lock_;
    }
    std::condition_variable &event_cond_for_test() {
        return event_cond_;
    }

    static int hci_event_cb(unsigned char *buf);
    static int hci_close_done_cb(void);

private:
    struct PendingCmd {
        bool active = false;
        uint16_t opcode = 0;
        bool completed = false;
        uint8_t status = 0xFF;
        std::vector<uint8_t> payload;
    };

    bool send_cmd_raw(uint16_t opcode, const void *payload, uint8_t len);
    bool send_cmd_sync(
            uint16_t opcode,
            const void *payload,
            uint8_t len,
            int timeout_ms,
            uint8_t *out_status = nullptr,
            std::vector<uint8_t> *out_payload = nullptr
    );
    bool send_cmd_sync_ok(
            uint16_t opcode,
            const void *payload,
            uint8_t len,
            const char *error_message,
            int timeout_ms = 2000
    );

    bool set_status(bool ok);
    void set_error_locked(const char *message);
    void clear_error_locked();
    void apply_region_profile_locked(StartupRegion region);
    void reset_scan_locked();
    void reset_rds_locked();

    bool apply_recv_conf();
    bool apply_rds_config(bool low_power, bool auto_af);
    bool apply_signal_threshold();

    void handle_hci_event(const uint8_t *buf);
    void handle_cmd_complete(const uint8_t *params, uint8_t len);
    void handle_cmd_status(const uint8_t *params, uint8_t len);
    void handle_tune_status(const uint8_t *params, uint8_t len);
    void handle_stereo_status(const uint8_t *params, uint8_t len);
    void handle_rds_lock_status(const uint8_t *params, uint8_t len);
    void handle_program_service(const uint8_t *params, uint8_t len);
    void handle_radio_text(const uint8_t *params, uint8_t len);
    void handle_ext_country_code(const uint8_t *params, uint8_t len);
    void handle_rt_plus_tag(const uint8_t *params, uint8_t len);
    void handle_raw_rds(const uint8_t *params, uint8_t len);
    void handle_af_list(const uint8_t *params, uint8_t len);
    void handle_search_complete();
    void handle_station_param_response(const uint8_t *params, uint8_t len);
    void handle_close_done();
    bool is_rds_event_active_locked() const;
    bool update_tp_locked(int tp, radio_state_patch_t &patch);

    static HciQcomBackend *active_instance_;
    static fm_hci_callbacks_t kHciCallbacks;

    void *lib_handle_ = nullptr;
    FmHciTransport transport_;
    fm_hci_hal_t hci_hal_ = {};

    bool initialized_ = false;
    bool enabled_ = false;
    bool disable_pending_ = false;
    bool receiver_cleanup_needed_ = false;
    bool close_done_ = false;
    bool slimbus_enabled_ = false;

    bool low_power_ = false;
    bool stereo_requested_ = true;
    bool auto_af_ = false;
    bool soft_mute_ = true;
    int antenna_ = 0;
    int notch_filter_mode_ = 0;
    SignalThreshold signal_threshold_ = SignalThreshold::kWeak;

    StartupRegion region_ = StartupRegion::kEurope;
    int lower_band_khz_ = 87500;
    int upper_band_khz_ = 108000;
    int spacing_khz_ = 100;
    int emphasis_ = 1;
    int rds_standard_ = 1;

    uint32_t current_frequency_khz_ = 87500;
    bool tune_pending_ = false;
    bool seek_active_ = false;
    bool seek_complete_received_ = false;
    bool seek_tune_received_ = false;
    bool scan_active_ = false;
    int last_scan_frequency_khz_ = 0;
    ScanResultCollector scan_result_;

    bool metric_pending_ = false;
    std::chrono::steady_clock::time_point metric_started_at_{};

    PendingCmd pending_cmd_;
    std::mutex cmd_tx_lock_;
    std::condition_variable cmd_cond_;
    std::condition_variable event_cond_;

    RtPlusContext rt_plus_;
    RdsPtynAssembler ptyn_assembler_;
    char last_ct_[20] = {};
    bool last_rt_plus_valid_ = false;
    uint8_t last_rt_plus_[15] = {};
    bool last_ecc_valid_ = false;
    uint8_t last_ecc_[12] = {};
    int last_tp_ = -1;
    int last_ta_ = -1;
    int last_ms_ = -1;
    std::string last_error_;
};
