#pragma once

#include <stddef.h>
#include <stdint.h>

#include "../qcom_fm_controls.h"

constexpr int kV4l2CtrlIrisFreq        = 0x0098092f;
constexpr int kV4l2CtrlIrisSeek        = 0x00980930;
constexpr int kV4l2CtrlIrisUpperBand   = 0x00980931;
constexpr int kV4l2CtrlIrisLowerBand   = 0x00980932;
constexpr int kV4l2CtrlIrisAudioMode   = 0x00980933;
constexpr int kV4l2CtrlIrisRmssi       = 0x00980934;
constexpr int kV4l2CtrlEnableSlimbus   = 0x00980940;

typedef void (*enb_result_cb)(void);
typedef void (*tune_rsp_cb)(int freq);
typedef void (*seek_rsp_cb)(int freq);
typedef void (*scan_rsp_cb)(void);
typedef void (*srch_list_rsp_cb)(uint16_t *scan_tbl);
typedef void (*stereo_mode_cb)(bool status);
typedef void (*rds_avl_sts_cb)(bool status);
typedef void (*af_list_cb)(uint16_t *af_list);
typedef void (*rt_cb)(char *rt);
typedef void (*ps_cb)(char *ps);
typedef void (*oda_cb)(void);
typedef void (*rt_plus_cb)(char *rt_plus);
typedef void (*ert_cb)(char *ert);
typedef void (*disable_cb)(void);
typedef void (*callback_thread_event)(unsigned int evt);
typedef void (*rds_grp_cntrs_cb)(char *rds_params);
typedef void (*rds_grp_cntrs_ext_cb)(char *rds_params);
typedef void (*fm_peek_cb)(char *peek_rsp);
typedef void (*fm_ssbi_peek_cb)(char *ssbi_peek_rsp);
typedef void (*fm_agc_gain_cb)(char *agc_gain_rsp);
typedef void (*fm_ch_det_th_cb)(char *ch_det_rsp);
typedef void (*fm_ecc_evt_cb)(char *ecc_rsp);
typedef void (*fm_sig_thr_cb)(int val, int status);
typedef void (*fm_get_ch_det_thrs_cb)(int val, int status);
typedef void (*fm_def_data_rd_cb)(int val, int status);
typedef void (*fm_get_blnd_cb)(int val, int status);
typedef void (*fm_set_ch_det_thrs_cb)(int status);
typedef void (*fm_def_data_wrt_cb)(int status);
typedef void (*fm_set_blnd_cb)(int status);
typedef void (*fm_get_stn_prm_cb)(int val, int status);
typedef void (*fm_get_stn_dbg_prm_cb)(int val, int status);
typedef void (*fm_enable_slimbus_cb)(int status);
typedef void (*fm_enable_softmute_cb)(int status);

