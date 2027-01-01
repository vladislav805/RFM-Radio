use crate::radio::region::{
    MAX_SUPPORTED_FREQUENCY_KHZ, MIN_SUPPORTED_FREQUENCY_KHZ, get_region_profile,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StartupRegion {
    Europe,
    UnitedStates,
    Japan,
    JapanWide,
}

impl StartupRegion {
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "eu" => Some(Self::Europe),
            "us" => Some(Self::UnitedStates),
            "jp" => Some(Self::Japan),
            "jp_wide" => Some(Self::JapanWide),
            _ => None,
        }
    }

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Europe => "eu",
            Self::UnitedStates => "us",
            Self::Japan => "jp",
            Self::JapanWide => "jp_wide",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SignalThreshold {
    VeryWeak,
    Weak,
    Strong,
    VeryStrong,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SignalThresholdPreset {
    pub qcom_signal_level: i32,
    pub sinr_threshold_db: i32,
    pub rtc6226_rssi_dbuv: i32,
    pub s610_rssi_dbm: i32,
}

impl SignalThreshold {
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "very_weak" => Some(Self::VeryWeak),
            "weak" => Some(Self::Weak),
            "strong" => Some(Self::Strong),
            "very_strong" => Some(Self::VeryStrong),
            _ => None,
        }
    }

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::VeryWeak => "very_weak",
            Self::Weak => "weak",
            Self::Strong => "strong",
            Self::VeryStrong => "very_strong",
        }
    }

    pub const fn preset(self) -> SignalThresholdPreset {
        match self {
            Self::VeryWeak => SignalThresholdPreset {
                qcom_signal_level: 0,
                sinr_threshold_db: 0,
                rtc6226_rssi_dbuv: 4,
                s610_rssi_dbm: -105,
            },
            Self::Weak => SignalThresholdPreset {
                qcom_signal_level: 1,
                sinr_threshold_db: 3,
                rtc6226_rssi_dbuv: 8,
                s610_rssi_dbm: -100,
            },
            Self::Strong => SignalThresholdPreset {
                qcom_signal_level: 2,
                sinr_threshold_db: 8,
                rtc6226_rssi_dbuv: 16,
                s610_rssi_dbm: -96,
            },
            Self::VeryStrong => SignalThresholdPreset {
                qcom_signal_level: 3,
                sinr_threshold_db: 16,
                rtc6226_rssi_dbuv: 24,
                s610_rssi_dbm: -90,
            },
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum StereoMode {
    #[default]
    Auto,
    PreferStereo,
    Mono,
}

impl StereoMode {
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "auto" => Some(Self::Auto),
            "prefer_stereo" => Some(Self::PreferStereo),
            "mono" => Some(Self::Mono),
            _ => None,
        }
    }

    pub(crate) fn v4l2_stereo(self) -> Result<bool, &'static str> {
        match self {
            Self::Auto => Ok(true),
            Self::Mono => Ok(false),
            Self::PreferStereo => Err("ERR_UNSUPPORTED"),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StartupConfig {
    pub frequency_khz: u32,
    pub region: StartupRegion,
    pub spacing_khz: i32,
    pub stereo: StereoMode,
    pub soft_mute: bool,
    pub antenna: i32,
    pub auto_af: bool,
}

impl Default for StartupConfig {
    fn default() -> Self {
        Self {
            frequency_khz: 0,
            region: StartupRegion::Europe,
            spacing_khz: 0,
            stereo: StereoMode::Auto,
            soft_mute: true,
            antenna: 0,
            auto_af: false,
        }
    }
}

fn parse_strict_i32(value: &str) -> Option<i32> {
    if value.is_empty() || value.starts_with('+') {
        return None;
    }

    value.parse::<i32>().ok()
}

fn parse_bool_flag(value: &str) -> Option<bool> {
    match parse_strict_i32(value)? {
        0 => Some(false),
        1 => Some(true),
        _ => None,
    }
}

pub fn parse_spacing_khz(value: &str) -> Option<i32> {
    let spacing = parse_strict_i32(value)?;
    matches!(spacing, 50 | 100 | 200).then_some(spacing)
}

pub fn parse_startup_config<S: AsRef<str>>(args: &[S]) -> Result<StartupConfig, &'static str> {
    if args.len() != 8 || args[0].as_ref() != "enable" {
        return Err("enable requires seven named parameters");
    }

    let mut frequency_khz: Option<u32> = None;
    let mut region: Option<StartupRegion> = None;
    let mut spacing_khz: Option<i32> = None;
    let mut stereo: Option<StereoMode> = None;
    let mut soft_mute: Option<bool> = None;
    let mut antenna: Option<i32> = None;
    let mut auto_af: Option<bool> = None;

    for arg in &args[1..] {
        let arg = arg.as_ref();

        let Some((name, value)) = arg.split_once('=') else {
            return Err("expected name=value parameter");
        };

        if name.is_empty() || value.is_empty() {
            return Err("expected name=value parameter");
        }

        match name {
            "freq" => {
                if frequency_khz.is_some() {
                    return Err("duplicate freq");
                }

                let freq = parse_strict_i32(value)
                    .filter(|&f| {
                        (MIN_SUPPORTED_FREQUENCY_KHZ as i32..=MAX_SUPPORTED_FREQUENCY_KHZ as i32)
                            .contains(&f)
                    })
                    .ok_or("invalid freq")?;
                frequency_khz = Some(freq as u32);
            }
            "region" => {
                if region.is_some() {
                    return Err("duplicate region");
                }

                region = Some(StartupRegion::parse(value).ok_or("invalid region")?);
            }
            "spacing" => {
                if spacing_khz.is_some() {
                    return Err("duplicate spacing");
                }

                spacing_khz = Some(parse_spacing_khz(value).ok_or("invalid spacing")?);
            }
            "stereo" => {
                if stereo.is_some() {
                    return Err("duplicate stereo");
                }

                stereo = Some(StereoMode::parse(value).ok_or("invalid stereo")?);
            }
            "soft_mute" => {
                if soft_mute.is_some() {
                    return Err("duplicate soft_mute");
                }

                soft_mute = Some(parse_bool_flag(value).ok_or("invalid soft_mute")?);
            }
            "antenna" => {
                if antenna.is_some() {
                    return Err("duplicate antenna");
                }

                let ant = parse_strict_i32(value)
                    .filter(|&a| (0..=255).contains(&a))
                    .ok_or("invalid antenna")?;
                antenna = Some(ant);
            }
            "af" => {
                if auto_af.is_some() {
                    return Err("duplicate af");
                }

                auto_af = Some(parse_bool_flag(value).ok_or("invalid af")?);
            }
            _ => return Err("unknown parameter"),
        }
    }

    let (
        Some(frequency_khz),
        Some(region),
        Some(spacing_khz),
        Some(stereo),
        Some(soft_mute),
        Some(antenna),
        Some(auto_af),
    ) = (
        frequency_khz,
        region,
        spacing_khz,
        stereo,
        soft_mute,
        antenna,
        auto_af,
    )
    else {
        return Err("missing required parameter");
    };

    let profile = get_region_profile(region);

    if frequency_khz < profile.lower_frequency_khz || frequency_khz > profile.upper_frequency_khz {
        return Err("freq outside region");
    }

    Ok(StartupConfig {
        frequency_khz,
        region,
        spacing_khz,
        stereo,
        soft_mute,
        antenna,
        auto_af,
    })
}
