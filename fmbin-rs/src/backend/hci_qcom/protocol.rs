//! Qualcomm FM HCI protocol opcodes, event codes, masks, and wire payload codecs.
//!
//! Mirrored from Qualcomm's `libfm-hci.so` / Helium HCI controller ABI across Android 10..15.
//! All structs serialize/deserialize explicitly in little-endian wire order matching the C ABI.

pub const FM_HC_STATUS_SUCCESS: u8 = 0;

/// Packs a Qualcomm FM HCI opcode from 6-bit OGF and 10-bit OCF.
pub const fn hci_opcode_pack(ogf: u16, ocf: u16) -> u16 {
    (ocf & 0x03FF) | (ogf << 10)
}

pub const HCI_OGF_RECV_CTRL: u16 = 0x0013;
pub const HCI_OGF_COMMON_CTRL: u16 = 0x0015;
pub const HCI_OGF_DIAGNOSTIC: u16 = 0x003F;

// Receiver control commands (OGF 0x13).
pub const HCI_OP_ENABLE_RECV: u16 = hci_opcode_pack(HCI_OGF_RECV_CTRL, 0x0001);
pub const HCI_OP_DISABLE_RECV: u16 = hci_opcode_pack(HCI_OGF_RECV_CTRL, 0x0002);
pub const HCI_OP_SET_RECV_CONF: u16 = hci_opcode_pack(HCI_OGF_RECV_CTRL, 0x0004);
pub const HCI_OP_SET_MUTE_MODE: u16 = hci_opcode_pack(HCI_OGF_RECV_CTRL, 0x0005);
pub const HCI_OP_SET_STEREO_MODE: u16 = hci_opcode_pack(HCI_OGF_RECV_CTRL, 0x0006);
pub const HCI_OP_SET_ANTENNA: u16 = hci_opcode_pack(HCI_OGF_RECV_CTRL, 0x0007);
pub const HCI_OP_SET_SIGNAL_THRESHOLD: u16 = hci_opcode_pack(HCI_OGF_RECV_CTRL, 0x0008);
pub const HCI_OP_GET_STATION_PARAM: u16 = hci_opcode_pack(HCI_OGF_RECV_CTRL, 0x000A);
pub const HCI_OP_SEARCH_STATIONS: u16 = hci_opcode_pack(HCI_OGF_RECV_CTRL, 0x000E);
pub const HCI_OP_CANCEL_SEARCH: u16 = hci_opcode_pack(HCI_OGF_RECV_CTRL, 0x0011);
pub const HCI_OP_SET_RDS_GRP_MASK: u16 = hci_opcode_pack(HCI_OGF_RECV_CTRL, 0x0012);
pub const HCI_OP_SET_RDS_GRP_PROC: u16 = hci_opcode_pack(HCI_OGF_RECV_CTRL, 0x0013);
pub const HCI_OP_SET_NOTCH_FILTER: u16 = hci_opcode_pack(HCI_OGF_RECV_CTRL, 0x0015);
pub const HCI_OP_SET_EVENT_MASK: u16 = hci_opcode_pack(HCI_OGF_RECV_CTRL, 0x0016);
pub const HCI_OP_SET_CH_DET_THRESHOLD: u16 = hci_opcode_pack(HCI_OGF_RECV_CTRL, 0x0017);
pub const HCI_OP_GET_CH_DET_THRESHOLD: u16 = hci_opcode_pack(HCI_OGF_RECV_CTRL, 0x0018);

// Common and diagnostic commands (OGF 0x15 / 0x3F).
pub const HCI_OP_TUNE_STATION: u16 = hci_opcode_pack(HCI_OGF_COMMON_CTRL, 0x0001);
pub const HCI_OP_ENABLE_SLIMBUS: u16 = hci_opcode_pack(HCI_OGF_DIAGNOSTIC, 0x000E);

// FM HCI event codes.
pub const HCI_EV_TUNE_STATUS: u8 = 0x01;
pub const HCI_EV_RDS_LOCK_STATUS: u8 = 0x02;
pub const HCI_EV_STEREO_STATUS: u8 = 0x03;
pub const HCI_EV_SERVICE_AVAILABLE: u8 = 0x04;
pub const HCI_EV_SEARCH_PROGRESS: u8 = 0x05;
pub const HCI_EV_RDS_RX_DATA: u8 = 0x08;
pub const HCI_EV_PROGRAM_SERVICE: u8 = 0x09;
pub const HCI_EV_RADIO_TEXT: u8 = 0x0A;
pub const HCI_EV_AF_LIST: u8 = 0x0B;
pub const HCI_EV_CMD_COMPLETE: u8 = 0x0F;
pub const HCI_EV_CMD_STATUS: u8 = 0x10;
pub const HCI_EV_SEARCH_COMPLETE: u8 = 0x12;
pub const HCI_EV_EXT_COUNTRY_CODE: u8 = 0x17;
pub const HCI_EV_RT_PLUS_ID: u8 = 0x18;
pub const HCI_EV_RT_PLUS_TAG: u8 = 0x19;
pub const HCI_EV_HW_ERR: u8 = 0x1A;

