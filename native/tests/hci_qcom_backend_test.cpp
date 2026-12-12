#include "backend/hci_qcom/hci_qcom_backend.h"
#include "ctl_server.h"

#include <gtest/gtest.h>

#include <chrono>
#include <cstdlib>
#include <cstring>
#include <string>
#include <thread>
#include <unistd.h>
#include <vector>

Backend *create_hci_qcom_backend();

namespace {

class StdoutCapture {
public:
    StdoutCapture() {
        if (pipe(pipe_fds_) == 0) {
            saved_stdout_ = dup(STDOUT_FILENO);
            if (saved_stdout_ >= 0) {
                dup2(pipe_fds_[1], STDOUT_FILENO);
            }
        }
    }

    ~StdoutCapture() {
        restore();
        if (pipe_fds_[0] >= 0) {
            close(pipe_fds_[0]);
            pipe_fds_[0] = -1;
        }
    }

    std::string read_all() {
        restore();
        std::string output;
        if (pipe_fds_[0] >= 0) {
            char buffer[512];
            ssize_t n = 0;
            while ((n = read(pipe_fds_[0], buffer, sizeof(buffer))) > 0) {
                output.append(buffer, static_cast<size_t>(n));
            }
        }
        return output;
    }

private:
    void restore() {
        if (saved_stdout_ >= 0) {
            dup2(saved_stdout_, STDOUT_FILENO);
            close(saved_stdout_);
            saved_stdout_ = -1;
        }
        if (pipe_fds_[1] >= 0) {
            close(pipe_fds_[1]);
            pipe_fds_[1] = -1;
        }
    }

