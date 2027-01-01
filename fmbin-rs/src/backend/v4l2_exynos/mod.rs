//! Samsung Exynos S610 (`s610-radio`) V4L2 FM backend facade.

pub mod protocol;
pub mod rds;
mod search;
mod spectrum;
mod state;
mod tuner;

#[cfg(test)]
mod tests;

use std::sync::Arc;
use std::sync::atomic::Ordering;

use crate::backend::v4l2_exynos::search::WorkerKind;
use crate::backend::v4l2_exynos::state::ExynosCore;
use crate::backend::v4l2_exynos::tuner::get_exynos_band_bounds;
use crate::backend::{Backend, BackendKind, BackendResult};
use crate::log_msg;
use crate::protocol::state::{EventSink, MetricPatch};
use crate::radio::config::{SignalThreshold, StartupConfig, StartupRegion, StereoMode};
use crate::sys::v4l2::{self, RealV4l2Device, V4l2Device};

const ERR_FAILED: &str = "ERR_FAILED";
const ERR_CANT_SET_REGION: &str = "ERR_CNS_REG";

pub struct V4l2ExynosBackend {
    core: Arc<ExynosCore>,
}

impl V4l2ExynosBackend {
    pub fn new(sink: Arc<dyn EventSink>) -> Self {
        Self::with_deps(Arc::new(RealV4l2Device), sink)
    }

    pub fn with_deps(dev: Arc<dyn V4l2Device>, sink: Arc<dyn EventSink>) -> Self {
        Self {
            core: ExynosCore::new(dev, sink),
        }
    }

    #[cfg(test)]
    fn with_deps_and_stop_timeout(
        dev: Arc<dyn V4l2Device>,
        sink: Arc<dyn EventSink>,
        search_stop_timeout_ms: u64,
    ) -> Self {
        Self {
            core: ExynosCore::new_with_stop_timeout(dev, sink, search_stop_timeout_ms),
        }
    }
}

impl Drop for V4l2ExynosBackend {
    fn drop(&mut self) {
        self.shutdown();
    }
}

impl Backend for V4l2ExynosBackend {
    fn kind(&self) -> BackendKind {
        BackendKind::V4l2Exynos
    }

    fn init(&self) -> BackendResult {
        let _ioctl = self.core.ioctl_lock.lock().unwrap();

        if self.core.open_device() {
            Ok(())
        } else {
            Err(ERR_FAILED)
        }
    }