// Event mask bits for `HCI_OP_SET_EVENT_MASK`.
pub const HCI_EVENT_SIG_LEVEL: u8 = 1 << 0;
pub const HCI_EVENT_RDS_SYNC: u8 = 1 << 1;
pub const HCI_EVENT_AUDIO_CTRL: u8 = 1 << 2;
pub const HCI_EVENT_MASK_NORMAL: u8 =
    HCI_EVENT_SIG_LEVEL | HCI_EVENT_RDS_SYNC | HCI_EVENT_AUDIO_CTRL;

/// Processed RDS group flags for `HCI_OP_SET_RDS_GRP_PROC`.
/// `0xEF` enables hardware PS, RT, AF list, ECC, and RT+ processing while leaving
/// bit 4 (auto-AF jump) controlled separately by the `auto_af` setting.
pub const HCI_RDS_PROC_NORMAL_MASK: i32 = 0xEF;
pub const HCI_RDS_PROC_AF_JUMP_BIT: i32 = 1 << 4;

/// Raw RDS group pass-through mask for `HCI_OP_SET_RDS_GRP_MASK`:
/// bits 3 and 5 match Helium's ODA/RT+ discovery mask (`0x28`); bits 8 (4A CT)
/// and 20 (10A PTYN) keep extra groups flowing over `HCI_EV_RDS_RX_DATA`.
pub const HCI_RAW_RDS_GROUP_MASK_DEFAULT: u32 = (1 << 3) | (1 << 5) | (1 << 8) | (1 << 20);

/// Each `HCI_EV_RDS_RX_DATA` group carries 8 bytes of block A..D data followed by
/// 4 `blockStatus` bytes: low 3 bits identify the block (1=A, 2=B, 3=C, 4=C', 5=D)
/// and upper 5 bits carry error status. Empirically on Qualcomm WCN3990:
/// `(status & 0xF8) == 0x78` (`0x79/0x7A/0x7B/0x7C/0x7D`) denotes an error-free block,
/// while values `0x00..0x28` correlate with CRC errors.
pub const HCI_RAW_RDS_GROUP_BYTES_WITH_STATUS: usize = 12;
pub const HCI_RAW_RDS_BLOCK_STATUS_MASK: u8 = 0xF8;
pub const HCI_RAW_RDS_BLOCK_STATUS_VALID: u8 = 0x78;

// Channel spacing codes for `HciFmRecvConfReq::ch_spacing`.
pub const HCI_SPACING_200_KHZ: u8 = 0;
pub const HCI_SPACING_100_KHZ: u8 = 1;
pub const HCI_SPACING_50_KHZ: u8 = 2;

// Search mode and direction codes for `HciFmSearchStationReq`.
pub const HCI_SEARCH_MODE_SEEK: u8 = 0;
pub const HCI_SEARCH_MODE_SCAN: u8 = 1;
pub const HCI_SEARCH_DIR_UP: u8 = 0;
pub const HCI_SEARCH_DIR_DOWN: u8 = 1;

pub const fn map_spacing_to_hci(spacing_khz: i32) -> u8 {
    match spacing_khz {
        50 => HCI_SPACING_50_KHZ,
        200 => HCI_SPACING_200_KHZ,
        _ => HCI_SPACING_100_KHZ,
    }
}

/// Wire layout of `hci_fm_recv_conf_req` (12 bytes).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HciFmRecvConfReq {
    pub emphasis: u8,
    pub ch_spacing: u8,
    pub rds_std: u8,
    pub hlsi: u8,
    pub band_low_limit: i32,
    pub band_high_limit: i32,
}

impl HciFmRecvConfReq {
    pub fn to_bytes(self) -> [u8; 12] {
        let mut out = [0u8; 12];
        out[0] = self.emphasis;
        out[1] = self.ch_spacing;
        out[2] = self.rds_std;
        out[3] = self.hlsi;
        out[4..8].copy_from_slice(&self.band_low_limit.to_le_bytes());
        out[8..12].copy_from_slice(&self.band_high_limit.to_le_bytes());
        out
    }
}

