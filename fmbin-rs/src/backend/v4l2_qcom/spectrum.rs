//! 50 kHz FM band spectrum sweep worker for [`QcomCore`] (Qualcomm V4L2 Iris & RTC6226).

use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;

use crate::backend::v4l2_qcom::protocol;
use crate::backend::v4l2_qcom::state::{QcomCore, QcomVariant};
use crate::log_msg;
use crate::radio::config::StartupRegion;
use crate::radio::region::get_region_profile;
use crate::radio::spectrum::{
    SPECTRUM_SAMPLES_PER_FREQ, SPECTRUM_STEP_KHZ, median_i32, spectrum_frequencies,
};

impl QcomCore {
    pub(super) fn stop_spectrum_thread(&self) {
        self.spectrum_cancel.store(true, Ordering::Release);
        self.spectrum_tune_cond.notify_all();

        if let Some(handle) = self.spectrum_thread.lock().unwrap().take() {
            let _ = handle.join();
        }
    }

    fn spectrum_tune_and_wait(&self, freq_khz: u32) -> bool {
        let seq_before = *self.spectrum_tune_seq.lock().unwrap();

        if !self.apply_frequency_khz(freq_khz) {
            return false;
        }

        let guard = self.spectrum_tune_seq.lock().unwrap();
        let _ = self
            .spectrum_tune_cond
            .wait_timeout_while(guard, Duration::from_millis(250), |seq| {
                *seq == seq_before
                    && !self.spectrum_cancel.load(Ordering::Acquire)
                    && self.enabled.load(Ordering::Acquire)
            })
            .unwrap();
        true
    }

    pub(super) fn spectrum_worker(
        self: &Arc<Self>,
        saved_freq: u32,
        saved_spacing: protocol::ChannelSpace,
        region: StartupRegion,
    ) {
        let profile = get_region_profile(region);
        let freqs = spectrum_frequencies(
            profile.lower_frequency_khz,
            profile.upper_frequency_khz,
            SPECTRUM_STEP_KHZ,
        );
        let settle_us = self.spectrum_settle_ms.load(Ordering::Acquire) * 1000;
        let sample_gap_us = self.spectrum_sample_gap_ms.load(Ordering::Acquire) * 1000;

        log_msg!(
            self.log,
            "spectrum",
            "sweep start lower_khz={} upper_khz={} points={} saved_khz={saved_freq}",
            profile.lower_frequency_khz,
            profile.upper_frequency_khz,
            freqs.len()
        );

        let muted = self.apply_mute(true);
        let spacing_changed = saved_spacing != protocol::ChannelSpace::Space50Khz
            && self.apply_spacing(protocol::ChannelSpace::Space50Khz);

        let mut cancelled = false;

        for freq in freqs {
            if self.spectrum_cancel.load(Ordering::Acquire) || !self.enabled.load(Ordering::Acquire)
            {
                cancelled = true;
                break;
            }

            if !self.spectrum_tune_and_wait(freq) {
                continue;
            }

            if self.spectrum_cancel.load(Ordering::Acquire) || !self.enabled.load(Ordering::Acquire)
            {
                cancelled = true;
                break;
            }

            if settle_us > 0 {
                self.sys.sleep_us(settle_us);
            }

            let mut rmssi_samples = Vec::with_capacity(SPECTRUM_SAMPLES_PER_FREQ);
            let mut sinr_samples = Vec::with_capacity(SPECTRUM_SAMPLES_PER_FREQ);
            let read_sinr =
                self.variant != QcomVariant::Rtc6226 && self.sinr_supported.load(Ordering::Acquire);

            for sample_idx in 0..SPECTRUM_SAMPLES_PER_FREQ {
                if self.spectrum_cancel.load(Ordering::Acquire)
                    || !self.enabled.load(Ordering::Acquire)
                {
                    cancelled = true;
                    break;
                }

                if let Some((rmssi, _)) = self.read_rmssi_raw() {
                    rmssi_samples.push(rmssi);
                }

                if read_sinr {
                    if let Some(sinr) = self.read_sinr() {
                        sinr_samples.push(sinr);
                    } else {
                        self.sinr_supported.store(false, Ordering::Release);
                    }
                }

                if sample_idx + 1 < SPECTRUM_SAMPLES_PER_FREQ && sample_gap_us > 0 {
                    self.sys.sleep_us(sample_gap_us);
                }
            }

            if cancelled {
                break;
            }

            self.sink.send_spectrum_point(
                freq as i32,
                median_i32(&mut rmssi_samples),
                median_i32(&mut sinr_samples),
            );
        }

        if self.enabled.load(Ordering::Acquire) {
            if spacing_changed {
                let _ = self.apply_spacing(saved_spacing);
            }

            if saved_freq > 0 {
                let _ = self.spectrum_tune_and_wait(saved_freq);
            }

            if muted {
                let _ = self.unmute(None);
            }
        }

        self.spectrum_active.store(false, Ordering::Release);
        self.spectrum_cancel.store(false, Ordering::Release);
        self.metric_resume_at_ms.store(0, Ordering::Release);
        log_msg!(
            self.log,
            "spectrum",
            "sweep done cancelled={}",
            i32::from(cancelled)
        );
        self.sink.send_spectrum_done(cancelled);
    }
}
