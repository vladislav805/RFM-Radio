use crate::radio::config::StartupRegion;

pub const FM_EMPHASIS_75_US: i32 = 0;
pub const FM_EMPHASIS_50_US: i32 = 1;

pub const FM_RDS_STANDARD_RBDS: i32 = 0;
pub const FM_RDS_STANDARD_RDS: i32 = 1;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RegionProfile {
    pub lower_frequency_khz: u32,
    pub upper_frequency_khz: u32,
    pub emphasis: i32,
    pub rds_standard: i32,
    pub legacy_band: i32,
    pub helium_region: i32,
}

const EUROPE_PROFILE: RegionProfile = RegionProfile {
    lower_frequency_khz: 87_500,
    upper_frequency_khz: 108_000,
    emphasis: FM_EMPHASIS_50_US,
    rds_standard: FM_RDS_STANDARD_RDS,
    legacy_band: 1,
    helium_region: 1,
};

const UNITED_STATES_PROFILE: RegionProfile = RegionProfile {
    lower_frequency_khz: 87_500,
    upper_frequency_khz: 108_000,
    emphasis: FM_EMPHASIS_75_US,
    rds_standard: FM_RDS_STANDARD_RBDS,
    legacy_band: 1,
    helium_region: 0,
};

const JAPAN_PROFILE: RegionProfile = RegionProfile {
    lower_frequency_khz: 76_000,
    upper_frequency_khz: 95_000,
    emphasis: FM_EMPHASIS_50_US,
    rds_standard: FM_RDS_STANDARD_RDS,
    legacy_band: 2,
    helium_region: 2,
};

const JAPAN_WIDE_PROFILE: RegionProfile = RegionProfile {
    lower_frequency_khz: 76_000,
    upper_frequency_khz: 108_000,
    emphasis: FM_EMPHASIS_50_US,
    rds_standard: FM_RDS_STANDARD_RDS,
    legacy_band: 3,
    helium_region: 3,
};

pub const fn get_region_profile(region: StartupRegion) -> &'static RegionProfile {
    match region {
        StartupRegion::Europe => &EUROPE_PROFILE,
        StartupRegion::UnitedStates => &UNITED_STATES_PROFILE,
        StartupRegion::Japan => &JAPAN_PROFILE,
        StartupRegion::JapanWide => &JAPAN_WIDE_PROFILE,
    }
}

pub const fn clamp_frequency_to_region(profile: &RegionProfile, frequency_khz: u32) -> u32 {
    if frequency_khz < profile.lower_frequency_khz {
        profile.lower_frequency_khz
    } else if frequency_khz > profile.upper_frequency_khz {
        profile.upper_frequency_khz
    } else {
        frequency_khz
    }
}
