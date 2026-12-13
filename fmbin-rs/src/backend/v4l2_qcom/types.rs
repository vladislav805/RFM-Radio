pub const DEFAULT_LOWER_FREQUENCY_KHZ: u32 = 87_500;
pub const DEFAULT_UPPER_FREQUENCY_KHZ: u32 = 108_000;

pub const TAVARUA_BUF_SEARCH_LIST: usize = 0;
pub const TAVARUA_BUF_EVENTS: usize = 1;
pub const TAVARUA_BUF_RT_RDS: usize = 2;
pub const TAVARUA_BUF_PS_RDS: usize = 3;
pub const TAVARUA_BUF_RAW_RDS: usize = 4;
pub const TAVARUA_BUF_AF_LIST: usize = 5;
pub const TAVARUA_BUF_RT_PLUS: usize = 11;
pub const TAVARUA_BUF_ERT: usize = 12;

/// Raw group mask bit enabling group 3A (RT+/ERT ODA discovery).
pub const V4L2_QCOM_RDS_3A_GROUP_MASK: i32 = 0x40;
/// Raw group mask bit enabling group 1A (ECC slow labelling).
pub const V4L2_QCOM_RDS_1A_GROUP_MASK: i32 = 0x04;
/// Combined raw RDS group mask written to `V4L2_CTRL_RDS_GROUP_MASK`.
pub const V4L2_QCOM_RDS_RAW_GROUP_MASK: i32 =
    V4L2_QCOM_RDS_3A_GROUP_MASK | V4L2_QCOM_RDS_1A_GROUP_MASK;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum V4l2BootstrapMode {
    Direct,
    FirmwareThenDirect,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(i32)]
pub enum FmTunerState {
    Off = 0,
    Rx = 1,
    Tx = 2,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(i32)]
pub enum ChannelSpace {
    Space200Khz = 0,
    Space100Khz = 1,
    Space50Khz = 2,
}

impl ChannelSpace {
    pub fn from_khz(spacing_khz: i32) -> Self {
        match spacing_khz {
            50 => Self::Space50Khz,
            200 => Self::Space200Khz,
            _ => Self::Space100Khz,
        }
    }

    pub const fn step_khz(self) -> u32 {
        match self {
            Self::Space200Khz => 200,
            Self::Space100Khz => 100,
            Self::Space50Khz => 50,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(i32)]
pub enum RdsSystem {
    Rbds = 0,
    Rds = 1,
    None = 2,
}

impl RdsSystem {
    pub fn from_vendor(value: i32) -> Self {
        match value {
            0 => Self::Rbds,
            1 => Self::Rds,
            _ => Self::None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(i32)]
pub enum StereoMode {
    Mono = 0,
    Stereo = 1,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(i32)]
pub enum PowerMode {
    Normal = 0,
    Low = 1,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(i32)]
pub enum MuteMode {
    NoMute = 0,
    MuteRight = 1,
    MuteLeft = 2,
    MuteBoth = 3,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(i32)]
pub enum SearchMode {
    Seek = 0,
    Scan = 1,
}

#[derive(Clone, Copy, Debug)]
pub struct FmConfigData {
    pub emphasis: i32,
    pub spacing: ChannelSpace,
    pub antenna: u8,
}

#[derive(Clone, Copy, Debug)]
pub struct FmCurrentStorage {
    pub stereo_type: StereoMode,
    pub space_type: ChannelSpace,
    pub state: FmTunerState,
}

impl Default for FmCurrentStorage {
    fn default() -> Self {
        Self {
            stereo_type: StereoMode::Stereo,
            space_type: ChannelSpace::Space100Khz,
            state: FmTunerState::Off,
        }
    }
}
