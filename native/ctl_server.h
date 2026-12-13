#pragma once

#include "rt_plus_types.h"

#ifdef __cplusplus
extern "C" {
#endif

#include <limits.h>

#define RADIO_PATCH_ABSENT_INT -1
#define RADIO_PATCH_ABSENT_METRIC INT_MIN
#define RADIO_PATCH_CLEAR_METRIC (INT_MIN + 1)

typedef struct {
    int frequency_khz;
    const char *ps;
    const char *rt;
    const char *pi;
    const char *country;
    int pty;
    const char *ptyn;
    const char *ct;
    int tp; // 0/1, or RADIO_PATCH_ABSENT_INT in unrelated patches.
    int ta; // 0/1, or RADIO_PATCH_ABSENT_INT in unrelated patches.
    const char *ms; // "music", "speech", "", or nullptr when absent.
    const int *af_khz;
    int af_count;
    int stereo;
    int rmssi;
    int sinr;
    const char *rt_plus[kRdsRtpContentTypeTableSize];
} radio_state_patch_t;

typedef struct {
    int code;
    const char *data;
} response_t;

typedef response_t (*fm_srv_callback)(const char *);

void reset_ctl_server_state_for_test(void);
int init_server(
        fm_srv_callback request_callback,
        void (*poll_signal_metric)(void),
        const char *backend_name
);
radio_state_patch_t radio_state_patch_empty(void);
radio_state_patch_t make_station_metadata_reset_patch(void);
bool send_radio_state_patch(const radio_state_patch_t *patch);
bool send_native_event(const char *type);
bool send_search_progress(int count);
bool send_search_done(const int *frequencies_khz, int count);

#ifdef __cplusplus
}
#endif
