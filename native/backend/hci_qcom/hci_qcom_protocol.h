#pragma once

#include <cstdint>

// Frozen C ABI exported by Qualcomm's libfm-hci.so across Android 10..15.
// Wraps HIDL vendor.qti.hardware.fm@1.0::IFmHci and AIDL IFmHci transparently.

constexpr int kFmHcStatusSuccess = 0;

using fm_hci_event_cb_t = int (*)(unsigned char *buf);
using fm_hci_close_done_cb_t = int (*)(void);

struct fm_hci_callbacks_t {
    fm_hci_event_cb_t process_event;
    fm_hci_close_done_cb_t fm_hci_close_done;
};

struct fm_hci_hal_t {
    void *hci;
    void *hal;
    fm_hci_callbacks_t *cb;
};

struct fm_command_header_t {
    uint16_t opcode;
    uint8_t len;
    uint8_t params[];
} __attribute__((packed));

struct fm_event_header_t {
    uint8_t evt_code;
    uint8_t evt_len;
    uint8_t params[];
} __attribute__((packed));

using fn_fm_hci_init = int (*)(fm_hci_hal_t *hal_hci);
using fn_fm_hci_transmit = int (*)(void *p_hci, fm_command_header_t *hdr);
using fn_fm_hci_close = void (*)(void *p_hci);

// Injectable transport hooks for unit tests and runtime libfm-hci.so loading.
struct FmHciTransport {
    fn_fm_hci_init init = nullptr;
    fn_fm_hci_transmit transmit = nullptr;
    fn_fm_hci_close close = nullptr;
};

// Qualcomm FM HCI opcode helper (6-bit OGF, 10-bit OCF).
constexpr uint16_t hci_opcode_pack(uint16_t ogf, uint16_t ocf) {
    return static_cast<uint16_t>((ocf & 0x03FFU) | (ogf << 10U));
}

constexpr uint16_t kHciOgfRecvCtrl = 0x0013;
constexpr uint16_t kHciOgfCommonCtrl = 0x0015;
constexpr uint16_t kHciOgfDiagnostic = 0x003F;

// Receiver control commands (OGF 0x13).
constexpr uint16_t kHciOpEnableRecv = hci_opcode_pack(kHciOgfRecvCtrl, 0x0001);
constexpr uint16_t kHciOpDisableRecv = hci_opcode_pack(kHciOgfRecvCtrl, 0x0002);
constexpr uint16_t kHciOpSetRecvConf = hci_opcode_pack(kHciOgfRecvCtrl, 0x0004);
constexpr uint16_t kHciOpSetMuteMode = hci_opcode_pack(kHciOgfRecvCtrl, 0x0005);
constexpr uint16_t kHciOpSetStereoMode = hci_opcode_pack(kHciOgfRecvCtrl, 0x0006);
constexpr uint16_t kHciOpSetAntenna = hci_opcode_pack(kHciOgfRecvCtrl, 0x0007);
constexpr uint16_t kHciOpSetSignalThreshold = hci_opcode_pack(kHciOgfRecvCtrl, 0x0008);
constexpr uint16_t kHciOpGetStationParam = hci_opcode_pack(kHciOgfRecvCtrl, 0x000A);
constexpr uint16_t kHciOpSearchStations = hci_opcode_pack(kHciOgfRecvCtrl, 0x000E);
constexpr uint16_t kHciOpCancelSearch = hci_opcode_pack(kHciOgfRecvCtrl, 0x0011);
constexpr uint16_t kHciOpSetRdsGrpMask = hci_opcode_pack(kHciOgfRecvCtrl, 0x0012);
constexpr uint16_t kHciOpSetRdsGrpProc = hci_opcode_pack(kHciOgfRecvCtrl, 0x0013);
constexpr uint16_t kHciOpSetNotchFilter = hci_opcode_pack(kHciOgfRecvCtrl, 0x0015);
constexpr uint16_t kHciOpSetEventMask = hci_opcode_pack(kHciOgfRecvCtrl, 0x0016);
constexpr uint16_t kHciOpSetChDetThreshold = hci_opcode_pack(kHciOgfRecvCtrl, 0x0017);
constexpr uint16_t kHciOpGetChDetThreshold = hci_opcode_pack(kHciOgfRecvCtrl, 0x0018);

// Common and diagnostic commands (OGF 0x15 / 0x3F).
constexpr uint16_t kHciOpTuneStation = hci_opcode_pack(kHciOgfCommonCtrl, 0x0001);
constexpr uint16_t kHciOpEnableSlimbus = hci_opcode_pack(kHciOgfDiagnostic, 0x000E);

// FM HCI event codes.
constexpr uint8_t kHciEvTuneStatus = 0x01;
constexpr uint8_t kHciEvRdsLockStatus = 0x02;
constexpr uint8_t kHciEvStereoStatus = 0x03;
constexpr uint8_t kHciEvServiceAvailable = 0x04;
constexpr uint8_t kHciEvSearchProgress = 0x05;
constexpr uint8_t kHciEvRdsRxData = 0x08;
constexpr uint8_t kHciEvProgramService = 0x09;
constexpr uint8_t kHciEvRadioText = 0x0A;
constexpr uint8_t kHciEvAfList = 0x0B;
constexpr uint8_t kHciEvCmdComplete = 0x0F;
constexpr uint8_t kHciEvCmdStatus = 0x10;
constexpr uint8_t kHciEvSearchComplete = 0x12;
constexpr uint8_t kHciEvExtCountryCode = 0x17;
constexpr uint8_t kHciEvRtPlusId = 0x18;
constexpr uint8_t kHciEvRtPlusTag = 0x19;
constexpr uint8_t kHciEvHwErr = 0x1A;