// Vendor callback table passed to fm_helium.so via hal_init().
// Field order and types must match the binary ABI of fm_helium.so exactly.
typedef struct {
    // Size of this struct in bytes.
    size_t size;

    // Receiver enabled (STATE=RX) completed.
    enb_result_cb enabled_cb;

    // Tune completed; carries tuned frequency in kHz.
    tune_rsp_cb tune_cb;

    // Seek completed (or terminal SEARCH_COMPLETE for scan); carries frequency in kHz.
    seek_rsp_cb seek_cmpl_cb;

    // Next station found during scan; caller reads current frequency via get_fm_ctrl.
    scan_rsp_cb scan_next_cb;

    // Station list search completed; carries relative 50 kHz offsets payload.
    srch_list_rsp_cb srch_list_cb;

    // Audio stereo/mono reception state changed.
    stereo_mode_cb stereo_status_cb;

    // RDS synchronization lock gained or lost.
    rds_avl_sts_cb rds_avail_status_cb;

    // Alternative Frequencies (AF) list updated; carries hci_ev_af_list payload.
    af_list_cb af_list_update_cb;

    // RadioText (RT) payload received.
    rt_cb rt_update_cb;

    // Program Service (PS), PI, and PTY payload received.
    ps_cb ps_update_cb;

    // Open Data Application (ODA) carrier detected (group 3A).
    oda_cb oda_update_cb;

    // RadioText+ (RT+) tag payload received.
    rt_plus_cb rt_plus_update_cb;

    // Enhanced RadioText (eRT, UTF-16) payload received.
    ert_cb ert_update_cb;

    // Receiver disabled (STATE=OFF) completed.
    disable_cb disabled_cb;

    // Standard RDS group error/block counters response.
    rds_grp_cntrs_cb rds_grp_cntrs_rsp_cb;

    // Extended RDS group counters response.
    rds_grp_cntrs_ext_cb rds_grp_cntrs_ext_rsp_cb;

    // RIVA register/memory peek response.
    fm_peek_cb fm_peek_rsp_cb;

    // SSBI register peek response.
    fm_ssbi_peek_cb fm_ssbi_peek_rsp_cb;

    // AGC gain state read response.
    fm_agc_gain_cb fm_agc_gain_rsp_cb;

    // Channel detection threshold read response.
    fm_ch_det_th_cb fm_ch_det_th_rsp_cb;

    // Extended Country Code (ECC, group 1A) payload received.
    fm_ecc_evt_cb ext_country_code_cb;

    // HAL worker thread lifecycle event (started/stopped).
    callback_thread_event thread_evt_cb;

    // Signal threshold getter response.
    fm_sig_thr_cb fm_get_sig_thres_cb;

    // Channel detection threshold getter response.
    fm_get_ch_det_thrs_cb fm_get_ch_det_thr_cb;

    // Default data read response.
    fm_def_data_rd_cb fm_def_data_read_cb;

    // Stereo blend table getter response.
    fm_get_blnd_cb fm_get_blend_cb;

    // Channel detection threshold setter status response.
    fm_set_ch_det_thrs_cb fm_set_ch_det_thr_cb;

    // Default data write status response.
    fm_def_data_wrt_cb fm_def_data_write_cb;

    // Stereo blend table setter status response.
    fm_set_blnd_cb fm_set_blend_cb;

    // Station parameter (RMSSI/SINR) read response.
    fm_get_stn_prm_cb fm_get_station_param_cb;

    // Station debug parameter read response.
    fm_get_stn_dbg_prm_cb fm_get_station_debug_param_cb;

    // Slimbus audio transport toggle status response.
    fm_enable_slimbus_cb enable_slimbus_cb;

    // Soft mute toggle status response.
    fm_enable_softmute_cb enable_softmute_cb;
} fm_hal_callbacks_t;

// Entrypoint interface exported as FM_HELIUM_LIB_INTERFACE by fm_helium.so.
struct fm_interface_t {
    // Registers the callback table and initializes the HAL library.
    int (*hal_init)(const fm_hal_callbacks_t *p_cb);

    // Sets a V4L2/vendor FM control by ID and value.
    int (*set_fm_ctrl)(int opcode, int val);

    // Reads a V4L2/vendor FM control (or triggers an async read) by ID.
    int (*get_fm_ctrl)(int opcode, int *val);
};

// Big-endian 16-bit relative frequency offset in 50 kHz units from band lower edge.
struct hci_ev_rel_freq {
    // High byte of the relative 50 kHz channel offset.
    char rel_freq_msb;

    // Low byte of the relative 50 kHz channel offset.
    char rel_freq_lsb;
};

// Vendor station-list search completion payload (capped at 20 stations).
struct hci_ev_srch_list_compl {
    // Number of valid entries in rel_freq.
    char num_stations_found;

    // Relative 50 kHz channel offsets from the lower band edge.
    struct hci_ev_rel_freq rel_freq[20];
};

// Packed vendor Alternative Frequencies (AF) list payload.
struct hci_ev_af_list {
    // Currently tuned frequency in kHz.
    int tune_freq;

    // Station Program Identification (PI) code.
    short pi_code;

    // Number of AF entries packed into af_list.
    uint8_t af_size;

    // Raw array of AF entries (32-bit kHz values).
    char af_list[200];
} __attribute__((packed));