    fn enable(&self, config: &StartupConfig) -> BackendResult {
        let stereo = config.stereo.v4l2_stereo()?;

        log_msg!(
            self.core.log,
            "enable",
            "requested freq={} region={} spacing={} stereo={} soft_mute={}",
            config.frequency_khz,
            config.region.as_str(),
            config.spacing_khz,
            i32::from(stereo),
            i32::from(config.soft_mute)
        );

        if !self.core.stop_search_thread() {
            log_msg!(
                self.core.log,
                "enable",
                "rejected: previous search worker still active"
            );
            return Err(ERR_FAILED);
        }

        if !self.core.stop_rds_thread() {
            log_msg!(
                self.core.log,
                "enable",
                "rejected: previous RDS worker still active"
            );
            return Err(ERR_FAILED);
        }

        {
            let _ioctl = self.core.ioctl_lock.lock().unwrap();

            if !self.core.open_device() {
                return Err(ERR_FAILED);
            }

            self.core.apply_mute(true);
            self.core.v4l2.set_ctrl(
                protocol::S610_CID_RSSI_TH,
                protocol::S610_DEFAULT_RSSI_THRESHOLD,
            );
            self.core.v4l2.set_ctrl(
                protocol::S610_CID_IF_COUNT1,
                protocol::S610_DEFAULT_IF_COUNT1,
            );
            self.core.v4l2.set_ctrl(
                protocol::S610_CID_IF_COUNT2,
                protocol::S610_DEFAULT_IF_COUNT2,
            );
            self.core.v4l2.set_ctrl(
                protocol::S610_CID_SOFT_STEREO_BLEND_COEFF,
                protocol::S610_DEFAULT_BLEND_COEFF,
            );
            self.core
                .v4l2
                .set_ctrl(protocol::S610_CID_SOFT_STEREO_BLEND, 0);

            if !self.core.apply_band(config.region) {
                self.core.v4l2.close_device();
                return Err(ERR_CANT_SET_REGION);
            }

            if !self.core.apply_spacing(config.spacing_khz) {
                self.core.v4l2.close_device();
                return Err(ERR_FAILED);
            }

            if let Some(fd) = self.core.v4l2.fd() {
                let tuner = v4l2::V4l2Tuner {
                    index: 0,
                    audmode: if stereo {
                        v4l2::V4L2_TUNER_MODE_STEREO
                    } else {
                        v4l2::V4L2_TUNER_MODE_MONO
                    },
                    ..v4l2::V4l2Tuner::default()
                };

                if self.core.v4l2.dev.set_tuner(fd, &tuner).is_err() {
                    log_msg!(self.core.log, "enable", "warning: VIDIOC_S_TUNER failed");
                }
            }

            {
                let mut vol = self.core.volume.lock().unwrap();
                let target = vol.desired;

                if self
                    .core
                    .v4l2
                    .set_ctrl(protocol::S610_CID_AUDIO_VOLUME, target)
                {
                    vol.applied = Some(target);
                }
            }

            self.core.reset_rds_state();

            if !self.core.apply_rds(true) {
                log_msg!(self.core.log, "enable", "warning: failed to enable raw RDS");
            }

            if !self.core.apply_frequency_khz(config.frequency_khz) {
                self.core.apply_rds(false);
                self.core.v4l2.close_device();
                return Err(ERR_FAILED);
            }

            self.core.drain_rds_fifo();

            if !self.core.apply_mute(false) {
                self.core.apply_rds(false);
                self.core.v4l2.close_device();
                return Err(ERR_FAILED);
            }

            self.core.enabled.store(true, Ordering::Release);
        }

        self.core.start_rds_thread();
        self.core.publish_state(
            Some(self.core.current_frequency_khz.load(Ordering::Acquire) as i32),
            Some(stereo),
            MetricPatch::Absent,
            MetricPatch::Absent,
        );
        let _ = self.core.publish_metrics();
        Ok(())
    }

    fn disable(&self) -> BackendResult {
        log_msg!(self.core.log, "disable", "requested");
        self.core.enabled.store(false, Ordering::Release);
        let search_stopped = self.core.stop_search_thread();

        if search_stopped {
            let _ioctl = self.core.ioctl_lock.lock().unwrap();

            if self.core.v4l2.fd().is_some() {
                self.core.apply_mute(true);
                self.core.apply_rds(false);
            }
        }

        let rds_stopped = self.core.stop_rds_thread();

        if search_stopped && rds_stopped {
            let _ioctl = self.core.ioctl_lock.lock().unwrap();

            if self.core.v4l2.fd().is_some() {
                self.core.v4l2.close_device();
                self.core.volume.lock().unwrap().applied = None;
            }
        }

        self.core.sink.send_native_event("disabled");

        if search_stopped && rds_stopped {
            Ok(())
        } else {
            Err(ERR_FAILED)
        }
    }

    fn set_frequency(&self, frequency_khz: u32) -> BackendResult {
        if self.core.is_busy() {
            return Err(ERR_FAILED);
        }

        let ok = {
            let _ioctl = self.core.ioctl_lock.lock().unwrap();

            if self.core.v4l2.fd().is_none() {
                return Err(ERR_FAILED);
            }

            self.core.reset_rds_state();
            let ok = self.core.apply_frequency_khz(frequency_khz);

            if ok {
                self.core.rds_generation.fetch_add(1, Ordering::AcqRel);
            }

            ok
        };

        if ok {
            self.core.publish_state(
                Some(self.core.current_frequency_khz.load(Ordering::Acquire) as i32),
                None,
                MetricPatch::Absent,
                MetricPatch::Absent,
            );
            Ok(())
        } else {
            Err(ERR_FAILED)
        }
    }