    int pipe_fds_[2] = {-1, -1};
    int saved_stdout_ = -1;
};

struct RecordedCmd {
    uint16_t opcode = 0;
    std::vector<uint8_t> params;
};

std::mutex g_fake_mu;
std::vector<RecordedCmd> g_cmds;
bool g_auto_complete = true;
bool g_reject_disable_tx = false;
bool g_drop_disable_complete = false;
bool g_antenna_status_error = false;
int g_close_calls = 0;
int g_dummy_hci = 1;

void emit_cmd_complete(uint16_t opcode, uint8_t status, const std::vector<uint8_t> &extra = {}) {
    std::vector<uint8_t> pkt(2 + 4 + extra.size(), 0);
    pkt[0] = kHciEvCmdComplete;
    pkt[1] = static_cast<uint8_t>(4 + extra.size());
    pkt[2] = 1;
    pkt[3] = static_cast<uint8_t>(opcode & 0xFFU);
    pkt[4] = static_cast<uint8_t>((opcode >> 8U) & 0xFFU);
    pkt[5] = status;
    if (!extra.empty()) {
        std::memcpy(pkt.data() + 6, extra.data(), extra.size());
    }
    HciQcomBackend::hci_event_cb(pkt.data());
}

void emit_tune_status(int32_t freq_khz, int8_t rssi, uint8_t stereo, int8_t sinr) {
    uint8_t pkt[2 + sizeof(hci_ev_tune_status)] = {};
    pkt[0] = kHciEvTuneStatus;
    pkt[1] = sizeof(hci_ev_tune_status);
    hci_ev_tune_status st{};
    st.sub_event = 0;
    st.station_freq = freq_khz;
    st.serv_avble = 1;
    st.rssi = rssi;
    st.stereo_prg = stereo;
    st.rds_sync_status = 1;
    st.mute_mode = 0;
    st.sinr = sinr;
    st.intf_det_th = 0;
    std::memcpy(pkt + 2, &st, sizeof(st));
    HciQcomBackend::hci_event_cb(pkt);
}

void emit_program_service(
        uint16_t pi,
        uint8_t pty,
        uint8_t tp,
        uint8_t ta,
        uint8_t ms,
        const char *ps8
) {
    uint8_t pkt[2 + 16] = {};
    pkt[0] = kHciEvProgramService;
    pkt[1] = 16;
    pkt[2] = static_cast<uint8_t>(pi & 0xFFU);
    pkt[3] = static_cast<uint8_t>((pi >> 8U) & 0xFFU);
    pkt[4] = pty;
    pkt[5] = tp;
    pkt[6] = ta;
    pkt[7] = ms;
    pkt[8] = 0;
    pkt[9] = 1;
    std::memcpy(pkt + 10, ps8, 8);
    HciQcomBackend::hci_event_cb(pkt);
}

void emit_radio_text(uint16_t pi, uint8_t pty, uint8_t tp, uint8_t ab_flag, const char *text) {
    const size_t len = std::strlen(text);
    std::vector<uint8_t> pkt(2 + 5 + len + 1, 0);
    pkt[0] = kHciEvRadioText;
    pkt[1] = static_cast<uint8_t>(5 + len + 1);
    pkt[2] = static_cast<uint8_t>(pi & 0xFFU);
    pkt[3] = static_cast<uint8_t>((pi >> 8U) & 0xFFU);
    pkt[4] = pty;
    pkt[5] = tp;
    pkt[6] = ab_flag;
    std::memcpy(pkt.data() + 7, text, len);
    pkt[7 + len] = 0x0D;
    HciQcomBackend::hci_event_cb(pkt.data());
}

void emit_ext_country_code(uint16_t pi, uint8_t pty, uint8_t tp, uint8_t ecc) {
    uint8_t pkt[2 + 11] = {};
    pkt[0] = kHciEvExtCountryCode;
    pkt[1] = 11;
    pkt[2] = static_cast<uint8_t>(pi & 0xFFU);
    pkt[3] = static_cast<uint8_t>((pi >> 8U) & 0xFFU);
    pkt[4] = pty;
    pkt[5] = tp;
    pkt[6] = 0; // paging
    pkt[7] = 0;
    pkt[8] = 0; // variant 0 (slow labelling ECC)
    pkt[9] = 0;
    pkt[10] = ecc; // repacked[9]
    pkt[11] = 0;
    pkt[12] = 0;
    HciQcomBackend::hci_event_cb(pkt);
}

void emit_rt_plus_tag(
        uint16_t pi,
        uint8_t pty,
        uint8_t tp,
        uint8_t toggle,
        uint8_t running,
        uint8_t t1_type,
        uint8_t t1_start,
        uint8_t t1_len_minus1,
        uint8_t t2_type,
        uint8_t t2_start,
        uint8_t t2_len_minus1
) {
    uint8_t pkt[2 + 13] = {};
    pkt[0] = kHciEvRtPlusTag;
    pkt[1] = 13;
    pkt[2] = static_cast<uint8_t>(pi & 0xFFU);
    pkt[3] = static_cast<uint8_t>((pi >> 8U) & 0xFFU);
    pkt[4] = pty;
    pkt[5] = tp;
    pkt[6] = 0x0C; // ODA group 12A
    pkt[7] = toggle;
    pkt[8] = running;
    pkt[9] = t1_type;
    pkt[10] = t1_start;
    pkt[11] = t1_len_minus1;
    pkt[12] = t2_type;
    pkt[13] = t2_start;
    pkt[14] = t2_len_minus1;
    HciQcomBackend::hci_event_cb(pkt);
}

int fake_init(fm_hci_hal_t *hal_hci) {
    hal_hci->hci = &g_dummy_hci;
    return kFmHcStatusSuccess;
}

int fake_transmit(void *, fm_command_header_t *hdr) {
    const uint16_t opcode = hdr->opcode;
    const uint8_t len = hdr->len;
    std::vector<uint8_t> params(hdr->params, hdr->params + len);

    if (opcode == kHciOpDisableRecv && g_reject_disable_tx) {
        return -1;
    }

    // Ownership transfers to transport on success, matching libfm-hci.so.
    std::free(hdr);

    {
        std::lock_guard<std::mutex> lock(g_fake_mu);
        g_cmds.push_back({opcode, params});
    }

    if (!g_auto_complete) {
        return kFmHcStatusSuccess;
    }

    if (opcode == kHciOpDisableRecv && g_drop_disable_complete) {
        return kFmHcStatusSuccess;
    }

    if (opcode == kHciOpTuneStation && params.size() == 4) {
        int32_t freq = 0;
        std::memcpy(&freq, params.data(), 4);
        emit_tune_status(freq, -78, 1, 16);
        return kFmHcStatusSuccess;
    }

    if (opcode == kHciOpGetChDetThreshold) {
        emit_cmd_complete(opcode, kFmHcStatusSuccess, {3, 10, 109, 115});
        return kFmHcStatusSuccess;
    }

    if (opcode == kHciOpGetStationParam) {
        // Defer to test to verify asynchronous metric flow.
        return kFmHcStatusSuccess;
    }

    if (opcode == kHciOpSearchStations) {
        return kFmHcStatusSuccess;
    }

    uint8_t status = kFmHcStatusSuccess;
    if (opcode == kHciOpSetAntenna && g_antenna_status_error) {
        status = 18;
    }
    emit_cmd_complete(opcode, status);
    return kFmHcStatusSuccess;
}

void fake_close(void *) {
    ++g_close_calls;
    HciQcomBackend::hci_close_done_cb();
}

const FmHciTransport kFakeTransport = {
        .init = &fake_init,
        .transmit = &fake_transmit,
        .close = &fake_close,
};

class HciQcomBackendTest : public ::testing::Test {
protected:
    HciQcomBackend *backend = nullptr;

