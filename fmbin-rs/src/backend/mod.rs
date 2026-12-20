pub mod factory;
pub mod hci_qcom;
pub mod mediatek;
pub mod qcom_controls;
pub mod v4l2_base;
pub mod v4l2_exynos;
pub mod v4l2_qcom;

use crate::radio::config::{SignalThreshold, StartupConfig, StartupRegion};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(i32)]
pub enum BackendKind {
    None = 0,
    V4l2Qcom = 1,
    V4l2Rtc6226 = 2,
    V4l2Exynos = 3,
    HciQcom = 4,
    MediaTek = 5,
}

impl BackendKind {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::V4l2Qcom => "v4l2_qcom",
            Self::V4l2Rtc6226 => "v4l2_rtc6226",
            Self::V4l2Exynos => "v4l2_exynos",
            Self::HciQcom => "hci_qcom",
            Self::MediaTek => "mediatek",
            Self::None => "none",
        }
    }
}

pub type BackendResult<T = ()> = Result<T, &'static str>;

pub trait Backend: Send + Sync {
    fn kind(&self) -> BackendKind;
    fn init(&self) -> BackendResult;
    fn enable(&self, config: &StartupConfig) -> BackendResult;
    fn disable(&self) -> BackendResult;
    fn set_frequency(&self, frequency_khz: u32) -> BackendResult;
    fn jump(&self, direction: i32) -> BackendResult<u32>;
    fn seek(&self, direction: i32) -> BackendResult;
    fn set_power_mode(&self, low_power: bool) -> BackendResult;
    fn set_stereo(&self, enabled: bool) -> BackendResult;
    fn set_volume(&self, _volume: i32) -> BackendResult {
        Ok(())
    }
    fn set_antenna(&self, antenna: i32) -> BackendResult;
    fn set_region(&self, region: StartupRegion) -> BackendResult;
    fn set_spacing(&self, spacing_khz: i32) -> BackendResult;
    fn search(&self) -> BackendResult;
    fn cancel_search(&self) -> BackendResult;
    fn start_spectrum(&self) -> BackendResult {
        Err("ERR_UNSUPPORTED")
    }
    fn cancel_spectrum(&self) -> BackendResult {
        Ok(())
    }
    fn set_auto_af(&self, enabled: bool) -> BackendResult;
    fn set_soft_mute(&self, enabled: bool) -> BackendResult;
    fn set_notch_filter(&self, mode: i32) -> BackendResult;
    fn set_signal_threshold(&self, threshold: SignalThreshold) -> BackendResult;
    fn set_slimbus(&self, enabled: bool) -> BackendResult;
    fn set_extended_signal_info(&self, _enabled: bool) {}
    fn request_signal_metric(&self) -> bool;
    fn shutdown(&self);
}
