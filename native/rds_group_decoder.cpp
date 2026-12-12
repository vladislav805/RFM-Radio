#include "rds_group_decoder.h"

#include "rds_parser.h"

#include <cstdio>
#include <cstring>

namespace {

int trim_rds_trailing(const unsigned char *buf, int len) {
    for (int i = 0; i < len; ++i) {
        if (buf[i] == '\r' || buf[i] == '\0') {
            len = i;
            break;
        }
    }
    while (len > 0 && buf[len - 1] == ' ') {
        --len;
    }
    return len;
}

}  // namespace

void RdsGroupDecoder::reset() {
    state_ = State{};
    state_.ptyn.reset();
    rt_plus_.reset();
}

std::optional<radio_state_patch_t> RdsGroupDecoder::process_group(
        const uint16_t a,
        const uint16_t b,
        const uint16_t c,
        const uint16_t d,
        const bool have_c,
        const bool have_d
) {
    if (a == 0) {
        return std::nullopt;
    }

    radio_state_patch_t patch = radio_state_patch_empty();
    const int group_type = (b >> 12) & 0x0F;
    const bool version_b = ((b >> 11) & 0x01) != 0;
    const int pty = (b >> 5) & 0x1F;

    char ps_buf[64] = {};
    char rt_buf[256] = {};
    char country_buf[4] = {};
    bool dirty = false;

    if (state_.pi_candidate == a) {
        ++state_.pi_hits;
    } else {
        state_.pi_candidate = a;
        state_.pi_hits = 1;
    }
    if (state_.pi_hits >= 2 && (!state_.has_pi || state_.pi != a)) {
        state_.pi = a;
        state_.has_pi = true;
        state_.last_tp = -1;
        state_.last_ta = -1;
        state_.last_ms = -1;
        state_.last_ta_ms = -1;
        std::snprintf(state_.pi_text, sizeof(state_.pi_text), "%04X", a);
        patch.pi = state_.pi_text;
        dirty = true;
    }

    if (state_.pty_candidate == pty) {
        ++state_.pty_hits;
    } else {
        state_.pty_candidate = pty;
        state_.pty_hits = 1;
    }
    if (state_.pty_hits >= 2 && state_.pty != pty) {
        state_.pty = pty;
        patch.pty = pty;
        dirty = true;
    }

    // Require confirmed PI before trusting PS/RT/ECC/RT+ so stray or noisy
    // groups from another frequency do not overwrite the active station.
    if (!state_.has_pi || state_.pi != a) {
        return dirty ? std::optional<radio_state_patch_t>(patch) : std::nullopt;
    }

    const int tp = (b >> 10) & 1;
    log_station_flags(b, group_type, version_b, tp);
    if (tp != state_.last_tp) {
        state_.last_tp = tp;
        patch.tp = tp;
        dirty = true;
    }

    if (group_type == 0 || (group_type == 15 && version_b)) {
        const int ta = (b >> 4) & 1;
        const int ms = (b >> 3) & 1;
        if (ta != state_.last_ta) {
            state_.last_ta = ta;
            patch.ta = ta;
            dirty = true;
        }
        if (ms != state_.last_ms) {
            state_.last_ms = ms;
            patch.ms = ms != 0 ? "music" : "speech";
            dirty = true;
        }
    }

    if (group_type == 0 && have_d) {
        const int seg = b & 0x03;
        state_.ps_raw[seg * 2] = static_cast<unsigned char>((d >> 8) & 0xFF);
        state_.ps_raw[seg * 2 + 1] = static_cast<unsigned char>(d & 0xFF);
        state_.ps_mask |= static_cast<uint8_t>(1U << seg);

        if (state_.ps_mask == 0x0F) {
            const int trimmed = trim_rds_trailing(state_.ps_raw, 8);
            convert_ebu_latin_to_utf8(
                    state_.ps_raw,
                    trimmed,
                    ps_buf,
                    sizeof(ps_buf)
            );
            state_.ps_mask = 0;

            if (std::strcmp(state_.ps_candidate, ps_buf) == 0) {
                ++state_.ps_hits;
            } else {
                std::snprintf(state_.ps_candidate, sizeof(state_.ps_candidate), "%s", ps_buf);
                state_.ps_hits = 1;
            }

            // Require two consecutive identical 4-segment cycles so dynamic PS
            // words spliced mid-cycle are suppressed.
            if (state_.ps_hits >= 2 && std::strcmp(state_.ps_utf8, ps_buf) != 0) {
                std::snprintf(state_.ps_utf8, sizeof(state_.ps_utf8), "%s", ps_buf);
                patch.ps = state_.ps_utf8;
                dirty = true;
            }
        }
    } else if (group_type == 1 && !version_b && have_c) {
        const int variant = (c >> 12) & 0x07;

        if (variant == 0) {
            const int ecc = static_cast<int>(c & 0xFF);
            const int country_code = (a >> 12) & 0x0F;

            if (decode_rds_country_iso(ecc, country_code, country_buf)) {
                if (std::strcmp(state_.country_candidate, country_buf) == 0) {
                    ++state_.country_hits;
                } else {
                    std::snprintf(
                            state_.country_candidate,
                            sizeof(state_.country_candidate),
                            "%s",
                            country_buf
                    );
                    state_.country_hits = 1;
                }

                if (state_.country_hits >= 2 && std::strcmp(state_.country, country_buf) != 0) {
                    std::snprintf(state_.country, sizeof(state_.country), "%s", country_buf);
                    patch.country = state_.country;
                    dirty = true;
                }
            }
        }
    } else if (group_type == 2) {
        const int ab_flag = (b >> 4) & 0x01;
        if (state_.rt_ab_flag != ab_flag) {
            state_.rt_ab_flag = ab_flag;
            std::memset(state_.rt_raw, ' ', sizeof(state_.rt_raw));
            state_.rt_mask = 0;
            state_.rt_end_seg = -1;
            rt_plus_.set_text(std::span<const unsigned char>{});
        }

        const int seg = b & 0x0F;
        if (!version_b && have_c && have_d) {
            const int base = seg * 4;

            state_.rt_raw[base] = static_cast<unsigned char>((c >> 8) & 0xFF);
            state_.rt_raw[base + 1] = static_cast<unsigned char>(c & 0xFF);
            state_.rt_raw[base + 2] = static_cast<unsigned char>((d >> 8) & 0xFF);
            state_.rt_raw[base + 3] = static_cast<unsigned char>(d & 0xFF);
            state_.rt_mask |= static_cast<uint16_t>(1U << seg);

            if (std::memchr(&state_.rt_raw[base], '\r', 4) != nullptr) {
                if (state_.rt_end_seg < 0 || seg < state_.rt_end_seg) {
                    state_.rt_end_seg = seg;
                }
            } else if (state_.rt_end_seg == seg) {
                state_.rt_end_seg = -1;
            }
        } else if (version_b && have_d) {
            const int base = seg * 2;

            state_.rt_raw[base] = static_cast<unsigned char>((d >> 8) & 0xFF);
            state_.rt_raw[base + 1] = static_cast<unsigned char>(d & 0xFF);
            state_.rt_mask |= static_cast<uint16_t>(1U << seg);

            if (std::memchr(&state_.rt_raw[base], '\r', 2) != nullptr) {
                if (state_.rt_end_seg < 0 || seg < state_.rt_end_seg) {
                    state_.rt_end_seg = seg;
                }
            } else if (state_.rt_end_seg == seg) {
                state_.rt_end_seg = -1;
            }
        }

        const uint16_t needed_mask = state_.rt_end_seg >= 0
                ? static_cast<uint16_t>((1U << (state_.rt_end_seg + 1)) - 1U)
                : static_cast<uint16_t>(0xFFFFU);

        if ((state_.rt_mask & needed_mask) == needed_mask) {
            const int raw_len = version_b ? 32 : 64;
            const int trimmed = trim_rds_trailing(state_.rt_raw, raw_len);

            convert_ebu_latin_to_utf8(
                    state_.rt_raw,
                    trimmed,
                    rt_buf,
                    sizeof(rt_buf)
            );

            state_.rt_mask = 0;
            state_.rt_end_seg = -1;

            rt_plus_.set_text(std::span(state_.rt_raw, trimmed));
            std::memset(state_.rt_raw, ' ', sizeof(state_.rt_raw));

            if (std::strcmp(state_.rt_utf8, rt_buf) != 0) {
                std::snprintf(state_.rt_utf8, sizeof(state_.rt_utf8), "%s", rt_buf);
                patch.rt = state_.rt_utf8;
                dirty = true;
            }
            update_rt_plus_fields(patch, dirty);
        }
    } else if (group_type == 3 && !version_b && have_c && have_d) {
        constexpr uint16_t kAidRtPlus = 0x4BD7;
        const uint16_t aid = d;

        if (aid == kAidRtPlus) {
            const int oda_group = (b >> 1) & 0x0F;
            const bool oda_is_b = (b & 0x01) != 0;

            // RT+ ODA uses a Type A group (Blocks C and D carry the two 18-bit tag descriptors).
            if (!oda_is_b && oda_group >= 3) {
                state_.rtplus_group = oda_group;
                state_.rtplus_group_is_b = false;
                const bool ert = ((c >> 13) & 0x01) != 0;

                if (ert != state_.rtplus_ert) {
                    state_.rtplus_ert = ert;
                    rt_plus_.clear_tags();
                    update_rt_plus_fields(patch, dirty);
                }
            }
        }
    } else if (group_type == 4 && !version_b && have_c && have_d) {
        char ct_buf[20] = {};
        if (decode_rds_clock_time(b, c, d, ct_buf) && std::strcmp(state_.ct, ct_buf) != 0) {
            std::snprintf(state_.ct, sizeof(state_.ct), "%s", ct_buf);
            log_("rds", "ct pi=%04x time=%s", state_.pi, state_.ct);
            patch.ct = state_.ct;
            dirty = true;
        }
    } else if (group_type == 10 && !version_b && have_c && have_d) {
        char ptyn_buf[32] = {};
        if (state_.ptyn.feed(b, c, d, ptyn_buf) && std::strcmp(state_.ptyn_utf8, ptyn_buf) != 0) {
            std::snprintf(state_.ptyn_utf8, sizeof(state_.ptyn_utf8), "%s", ptyn_buf);
            log_("rds", "ptyn pi=%04x text=`%s`", state_.pi, state_.ptyn_utf8);
            patch.ptyn = state_.ptyn_utf8;
            dirty = true;
        }
    } else if (
            state_.rtplus_group >= 0 &&
            group_type == state_.rtplus_group &&
            version_b == state_.rtplus_group_is_b &&
            have_c &&
            have_d
    ) {
        const int type1 = ((b & 0x07) << 3) | ((c >> 13) & 0x07);
        const int start1 = (c >> 7) & 0x3F;
        const int len1 = ((c >> 1) & 0x3F) + 1;
        const int type2 = ((c & 0x01) << 5) | ((d >> 11) & 0x1F);
        const int start2 = (d >> 5) & 0x3F;
        const int len2 = (d & 0x1F) + 1;

        if (state_.rtplus_ert) {
            return dirty ? std::optional<radio_state_patch_t>(patch) : std::nullopt;
        }

        rt_plus_.set_tags(
                {
                        .toggle = (b & 0x10) != 0,
                        .running = (b & 0x08) != 0,
                        .tags = {{type1, start1, len1}, {type2, start2, len2}},
                        .tag_count = 2
                },
                true
        );

        update_rt_plus_fields(patch, dirty);
    }

    return dirty ? std::optional<radio_state_patch_t>(patch) : std::nullopt;
}

