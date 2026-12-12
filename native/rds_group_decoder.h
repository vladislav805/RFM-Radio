#pragma once

#include "backend_log.h"
#include "ctl_server.h"
#include "rt_plus_context.h"

#include <cstdint>
#include <optional>

// Decodes complete 4-block RDS groups (A, B, C, D) into state patches with
// confirmation counters for PI, PTY, PS, and ECC, plus 2A/2B RadioText and RT+.
class RdsGroupDecoder {
public:
    explicit RdsGroupDecoder(const Logger &log) : log_(log), rt_plus_(log) {}

    void reset();

    // Patch strings refer to decoder storage until the next process_group() or reset().
    std::optional<radio_state_patch_t> process_group(
            uint16_t a,
            uint16_t b,
            uint16_t c,
            uint16_t d,
            bool have_c = true,
            bool have_d = true
    );

    bool has_confirmed_pi() const {
        return state_.has_pi;
    }

    uint16_t confirmed_pi() const {
        return state_.pi;
    }

private:
    struct State {
        uint16_t pi = 0;
        char pi_text[5] = {};
        uint16_t pi_candidate = 0;
        int pi_hits = 0;
        bool has_pi = false;
        int last_tp = -1;
        int last_ta = -1;
        int last_ms = -1;
        int last_ta_ms = -1;
        int pty = -1;
        int pty_candidate = -1;
        int pty_hits = 0;
        unsigned char ps_raw[8] = {};
        uint8_t ps_mask = 0;
        char ps_candidate[64] = {};
        int ps_hits = 0;
        char ps_utf8[64] = {};
        unsigned char rt_raw[64] = {};
        uint16_t rt_mask = 0;
        int rt_end_seg = -1;
        int rt_ab_flag = -1;
        char rt_utf8[256] = {};
        int rtplus_group = -1;
        bool rtplus_group_is_b = false;
        bool rtplus_ert = false;
        RtPlusFields rtplus_fields = {};
        char country[4] = {};
        char country_candidate[4] = {};
        int country_hits = 0;
        RdsPtynAssembler ptyn = {};
        char ptyn_utf8[32] = {};
        char ct[20] = {};
    };

    void log_station_flags(uint16_t b, int group_type, bool version_b, int tp);
    void update_rt_plus_fields(radio_state_patch_t &patch, bool &dirty);

    const Logger &log_;
    State state_;
    RtPlusContext rt_plus_;
};