    fn jump(&self, direction: i32) -> BackendResult<u32> {
        if self.core.is_busy() {
            return Err(ERR_FAILED);
        }

        let region = *self.core.region.lock().unwrap();
        let (lower_khz, upper_khz) = get_exynos_band_bounds(region);
        let spacing = self.core.spacing_khz.load(Ordering::Acquire) as i32;
        let step = if spacing > 0 { spacing } else { 100 };
        let delta = if direction >= 0 { step } else { -step };

        let cur = self.core.current_frequency_khz.load(Ordering::Acquire) as i32;
        let mut target = cur + delta;

        if target > upper_khz as i32 {
            target = lower_khz as i32;
        } else if target < lower_khz as i32 {
            target = upper_khz as i32;
        }

        self.set_frequency(target as u32)?;
        Ok(self.core.current_frequency_khz.load(Ordering::Acquire))
    }

    fn seek(&self, direction: i32) -> BackendResult {
        if !self.core.enabled.load(Ordering::Acquire) {
            return Err(ERR_FAILED);
        }

        if self.core.start_worker(WorkerKind::Seek(direction)) {
            Ok(())
        } else {
            Err(ERR_FAILED)
        }
    }

    fn set_power_mode(&self, low_power: bool) -> BackendResult {
        if self.core.is_busy() {
            return Err(ERR_FAILED);
        }

        let _ioctl = self.core.ioctl_lock.lock().unwrap();

        if self.core.v4l2.fd().is_none() {
            return Err(ERR_FAILED);
        }

        if self.core.apply_rds(!low_power) {
            Ok(())
        } else {
            Err(ERR_FAILED)
        }
    }

    fn set_stereo(&self, mode: StereoMode) -> BackendResult {
        let enabled = mode.v4l2_stereo()?;

        if self.core.is_busy() {
            return Err(ERR_FAILED);
        }

        let ok = {
            let _ioctl = self.core.ioctl_lock.lock().unwrap();

            let Some(fd) = self.core.v4l2.fd() else {
                return Err(ERR_FAILED);
            };

            let tuner = v4l2::V4l2Tuner {
                index: 0,
                audmode: if enabled {
                    v4l2::V4L2_TUNER_MODE_STEREO
                } else {
                    v4l2::V4L2_TUNER_MODE_MONO
                },
                ..v4l2::V4l2Tuner::default()
            };
            self.core.v4l2.dev.set_tuner(fd, &tuner).is_ok()
        };

        if ok {
            self.core.publish_state(
                None,
                Some(enabled),
                MetricPatch::Absent,
                MetricPatch::Absent,
            );
            Ok(())
        } else {
            Err(ERR_FAILED)
        }
    }

    fn set_volume(&self, volume: i32) -> BackendResult {
        let clamped = volume.clamp(0, 15);
        {
            let mut vol = self.core.volume.lock().unwrap();
            vol.desired = clamped;

            if self.core.is_busy() {
                return Ok(());
            }
        }

        let _ioctl = self.core.ioctl_lock.lock().unwrap();
        let mut vol = self.core.volume.lock().unwrap();

        if self.core.v4l2.fd().is_none() {
            return Ok(());
        }

        let target = vol.desired;

        if self
            .core
            .v4l2
            .set_ctrl(protocol::S610_CID_AUDIO_VOLUME, target)
        {
            vol.applied = Some(target);
            Ok(())
        } else {
            Err(ERR_FAILED)
        }
    }

    fn set_antenna(&self, _antenna: i32) -> BackendResult {
        Ok(())
    }

    fn set_region(&self, region: StartupRegion) -> BackendResult {
        if self.core.is_busy() {
            return Err(ERR_FAILED);
        }

        let retuned_khz = {
            let _ioctl = self.core.ioctl_lock.lock().unwrap();

            if self.core.v4l2.fd().is_none() {
                return Err(ERR_FAILED);
            }

            if !self.core.apply_band(region) {
                return Err(ERR_CANT_SET_REGION);
            }

            let (lower_khz, upper_khz) = get_exynos_band_bounds(region);
            let cur = self.core.current_frequency_khz.load(Ordering::Acquire);
            let clamped = cur.clamp(lower_khz, upper_khz);

            if clamped != cur {
                self.core.reset_rds_state();

                if !self.core.apply_frequency_khz(clamped) {
                    return Err(ERR_FAILED);
                }

                self.core.rds_generation.fetch_add(1, Ordering::AcqRel);
                Some(self.core.current_frequency_khz.load(Ordering::Acquire))
            } else {
                None
            }
        };

        if let Some(freq) = retuned_khz {
            self.core.publish_state(
                Some(freq as i32),
                None,
                MetricPatch::Absent,
                MetricPatch::Absent,
            );
        }

        Ok(())
    }