    void SetUp() override {
        {
            std::lock_guard<std::mutex> lock(g_fake_mu);
            g_cmds.clear();
        }
        g_auto_complete = true;
        g_reject_disable_tx = false;
        g_drop_disable_complete = false;
        g_antenna_status_error = false;
        g_close_calls = 0;
        reset_ctl_server_state_for_test();
        backend = static_cast<HciQcomBackend *>(create_hci_qcom_backend());
        backend->reset_for_test(&kFakeTransport, &g_dummy_hci, true, true, true);
    }

    void TearDown() override {
        if (async_thread.joinable()) {
            async_thread.join();
        }
        backend->reset_for_test(nullptr, nullptr, false, false, false);
    }

    std::thread async_thread;
};

TEST_F(HciQcomBackendTest, EnableConfiguresBandStereoRawRdsAndToleratesAntennaError) {
    backend->reset_for_test(&kFakeTransport, &g_dummy_hci, true, false, false);
    g_antenna_status_error = true;

    StartupConfig cfg{};
    cfg.frequency_khz = 102800;
    cfg.region = StartupRegion::kEurope;
    cfg.spacing_khz = 100;
    cfg.stereo = true;
    cfg.soft_mute = true;
    cfg.antenna = 0;
    cfg.auto_af = true;

    ASSERT_TRUE(backend->enable(cfg));
    EXPECT_TRUE(backend->is_enabled_for_test());

    bool saw_stereo = false;
    bool saw_raw_mask = false;
    bool saw_proc_mask = false;
    bool saw_tune = false;

    for (const auto &cmd : g_cmds) {
        if (cmd.opcode == kHciOpSetStereoMode && cmd.params.size() == sizeof(hci_fm_stereo_mode_req)) {
            saw_stereo = true;
            // Helium HCI uses 0 = stereo, 1 = mono.
            EXPECT_EQ(cmd.params[0], 0);
        } else if (cmd.opcode == kHciOpSetRdsGrpMask && cmd.params.size() == sizeof(hci_fm_rds_grp_req)) {
            saw_raw_mask = true;
            hci_fm_rds_grp_req req{};
            std::memcpy(&req, cmd.params.data(), sizeof(req));
            EXPECT_EQ(static_cast<uint32_t>(req.rds_grp_enable_mask), kHciRawRdsGroupMaskDefault);
        } else if (cmd.opcode == kHciOpSetRdsGrpProc && cmd.params.size() == 4) {
            saw_proc_mask = true;
            int32_t proc = 0;
            std::memcpy(&proc, cmd.params.data(), 4);
            EXPECT_EQ(proc, kHciRdsProcNormalMask | kHciRdsProcAfJumpBit);
        } else if (cmd.opcode == kHciOpTuneStation && cmd.params.size() == 4) {
            saw_tune = true;
            int32_t freq = 0;
            std::memcpy(&freq, cmd.params.data(), 4);
            EXPECT_EQ(freq, 102800);
        }
    }

    EXPECT_TRUE(saw_stereo);
    EXPECT_TRUE(saw_raw_mask);
    EXPECT_TRUE(saw_proc_mask);
    EXPECT_TRUE(saw_tune);
}

TEST_F(HciQcomBackendTest, ShutdownWaitsForDisableCompletionAndClosesTransport) {
    g_drop_disable_complete = true;
    async_thread = std::thread([] {
        std::this_thread::sleep_for(std::chrono::milliseconds(30));
        emit_cmd_complete(kHciOpDisableRecv, kFmHcStatusSuccess);
    });

    EXPECT_TRUE(backend->shutdown_with_timeout(500));
    EXPECT_FALSE(backend->is_receiver_cleanup_needed_for_test());
    EXPECT_EQ(g_close_calls, 1);
}

TEST_F(HciQcomBackendTest, ShutdownTimesOutWhenDisableCompleteNeverArrives) {
    g_drop_disable_complete = true;
    EXPECT_FALSE(backend->shutdown_with_timeout(20));
    EXPECT_TRUE(backend->is_receiver_cleanup_needed_for_test());
    EXPECT_EQ(g_close_calls, 0);
}

TEST_F(HciQcomBackendTest, RequestSignalMetricPublishesSinrAndClearsRmssi) {
    // Seed an active rmssi value so ctl_json emits "rmssi":null when SINR takes over.
    radio_state_patch_t seed = radio_state_patch_empty();
    seed.rmssi = -85;
    send_radio_state_patch(&seed);

    StdoutCapture capture;
    ASSERT_TRUE(backend->request_signal_metric());
    // In-flight metric request suppresses duplicates.
    EXPECT_FALSE(backend->request_signal_metric());

    // Simulate CMD_COMPLETE for OP_GET_STATION_PARAM: [status] + hci_ev_tune_status without sub_event.
    hci_ev_tune_status st{};
    st.station_freq = 106300;
    st.rssi = -79;
    st.stereo_prg = 1;
    st.sinr = 17;
    const auto *raw = reinterpret_cast<const uint8_t *>(&st) + 1;
    std::vector<uint8_t> payload(raw, raw + sizeof(st) - 1);
    emit_cmd_complete(kHciOpGetStationParam, kFmHcStatusSuccess, payload);

    const std::string output = capture.read_all();
    EXPECT_NE(output.find("\"sinr\":17"), std::string::npos) << output;
    EXPECT_NE(output.find("\"rmssi\":null"), std::string::npos) << output;
}

TEST_F(HciQcomBackendTest, ProcessedRdsEventsDecodePsTpIncrementalRtRtPlusAndEcc) {
    StdoutCapture capture;
    constexpr uint16_t kPi = 0x7703;
    constexpr uint8_t kPty = 11;

    emit_program_service(kPi, kPty, 1, 0, 1, "MAXIMUM ");
    emit_program_service(kPi, kPty, 1, 1, 0, "MAXIMUM ");
    emit_ext_country_code(kPi, kPty, 1, 0xE0);
    // Incremental RadioText updates as segments arrive from controller firmware.
    emit_radio_text(kPi, kPty, 1, 0, "CAGE");
    emit_radio_text(kPi, kPty, 1, 0, "CAGE - MAKE");
    // RT+ tags: ARTIST [0..+4], TITLE [7..+4].
    emit_rt_plus_tag(kPi, kPty, 1, 1, 1, 4, 0, 3, 1, 7, 3);

    const std::string output = capture.read_all();
    EXPECT_NE(output.find("\"pi\":\"7703\""), std::string::npos) << output;
    EXPECT_NE(output.find("\"tp\":true"), std::string::npos) << output;
    EXPECT_NE(output.find("\"ms\":\"music\""), std::string::npos) << output;
    EXPECT_NE(output.find("\"ta\":true"), std::string::npos) << output;
    EXPECT_NE(output.find("\"ms\":\"speech\""), std::string::npos) << output;
    EXPECT_NE(output.find("\"country\":\"RU\""), std::string::npos) << output;
    EXPECT_NE(output.find("\"ps\":\"MAXIMUM \""), std::string::npos) << output;
    EXPECT_NE(output.find("\"rt\":\"CAGE\""), std::string::npos) << output;
    EXPECT_NE(output.find("\"rt\":\"CAGE - MAKE\""), std::string::npos) << output;
    EXPECT_NE(output.find("\"ITEM.ARTIST\":\"CAGE\""), std::string::npos) << output;
    EXPECT_NE(output.find("\"ITEM.TITLE\":\"MAKE\""), std::string::npos) << output;
}

TEST_F(HciQcomBackendTest, RawRdsDecodesValid4aCtAnd10aPtynWhileDroppingCorruptedBlocks) {
    auto emit_raw_12 = [](uint16_t a, uint16_t b, uint16_t c, uint16_t d,
                          uint8_t sa, uint8_t sb, uint8_t sc, uint8_t sd) {
        uint8_t pkt[2 + 13] = {};
        pkt[0] = kHciEvRdsRxData;
        pkt[1] = 13;
        pkt[2] = 1;
        pkt[3] = static_cast<uint8_t>(a & 0xFFU);
        pkt[4] = static_cast<uint8_t>((a >> 8U) & 0xFFU);
        pkt[5] = static_cast<uint8_t>(b & 0xFFU);
        pkt[6] = static_cast<uint8_t>((b >> 8U) & 0xFFU);
        pkt[7] = static_cast<uint8_t>(c & 0xFFU);
        pkt[8] = static_cast<uint8_t>((c >> 8U) & 0xFFU);
        pkt[9] = static_cast<uint8_t>(d & 0xFFU);
        pkt[10] = static_cast<uint8_t>((d >> 8U) & 0xFFU);
        pkt[11] = sa;
        pkt[12] = sb;
        pkt[13] = sc;
        pkt[14] = sd;
        HciQcomBackend::hci_event_cb(pkt);
    };

    StdoutCapture capture;

    // Corrupted 10A seg 0 (blockStatus C=0x13) must be dropped.
    emit_raw_12(0x7730, 0xA130, 0x5858, 0x5858, 0x79, 0x7A, 0x13, 0x7D);
    // Clean 10A seg 0 + seg 1 -> "3BE3DA".
    emit_raw_12(0x7730, 0xA130, 0x3342, 0x4533, 0x79, 0x7A, 0x7B, 0x7D);
    emit_raw_12(0x7730, 0xA131, 0x4441, 0x0000, 0x79, 0x7A, 0x7B, 0x7D);

    // Corrupted 4A (blockStatus D=0x0D) must be dropped.
    const uint32_t mjd = 61386;
    const uint16_t b4 = static_cast<uint16_t>((4U << 12U) | ((mjd >> 15U) & 0x03U));
    const uint16_t c4 = static_cast<uint16_t>(((mjd & 0x7FFFU) << 1U) | 1U); // hour bit 4 = 1 (23)
    const uint16_t d4_bad = static_cast<uint16_t>((7U << 12U) | (55U << 6U) | 2U);
    const uint16_t d4_ok = static_cast<uint16_t>((7U << 12U) | (7U << 6U) | 2U); // 23:07 UTC + 1h
    emit_raw_12(0x7733, b4, c4, d4_bad, 0x79, 0x7A, 0x7B, 0x0D);
    emit_raw_12(0x7733, b4, c4, d4_ok, 0x79, 0x7A, 0x7B, 0x7D);

    const std::string output = capture.read_all();
    EXPECT_NE(output.find("\"ptyn\":\"3BE3DA\""), std::string::npos) << output;
    EXPECT_NE(output.find("\"ct\":\"2026-12-13 00:07:00\""), std::string::npos) << output;
    EXPECT_EQ(output.find("XXXX"), std::string::npos) << output;
    EXPECT_EQ(output.find("00:55:00"), std::string::npos) << output;
}

TEST_F(HciQcomBackendTest, ScanCollectsUniqueStationsAndStopsOnWrap) {
    StdoutCapture capture;
    ASSERT_TRUE(backend->search());

    emit_tune_status(88000, -70, 1, 15);
    emit_tune_status(102800, -75, 1, 12);
    emit_tune_status(88000, -70, 1, 15); // wrap triggers cancel

    uint8_t complete_pkt[2] = {kHciEvSearchComplete, 0};
    HciQcomBackend::hci_event_cb(complete_pkt);

    const std::string output = capture.read_all();
    EXPECT_NE(output.find("\"type\":\"search_done\",\"stations\":[88000,102800]"), std::string::npos) << output;
}

}  // namespace