// Event mask bits for kHciOpSetEventMask.
constexpr uint8_t kHciEventSigLevel = 1U << 0U;
constexpr uint8_t kHciEventRdsSync = 1U << 1U;
constexpr uint8_t kHciEventAudioCtrl = 1U << 2U;
constexpr uint8_t kHciEventMaskNormal = kHciEventSigLevel | kHciEventRdsSync | kHciEventAudioCtrl;

// Processed RDS group flags for kHciOpSetRdsGrpProc.
// 0xEF enables hardware PS, RT, AF list, ECC, and RT+ processing while leaving
// bit 4 (auto-AF jump) controlled separately by the auto_af setting.
constexpr int32_t kHciRdsProcNormalMask = 0xEF;
constexpr int32_t kHciRdsProcAfJumpBit = 1 << 4;

// Raw RDS group pass-through mask for kHciOpSetRdsGrpMask:
// bits 3 and 5 match Helium's ODA/RT+ discovery mask (0x28); bits 8 (4A CT)
// and 20 (10A PTYN) keep extra groups flowing over HCI_EV_RDS_RX_DATA.
constexpr uint32_t kHciRawRdsGroupMaskDefault =
        (1U << 3U) | (1U << 5U) | (1U << 8U) | (1U << 20U);

// Each HCI_EV_RDS_RX_DATA group carries 8 bytes of block A..D data followed by
// 4 blockStatus bytes: low 3 bits identify the block (1=A, 2=B, 3=C, 4=C', 5=D)
// and upper 5 bits carry error status. Observed empirically on Qualcomm WCN3990:
// (status & 0xF8) == 0x78 (0x79/0x7A/0x7B/0x7C/0x7D) denotes an error-free block,
// while values 0x00..0x28 correlate with CRC errors. Failure mode is safe: only
// extra raw groups (4A/10A) are filtered; hardware PS/RT/AF/ECC/RT+ are unaffected.
constexpr size_t kHciRawRdsGroupBytesWithStatus = 12;
constexpr uint8_t kHciRawRdsBlockStatusMask = 0xF8U;
constexpr uint8_t kHciRawRdsBlockStatusValid = 0x78U;

// Channel spacing codes for hci_fm_recv_conf_req::ch_spacing.
constexpr char kHciSpacing200Khz = 0;
constexpr char kHciSpacing100Khz = 1;
constexpr char kHciSpacing50Khz = 2;

// Search mode and direction codes for hci_fm_search_station_req.
constexpr char kHciSearchModeSeek = 0;
constexpr char kHciSearchModeScan = 1;
constexpr char kHciSearchDirUp = 0;
constexpr char kHciSearchDirDown = 1;

// Unpacked request layouts matching Qualcomm's Helium HCI controller ABI.
struct hci_fm_recv_conf_req {
    char emphasis;
    char ch_spacing;
    char rds_std;
    char hlsi;
    int32_t band_low_limit;
    int32_t band_high_limit;
};

struct hci_fm_mute_mode_req {
    char hard_mute;
    char soft_mute;
};

struct hci_fm_stereo_mode_req {
    char stereo_mode;
    char sig_blend;
    char intf_blend;
    char most_switch;
};

struct hci_fm_search_station_req {
    char srch_mode;
    char scan_time;
    char srch_dir;
};

struct hci_fm_rds_grp_req {
    int32_t rds_grp_enable_mask;
    int32_t rds_buf_size;
    char en_rds_change_filter;
};

struct hci_fm_ch_det_threshold {
    int8_t sinr;
    int8_t sinr_samples;
    int8_t low_th;
    int8_t high_th;
};

// Packed event payload layouts.
struct hci_ev_tune_status {
    uint8_t sub_event;
    int32_t station_freq;
    uint8_t serv_avble;
    int8_t rssi;
    uint8_t stereo_prg;
    uint8_t rds_sync_status;
    uint8_t mute_mode;
    int8_t sinr;
    uint8_t intf_det_th;
} __attribute__((packed));

static_assert(sizeof(hci_fm_recv_conf_req) == 12, "hci_fm_recv_conf_req ABI size");
static_assert(sizeof(hci_fm_rds_grp_req) == 12, "hci_fm_rds_grp_req ABI size");
static_assert(sizeof(hci_fm_mute_mode_req) == 2, "hci_fm_mute_mode_req ABI size");
static_assert(sizeof(hci_fm_stereo_mode_req) == 4, "hci_fm_stereo_mode_req ABI size");
static_assert(sizeof(hci_fm_search_station_req) == 3, "hci_fm_search_station_req ABI size");
static_assert(sizeof(hci_fm_ch_det_threshold) == 4, "hci_fm_ch_det_threshold ABI size");
static_assert(sizeof(hci_ev_tune_status) == 12, "hci_ev_tune_status ABI size");
