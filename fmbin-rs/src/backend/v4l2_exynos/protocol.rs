//! Samsung Exynos S610 FM driver (`radio-s610.c` / `fm_low.c`) V4L2 control IDs and constants.
//!
//! Mirrored from LineageOS `android_hardware_samsung_slsi_fm` / Samsung kernel `s610_radio.h`.

/// S610 V4L2 frequency multiplier (`FAC_VALUE` in Samsung's `radio-s610.c`).
/// The driver divides `v4l2_frequency.frequency` by 16000 to obtain kHz (unlike standard 62.5 Hz units).
pub const S610_FREQ_MULTIPLIER: u32 = 16_000;

/// Standard V4L2 hardware audio volume control (`0..15`, attenuates upstream of PCM capture).
pub const S610_CID_AUDIO_VOLUME: u32 = 0x0098_0905;

/// Standard V4L2 audio mute control (S610 polarity: `0 = mute`, `1 = unmute`).
pub const S610_CID_AUDIO_MUTE: u32 = 0x0098_0909;

/// `V4L2_CID_FM_RX_CLASS_BASE + 1` selects de-emphasis (`1 = 50 us`, `2 = 75 us`).
pub const S610_CID_TUNE_DEEMPHASIS: u32 = 0x00a1_0901;

/// S610 inverted mute polarity: `0` mutes hardware audio output.
pub const S610_MUTE_ON: i32 = 0;

/// S610 inverted mute polarity: `1` unmutes hardware audio output.
pub const S610_MUTE_OFF: i32 = 1;

/// Initial hardware volume step (`0..15`) matching Samsung stock controller defaults.
pub const S610_DEFAULT_VOLUME: i32 = 6;

/// Custom S610 V4L2 control base (`V4L2_CID_USER_S610_BASE = 0x00980900 + 0x1070`).
pub const S610_CID_USER_BASE: u32 = 0x0098_1970;

/// Channel spacing index (`0 = 50 kHz`, `1 = 100 kHz`, `2 = 200 kHz`).
pub const S610_CID_CH_SPACING: u32 = S610_CID_USER_BASE + 0x01;

/// Band selector matching `region_configs[]` in `radio-s610.c`.
pub const S610_CID_CH_BAND: u32 = S610_CID_USER_BASE + 0x02;

/// Soft stereo blend toggle (`0 = default`).
pub const S610_CID_SOFT_STEREO_BLEND: u32 = S610_CID_USER_BASE + 0x03;

/// Soft stereo blend coefficient (stock default `3172`).
pub const S610_CID_SOFT_STEREO_BLEND_COEFF: u32 = S610_CID_USER_BASE + 0x04;

/// Soft mute coefficient (left at driver default `0x1B16`; `use_soft_mute` is hardcoded TRUE in `fm_low.c`).
pub const S610_CID_SOFT_MUTE_COEFF: u32 = S610_CID_USER_BASE + 0x05;

/// Live RSSI readout (returns raw unsigned byte; backend sign-extends low byte to dBm).
pub const S610_CID_RSSI_CURR: u32 = S610_CID_USER_BASE + 0x06;

/// Live SNR readout (clamped to `[-128, 127]` before JSON emission).
pub const S610_CID_SNR_CURR: u32 = S610_CID_USER_BASE + 0x07;

/// Write `1` to cancel an in-flight blocking `VIDIOC_S_HW_FREQ_SEEK`.
pub const S610_CID_SEEK_CANCEL: u32 = S610_CID_USER_BASE + 0x08;

/// Seek mode written before each `VIDIOC_S_HW_FREQ_SEEK` (`4 = AUTONOMOUS_SEARCH_MODE_NEXT`).
pub const S610_CID_SEEK_MODE: u32 = S610_CID_USER_BASE + 0x09;

/// RDS mode bitmask (`0 = off`, `1 = raw 3-byte blocks`, `5 = in-kernel parser` — do not use 5).
pub const S610_CID_RDS_ON: u32 = S610_CID_USER_BASE + 0x0A;

/// IF count threshold 1 (stock default `4800`).
pub const S610_CID_IF_COUNT1: u32 = S610_CID_USER_BASE + 0x0B;

/// IF count threshold 2 (stock default `5600`).
pub const S610_CID_IF_COUNT2: u32 = S610_CID_USER_BASE + 0x0C;

/// Seek/scan RSSI threshold as raw unsigned byte (`156` = `-100` dBm).
pub const S610_CID_RSSI_TH: u32 = S610_CID_USER_BASE + 0x0D;

/// Kernel driver version control.
pub const S610_CID_KERNEL_VER: u32 = S610_CID_USER_BASE + 0x0E;

/// Soft stereo blend reference control.
pub const S610_CID_SOFT_STEREO_BLEND_REF: u32 = S610_CID_USER_BASE + 0x0F;

// S610 band identifiers matching `region_configs[]` in `radio-s610.c`.
pub const S610_BAND_EU_US: i32 = 0;
pub const S610_BAND_JAPAN: i32 = 1;
pub const S610_BAND_JAPAN_WIDE: i32 = 2;

// S610 spacing indices matching `fm_freq_steps[]` in the S610 driver.
pub const S610_SPACING_50_KHZ: i32 = 0;
pub const S610_SPACING_100_KHZ: i32 = 1;
pub const S610_SPACING_200_KHZ: i32 = 2;

// S610 RDS modes (`FM_RDS_ENABLE = 1`, `RDS_PARSER_ENABLE = 4`).
// Stock Samsung app writes 5 (`1 | 4`); `fmbin` writes `1` to receive raw 3-byte blocks.
pub const S610_RDS_DISABLE: i32 = 0;
pub const S610_RDS_ENABLE_RAW: i32 = 1;

/// Maps to `FM_TUNER_AUTONOMOUS_SEARCH_MODE_NEXT` in `radio-s610.c`.
pub const S610_SEEK_MODE_NEXT: i32 = 4;

// Tuning/seek defaults observed in Samsung's `FmRadioController_slsi`.
pub const S610_DEFAULT_RSSI_THRESHOLD: i32 = 156;
pub const S610_DEFAULT_IF_COUNT1: i32 = 4800;
pub const S610_DEFAULT_IF_COUNT2: i32 = 5600;
pub const S610_DEFAULT_BLEND_COEFF: i32 = 3172;

// S610 raw RDS 3-byte tuple layout (`fm_rds_write_data` in `fm_rds.c`).
pub const S610_RDS_BLOCK_SIZE: usize = 3;
pub const S610_RDS_BLK_TYPE_MASK: u8 = 0x07;
pub const S610_RDS_ERRORS_SHIFT: u8 = 3;
pub const S610_RDS_ERRORS_MASK: u8 = 0x03;

pub const S610_RDS_BLK_A: u8 = 0;
pub const S610_RDS_BLK_B: u8 = 1;
pub const S610_RDS_BLK_C: u8 = 2;
pub const S610_RDS_BLK_D: u8 = 3;
pub const S610_RDS_BLK_C_PRIME: u8 = 4;