void RdsGroupDecoder::log_station_flags(uint16_t b, int group_type, bool version_b, int tp) {
    const char version = version_b ? 'B' : 'A';
    if (group_type == 0 || (group_type == 15 && version_b)) {
        // TA and legacy M/S occupy adjacent bits in these groups.
        const int ta_ms = (b >> 3) & 3;
        if (tp != state_.last_tp || ta_ms != state_.last_ta_ms) {
            log_(
                    "rds",
                    "flags pi=%04x group=%d%c B=%04x TP=%d TA=%d MS=%d",
                    state_.pi,
                    group_type,
                    version,
                    b,
                    tp,
                    ta_ms >> 1,
                    ta_ms & 1
            );
            state_.last_ta_ms = ta_ms;
        }
    } else if (tp != state_.last_tp) {
        log_(
                "rds",
                "flags pi=%04x group=%d%c B=%04x TP=%d",
                state_.pi,
                group_type,
                version,
                b,
                tp
        );
    }
}

void RdsGroupDecoder::update_rt_plus_fields(radio_state_patch_t &patch, bool &dirty) {
    const auto &values = rt_plus_.fields().values;

    for (size_t type = 1; type < values.size(); ++type) {
        auto &published = state_.rtplus_fields.values[type];

        if (published != values[type]) {
            published = values[type];
            patch.rt_plus[type] = published.c_str();
            dirty = true;
        }
    }
}