    fn set_spacing(&self, spacing_khz: i32) -> BackendResult {
        if self.core.is_busy() {
            return Err(ERR_FAILED);
        }

        let _ioctl = self.core.ioctl_lock.lock().unwrap();

        if self.core.v4l2.fd().is_none() {
            return Err(ERR_FAILED);
        }

        if self.core.apply_spacing(spacing_khz) {
            Ok(())
        } else {
            Err(ERR_FAILED)
        }
    }

    fn search(&self) -> BackendResult {
        if self.core.v4l2.fd().is_none() {
            return Err(ERR_FAILED);
        }

        if self.core.start_worker(WorkerKind::Search) {
            Ok(())
        } else {
            Err(ERR_FAILED)
        }
    }

    fn cancel_search(&self) -> BackendResult {
        if self.core.stop_search_thread() {
            Ok(())
        } else {
            Err(ERR_FAILED)
        }
    }

    fn start_spectrum(&self) -> BackendResult {
        if self.core.v4l2.fd().is_none() || !self.core.enabled.load(Ordering::Acquire) {
            return Err(ERR_FAILED);
        }

        if self.core.start_worker(WorkerKind::Spectrum) {
            Ok(())
        } else {
            Err(ERR_FAILED)
        }
    }

    fn cancel_spectrum(&self) -> BackendResult {
        if !self.core.spectrum_active.load(Ordering::Acquire) {
            return Ok(());
        }

        if self.core.stop_search_thread() {
            Ok(())
        } else {
            Err(ERR_FAILED)
        }
    }

    fn set_auto_af(&self, _enabled: bool) -> BackendResult {
        Ok(())
    }

    fn set_soft_mute(&self, _enabled: bool) -> BackendResult {
        // use_soft_mute is hardcoded TRUE in Samsung's S610 kernel driver.
        Ok(())
    }

    fn set_notch_filter(&self, _mode: i32) -> BackendResult {
        Ok(())
    }

    fn set_signal_threshold(&self, threshold: SignalThreshold) -> BackendResult {
        let preset = threshold.preset();
        let rssi_th = (preset.s610_rssi_dbm as u8) as i32;
        log_msg!(
            self.core.log,
            "search",
            "set signal_threshold={} dbm={} rssi_th={rssi_th}",
            threshold.as_str(),
            preset.s610_rssi_dbm
        );

        if !self.core.enabled.load(Ordering::Acquire) {
            return Err(ERR_FAILED);
        }

        if self.core.v4l2.set_ctrl(protocol::S610_CID_RSSI_TH, rssi_th) {
            Ok(())
        } else {
            Err(ERR_FAILED)
        }
    }

    fn set_slimbus(&self, _enabled: bool) -> BackendResult {
        Ok(())
    }

    fn request_signal_metric(&self) -> bool {
        self.core.publish_metrics()
    }

    fn shutdown(&self) {
        self.core.enabled.store(false, Ordering::Release);
        let search_stopped = self.core.stop_search_thread();

        if search_stopped {
            let _ioctl = self.core.ioctl_lock.lock().unwrap();

            if self.core.v4l2.fd().is_some() {
                self.core.apply_mute(true);
                self.core.apply_rds(false);
            }
        }

        let rds_stopped = self.core.stop_rds_thread();

        if search_stopped && rds_stopped {
            let _ioctl = self.core.ioctl_lock.lock().unwrap();

            if self.core.v4l2.fd().is_some() {
                self.core.v4l2.close_device();
                self.core.volume.lock().unwrap().applied = None;
            }
        }
    }
}