/// Wire layout of `hci_fm_mute_mode_req` (2 bytes).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HciFmMuteModeReq {
    pub hard_mute: u8,
    pub soft_mute: u8,
}

impl HciFmMuteModeReq {
    pub const fn to_bytes(self) -> [u8; 2] {
        [self.hard_mute, self.soft_mute]
    }
}

/// Wire layout of `hci_fm_stereo_mode_req` (4 bytes).
/// Helium HCI encodes `stereo_mode`: `0 = stereo`, `1 = mono`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HciFmStereoModeReq {
    pub stereo_mode: u8,
    pub sig_blend: u8,
    pub intf_blend: u8,
    pub most_switch: u8,
}

impl HciFmStereoModeReq {
    pub const fn to_bytes(self) -> [u8; 4] {
        [
            self.stereo_mode,
            self.sig_blend,
            self.intf_blend,
            self.most_switch,
        ]
    }
}

/// Wire layout of `hci_fm_search_station_req` (3 bytes).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HciFmSearchStationReq {
    pub srch_mode: u8,
    pub scan_time: u8,
    pub srch_dir: u8,
}

impl HciFmSearchStationReq {
    pub const fn to_bytes(self) -> [u8; 3] {
        [self.srch_mode, self.scan_time, self.srch_dir]
    }
}

/// Wire layout of `hci_fm_rds_grp_req` (12 bytes: 4B mask + 4B buf_size + 1B flag + 3B C struct tail padding).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HciFmRdsGrpReq {
    pub rds_grp_enable_mask: i32,
    pub rds_buf_size: i32,
    pub en_rds_change_filter: u8,
}

impl HciFmRdsGrpReq {
    pub fn to_bytes(self) -> [u8; 12] {
        let mut out = [0u8; 12];
        out[0..4].copy_from_slice(&self.rds_grp_enable_mask.to_le_bytes());
        out[4..8].copy_from_slice(&self.rds_buf_size.to_le_bytes());
        out[8] = self.en_rds_change_filter;
        out
    }
}

/// Wire layout of `hci_fm_ch_det_threshold` (4 bytes).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HciFmChDetThreshold {
    pub sinr: i8,
    pub sinr_samples: i8,
    pub low_th: i8,
    pub high_th: i8,
}

impl HciFmChDetThreshold {
    pub fn from_bytes(bytes: &[u8]) -> Option<Self> {
        if bytes.len() < 4 {
            return None;
        }

        Some(Self {
            sinr: bytes[0] as i8,
            sinr_samples: bytes[1] as i8,
            low_th: bytes[2] as i8,
            high_th: bytes[3] as i8,
        })
    }

    pub const fn to_bytes(self) -> [u8; 4] {
        [
            self.sinr as u8,
            self.sinr_samples as u8,
            self.low_th as u8,
            self.high_th as u8,
        ]
    }
}

/// Packed wire layout of `hci_ev_tune_status` (12 bytes).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HciEvTuneStatus {
    pub sub_event: u8,
    pub station_freq: i32,
    pub serv_avble: u8,
    pub rssi: i8,
    pub stereo_prg: u8,
    pub rds_sync_status: u8,
    pub mute_mode: u8,
    pub sinr: i8,
    pub intf_det_th: u8,
}

impl HciEvTuneStatus {
    pub const SIZE: usize = 12;

    pub fn from_bytes(bytes: &[u8]) -> Option<Self> {
        if bytes.len() < Self::SIZE {
            return None;
        }

        Some(Self {
            sub_event: bytes[0],
            station_freq: i32::from_le_bytes([bytes[1], bytes[2], bytes[3], bytes[4]]),
            serv_avble: bytes[5],
            rssi: bytes[6] as i8,
            stereo_prg: bytes[7],
            rds_sync_status: bytes[8],
            mute_mode: bytes[9],
            sinr: bytes[10] as i8,
            intf_det_th: bytes[11],
        })
    }

    #[cfg(test)]
    pub fn to_bytes(self) -> [u8; Self::SIZE] {
        let mut out = [0u8; Self::SIZE];
        out[0] = self.sub_event;
        out[1..5].copy_from_slice(&self.station_freq.to_le_bytes());
        out[5] = self.serv_avble;
        out[6] = self.rssi as u8;
        out[7] = self.stereo_prg;
        out[8] = self.rds_sync_status;
        out[9] = self.mute_mode;
        out[10] = self.sinr as u8;
        out[11] = self.intf_det_th;
        out
    }
}
