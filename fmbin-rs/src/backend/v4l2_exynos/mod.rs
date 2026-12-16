pub mod controls;
pub mod rds_decoder;

#[cfg(test)]
mod tests;

use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use crate::backend::v4l2_base::V4l2Handle;

use crate::backend::v4l2_exynos::rds_decoder::S610RdsDecoder;
use crate::backend::{Backend, BackendKind, BackendResult};
use crate::log::Logger;
use crate::log_msg;
use crate::protocol::state::{EventSink, MetricPatch, RadioStatePatch};
use crate::radio::config::{SignalThreshold, StartupConfig, StartupRegion};
use crate::radio::region::{FM_EMPHASIS_75_US, get_region_profile};
use crate::radio::scan::{ScanAddResult, ScanResultCollector};
use crate::sys::signal::{self, ThreadHandle};
use crate::sys::v4l2::{self, RealV4l2Device, V4l2Device};

const EXYNOS_LOG: Logger = Logger::new("exynos");
const ERR_FAILED: &str = "ERR_FAILED";
const ERR_CANT_SET_REGION: &str = "ERR_CNS_REG";
const RDS_POLL_TIMEOUT_MS: i32 = 50;
const RDS_THREAD_STOP_MAX_ATTEMPTS: usize = 100;
const RDS_THREAD_STOP_POLL_US: u64 = 10_000;
const RDS_READ_BUFFER_BYTES: usize = 480;
const SEARCH_THREAD_STOP_TIMEOUT_MS: u64 = 2_000;
const SEEK_EAGAIN_MAX_RETRIES: usize = 2;
const SEEK_EAGAIN_RETRY_MS: u64 = 20;

fn map_region_to_s610_band(region: StartupRegion) -> i32 {
    match region {
        StartupRegion::Japan => controls::S610_BAND_JAPAN,
        StartupRegion::JapanWide => controls::S610_BAND_JAPAN_WIDE,
        StartupRegion::Europe | StartupRegion::UnitedStates => controls::S610_BAND_EU_US,
    }
}

fn get_exynos_band_bounds(region: StartupRegion) -> (u32, u32) {
    if region == StartupRegion::Japan {
        // S610 band 1 (Japan) in radio-s610.c is 76000..90000 kHz.
        return (76_000, 90_000);
    }

    let profile = get_region_profile(region);
    (profile.lower_frequency_khz, profile.upper_frequency_khz)
}

fn map_spacing_to_s610(spacing_khz: i32) -> i32 {
    if spacing_khz <= 50 {
        controls::S610_SPACING_50_KHZ
    } else if spacing_khz <= 100 {
        controls::S610_SPACING_100_KHZ
    } else {
        controls::S610_SPACING_200_KHZ
    }
}

fn map_emphasis_to_s610(emphasis: i32) -> i32 {
    if emphasis == FM_EMPHASIS_75_US {
        v4l2::V4L2_DEEMPHASIS_75_US
    } else {
        v4l2::V4L2_DEEMPHASIS_50_US
    }
}

struct VolumeState {
    desired: i32,
    applied: Option<i32>,
}

struct ExynosCore {
    log: Logger,
    v4l2: V4l2Handle,
    sink: Arc<dyn EventSink>,

    ioctl_lock: Mutex<()>,
    rds_decoder: Mutex<S610RdsDecoder>,
    volume: Mutex<VolumeState>,

    rds_generation: AtomicU64,
    rds_stop: AtomicBool,
    rds_thread_running: AtomicBool,
    rds_thread_id: Mutex<Option<ThreadHandle>>,
    rds_thread: Mutex<Option<JoinHandle<()>>>,

    search_thread: Mutex<Option<JoinHandle<()>>>,
    search_thread_running: Mutex<bool>,
    search_thread_cond: Condvar,
    search_stop_timeout_ms: u64,
    search_active: AtomicBool,
    search_cancel: AtomicBool,
    seek_active: AtomicBool,

    enabled: AtomicBool,
    rds_enabled: AtomicBool,
    region: Mutex<StartupRegion>,
    spacing_khz: AtomicU32,
    current_frequency_khz: AtomicU32,
}

impl ExynosCore {
    fn new(dev: Arc<dyn V4l2Device>, sink: Arc<dyn EventSink>) -> Arc<Self> {
        Self::new_with_stop_timeout(dev, sink, SEARCH_THREAD_STOP_TIMEOUT_MS)
    }

    fn new_with_stop_timeout(
        dev: Arc<dyn V4l2Device>,
        sink: Arc<dyn EventSink>,
        search_stop_timeout_ms: u64,
    ) -> Arc<Self> {
        Arc::new(Self {
            log: EXYNOS_LOG,
            v4l2: V4l2Handle::new(EXYNOS_LOG, dev),
            sink,
            ioctl_lock: Mutex::new(()),
            rds_decoder: Mutex::new(S610RdsDecoder::new(EXYNOS_LOG)),
            volume: Mutex::new(VolumeState {
                desired: controls::S610_DEFAULT_VOLUME,
                applied: None,
            }),
            rds_generation: AtomicU64::new(0),
            rds_stop: AtomicBool::new(false),
            rds_thread_running: AtomicBool::new(false),
            rds_thread_id: Mutex::new(None),
            rds_thread: Mutex::new(None),
            search_thread: Mutex::new(None),
            search_thread_running: Mutex::new(false),
            search_thread_cond: Condvar::new(),
            search_stop_timeout_ms,
            search_active: AtomicBool::new(false),
            search_cancel: AtomicBool::new(false),
            seek_active: AtomicBool::new(false),
            enabled: AtomicBool::new(false),
            rds_enabled: AtomicBool::new(false),
            region: Mutex::new(StartupRegion::Europe),
            spacing_khz: AtomicU32::new(100),
            current_frequency_khz: AtomicU32::new(87_500),
        })
    }

    fn is_scan_or_seek_active(&self) -> bool {
        self.search_active.load(Ordering::Acquire) || self.seek_active.load(Ordering::Acquire)
    }

    fn is_search_worker_running(&self) -> bool {
        *self.search_thread_running.lock().unwrap()
    }

    fn ensure_open(&self) -> bool {
        if self.v4l2.fd().is_some() {
            return true;
        }

        if !self.v4l2.open_device("/dev/radio0") {
            return false;
        }

        let Some(fd) = self.v4l2.fd() else {
            return false;
        };

        match self.v4l2.dev.querycap(fd) {
            Ok(cap) => {
                log_msg!(
                    self.log,
                    "init",
                    "driver={} card={} version=0x{:x}",
                    cap.driver_str(),
                    cap.card_str(),
                    cap.version
                );
                true
            }
            Err(err) => {
                log_msg!(
                    self.log,
                    "init",
                    "VIDIOC_QUERYCAP failed, errno={:?} ({err})",
                    err.raw_os_error()
                );
                self.v4l2.close_device();
                false
            }
        }
    }

    fn apply_region(&self, region: StartupRegion) -> bool {
        let band = map_region_to_s610_band(region);
        let profile = get_region_profile(region);

        if !self.v4l2.set_ctrl(controls::S610_CID_CH_BAND, band) {
            return false;
        }

        let deemphasis = map_emphasis_to_s610(profile.emphasis);

        if !self
            .v4l2
            .set_ctrl(controls::S610_CID_TUNE_DEEMPHASIS, deemphasis)
        {
            log_msg!(self.log, "region", "warning: failed to set deemphasis");
        }

        *self.region.lock().unwrap() = region;
        true
    }

    fn apply_spacing(&self, spacing_khz: i32) -> bool {
        let step = map_spacing_to_s610(spacing_khz);

        if !self.v4l2.set_ctrl(controls::S610_CID_CH_SPACING, step) {
            return false;
        }

        self.spacing_khz
            .store(spacing_khz.max(0) as u32, Ordering::Release);
        true
    }

    fn apply_mute(&self, mute: bool) -> bool {
        self.v4l2.set_ctrl(
            controls::S610_CID_AUDIO_MUTE,
            if mute {
                controls::S610_MUTE_ON
            } else {
                controls::S610_MUTE_OFF
            },
        )
    }

    fn apply_rds(&self, enable: bool) -> bool {
        let mode = if enable {
            controls::S610_RDS_ENABLE_RAW
        } else {
            controls::S610_RDS_DISABLE
        };

        if !self.v4l2.set_ctrl(controls::S610_CID_RDS_ON, mode) {
            return false;
        }

        self.rds_enabled.store(enable, Ordering::Release);
        true
    }

    fn drain_rds_fifo(&self) {
        let Some(fd) = self.v4l2.fd() else {
            return;
        };

        let mut discard = [0u8; RDS_READ_BUFFER_BYTES];
        let orig_flags = self.v4l2.dev.get_fd_flags(fd).ok();
        let was_blocking = orig_flags.filter(|&f| (f & libc::O_NONBLOCK) == 0);

        if let Some(flags) = was_blocking {
            let _ = self.v4l2.dev.set_fd_flags(fd, flags | libc::O_NONBLOCK);
        }

        // s610_radio_fops_read blocks on wait_event_interruptible when is_rds_new == 0,
        // so poll() before draining any buffered packets.
        while matches!(self.v4l2.dev.poll_readable(fd, 0), Ok(true)) {
            match self.v4l2.dev.read_bytes(fd, &mut discard) {
                Ok(n) if n > 0 => {}
                _ => break,
            }
        }

        if let Some(flags) = was_blocking {
            let _ = self.v4l2.dev.set_fd_flags(fd, flags);
        }
    }

    fn tune_frequency_khz(&self, frequency_khz: u32) -> bool {
        let Some(fd) = self.v4l2.fd() else {
            return false;
        };

        let region = *self.region.lock().unwrap();
        let (lower_khz, upper_khz) = get_exynos_band_bounds(region);
        let clamped = frequency_khz.clamp(lower_khz, upper_khz);

        let freq = v4l2::V4l2Frequency {
            tuner: 0,
            freq_type: v4l2::V4L2_TUNER_RADIO,
            frequency: clamped * controls::S610_FREQ_MULTIPLIER,
            reserved: [0; 8],
        };

        if let Err(err) = self.v4l2.dev.set_frequency(fd, &freq) {
            log_msg!(
                self.log,
                "tune",
                "VIDIOC_S_FREQUENCY khz={clamped} failed, errno={:?} ({err})",
                err.raw_os_error()
            );
            return false;
        }

        let actual = self.read_frequency_khz().unwrap_or(clamped);
        self.current_frequency_khz.store(actual, Ordering::Release);
        true
    }

    fn read_frequency_khz(&self) -> Option<u32> {
        let fd = self.v4l2.fd()?;
        let mut freq = v4l2::V4l2Frequency {
            tuner: 0,
            freq_type: v4l2::V4L2_TUNER_RADIO,
            ..v4l2::V4l2Frequency::default()
        };
        self.v4l2.dev.get_frequency(fd, &mut freq).ok()?;
        Some(freq.frequency / controls::S610_FREQ_MULTIPLIER)
    }

    fn read_stereo_state(&self) -> Option<bool> {
        let fd = self.v4l2.fd()?;
        let mut tuner = v4l2::V4l2Tuner::default();
        self.v4l2.dev.get_tuner(fd, &mut tuner).ok()?;
        Some(tuner.audmode != v4l2::V4L2_TUNER_MODE_MONO)
    }

    fn perform_hw_seek(&self, upward: bool, wrap_around: bool) -> Result<(), i32> {
        let Some(fd) = self.v4l2.fd() else {
            return Err(libc::EBADF);
        };

        // s610_radio_s_hw_freq_seek returns -EAGAIN if O_NONBLOCK is set on fd.
        // Fail fast if we cannot inspect or temporarily clear O_NONBLOCK instead of
        // silently letting VIDIOC_S_HW_FREQ_SEEK fail with EAGAIN.
        let orig_flags = self.v4l2.dev.get_fd_flags(fd).map_err(|err| {
            let code = err.raw_os_error().unwrap_or(libc::EIO);
            log_msg!(
                self.log,
                "seek",
                "F_GETFL failed before hw seek, errno={code} ({err})"
            );
            code
        })?;
        let was_nonblock = (orig_flags & libc::O_NONBLOCK) != 0;

        if was_nonblock {
            self.v4l2
                .dev
                .set_fd_flags(fd, orig_flags & !libc::O_NONBLOCK)
                .map_err(|err| {
                    let code = err.raw_os_error().unwrap_or(libc::EIO);
                    log_msg!(
                        self.log,
                        "seek",
                        "failed to clear O_NONBLOCK before hw seek, errno={code} ({err})"
                    );
                    code
                })?;
        }

        // Stock-HAL ritual before each seek: maps 4 -> FM_TUNER_AUTONOMOUS_SEARCH_MODE_NEXT.
        self.v4l2
            .set_ctrl(controls::S610_CID_SEEK_MODE, controls::S610_SEEK_MODE_NEXT);

        let hw_seek = v4l2::V4l2HwFreqSeek {
            tuner: 0,
            seek_type: v4l2::V4L2_TUNER_RADIO,
            seek_upward: u32::from(upward),
            wrap_around: u32::from(wrap_around),
            spacing: self.spacing_khz.load(Ordering::Acquire) * 1000,
            ..v4l2::V4l2HwFreqSeek::default()
        };
        let res = self.v4l2.dev.hw_freq_seek(fd, &hw_seek);

        let restore_err = if was_nonblock {
            self.v4l2.dev.set_fd_flags(fd, orig_flags).err().map(|err| {
                let code = err.raw_os_error().unwrap_or(libc::EIO);
                log_msg!(
                    self.log,
                    "seek",
                    "failed to restore O_NONBLOCK after hw seek, errno={code} ({err})"
                );
                code
            })
        } else {
            None
        };

        match res {
            Ok(()) => {
                if let Some(code) = restore_err {
                    Err(code)
                } else {
                    Ok(())
                }
            }
            Err(err) => {
                let code = err.raw_os_error().unwrap_or(libc::EIO);
                log_msg!(
                    self.log,
                    "seek",
                    "VIDIOC_S_HW_FREQ_SEEK upward={} wrap={} failed, errno={code} ({err})",
                    i32::from(upward),
                    i32::from(wrap_around)
                );
                Err(code)
            }
        }
    }

    fn reset_rds_state(&self) {
        self.rds_generation.fetch_add(1, Ordering::AcqRel);
        // Hold `rds_decoder` across patch emission so `rds_worker` cannot publish
        // stale metadata from the previous station after this reset patch.
        let mut decoder = self.rds_decoder.lock().unwrap();
        decoder.reset();
        let patch = RadioStatePatch::station_metadata_reset();
        self.sink.send_radio_state_patch(&patch);
    }

    fn publish_state(
        &self,
        frequency_khz: Option<i32>,
        stereo: Option<bool>,
        rmssi: MetricPatch,
        sinr: MetricPatch,
    ) {
        let mut patch = RadioStatePatch::empty();
        patch.frequency_khz = frequency_khz;
        patch.stereo = stereo;
        patch.rmssi = rmssi;
        patch.sinr = sinr;
        self.sink.send_radio_state_patch(&patch);
    }

    fn finish_scan_or_seek_volume_sync(&self, active_flag: &AtomicBool) {
        let needs_sync = {
            let vol = self.volume.lock().unwrap();
            active_flag.store(false, Ordering::Release);
            self.enabled.load(Ordering::Acquire) && vol.applied != Some(vol.desired)
        };

        if needs_sync {
            let _ioctl = self.ioctl_lock.lock().unwrap();
            let mut vol = self.volume.lock().unwrap();
            let should_apply = self.v4l2.fd().is_some()
                && self.enabled.load(Ordering::Acquire)
                && vol.applied != Some(vol.desired);

            if should_apply {
                let target = vol.desired;

                if self.v4l2.set_ctrl(controls::S610_CID_AUDIO_VOLUME, target) {
                    vol.applied = Some(target);
                }
            }
        }
    }

    fn start_rds_thread(self: &Arc<Self>) {
        if !self.stop_rds_thread() {
            return;
        }

        self.rds_stop.store(false, Ordering::Release);
        self.rds_thread_running.store(true, Ordering::Release);
        let core = Arc::clone(self);
        let spawned = thread::Builder::new()
            .name("fm-s610-rds".into())
            .spawn(move || core.rds_worker());

        match spawned {
            Ok(handle) => {
                *self.rds_thread.lock().unwrap() = Some(handle);
            }
            Err(_) => {
                self.rds_thread_running.store(false, Ordering::Release);
            }
        }
    }

    fn stop_rds_thread(&self) -> bool {
        self.rds_stop.store(true, Ordering::Release);
        let handle = self.rds_thread.lock().unwrap().take();

        if let Some(join_handle) = handle {
            signal::install_event_interrupt_handler();

            for _ in 0..RDS_THREAD_STOP_MAX_ATTEMPTS {
                if !self.rds_thread_running.load(Ordering::Acquire) {
                    break;
                }

                if let Some(tid) = *self.rds_thread_id.lock().unwrap() {
                    signal::interrupt_thread(tid);
                }

                thread::sleep(Duration::from_micros(RDS_THREAD_STOP_POLL_US));
            }

            if !self.rds_thread_running.load(Ordering::Acquire) {
                let _ = join_handle.join();
                *self.rds_thread_id.lock().unwrap() = None;
                return true;
            }

            log_msg!(
                self.log,
                "rds",
                "RDS worker did not exit within teardown bound"
            );
            // Drop JoinHandle (detaches thread) without blocking forever.
            drop(join_handle);
            return false;
        }

        !self.rds_thread_running.load(Ordering::Acquire)
    }

    fn stop_search_thread(&self) -> bool {
        self.search_cancel.store(true, Ordering::Release);

        if (self.is_scan_or_seek_active() || self.is_search_worker_running())
            && self.v4l2.fd().is_some()
        {
            self.v4l2.set_ctrl(controls::S610_CID_SEEK_CANCEL, 1);
        }

        let handle = self.search_thread.lock().unwrap().take();

        if handle.is_some() || self.is_search_worker_running() {
            let guard = self.search_thread_running.lock().unwrap();
            let (running, _) = self
                .search_thread_cond
                .wait_timeout_while(
                    guard,
                    Duration::from_millis(self.search_stop_timeout_ms),
                    |is_running| *is_running,
                )
                .unwrap();

            if *running {
                log_msg!(
                    self.log,
                    "search",
                    "search worker did not exit within {} ms teardown bound",
                    self.search_stop_timeout_ms
                );
                // Detach handle without blocking forever; `search_thread_running` stays true
                // so callers will not close `fd` or spawn an overlapping worker while the
                // kernel ioctl is still in flight.
                drop(handle);
                return false;
            }
        }

        if let Some(join_handle) = handle {
            let _ = join_handle.join();
        }

        self.search_active.store(false, Ordering::Release);
        self.seek_active.store(false, Ordering::Release);
        true
    }

    fn rds_batch_stale(&self, gen_id: u64, check_search: bool) -> bool {
        let stopped =
            self.rds_stop.load(Ordering::Acquire) || !self.enabled.load(Ordering::Acquire);
        let search_busy = check_search && self.is_scan_or_seek_active();
        let gen_changed = gen_id != self.rds_generation.load(Ordering::Acquire);
        stopped || search_busy || gen_changed
    }

    fn rds_worker(&self) {
        signal::install_event_interrupt_handler();
        signal::unblock_event_interrupt_signal();
        *self.rds_thread_id.lock().unwrap() = Some(signal::current_thread_handle());

        let mut buf = [0u8; RDS_READ_BUFFER_BYTES];

        while !self.rds_stop.load(Ordering::Acquire) && self.enabled.load(Ordering::Acquire) {
            let Some(fd) = self.v4l2.fd() else {
                thread::sleep(Duration::from_millis(20));
                continue;
            };

            if !self.rds_enabled.load(Ordering::Acquire) || self.is_scan_or_seek_active() {
                thread::sleep(Duration::from_millis(20));
                continue;
            }

            let gen_id = self.rds_generation.load(Ordering::Acquire);

            if !matches!(
                self.v4l2.dev.poll_readable(fd, RDS_POLL_TIMEOUT_MS),
                Ok(true)
            ) {
                continue;
            }

            if self.rds_batch_stale(gen_id, true) {
                continue;
            }

            let Ok(nread) = self.v4l2.dev.read_bytes(fd, &mut buf) else {
                continue;
            };

            if nread == 0 || self.rds_batch_stale(gen_id, true) {
                continue;
            }

            for chunk in buf[..nread]
                .as_chunks::<{ controls::S610_RDS_BLOCK_SIZE }>()
                .0
            {
                let mut decoder = self.rds_decoder.lock().unwrap();

                if self.rds_batch_stale(gen_id, false) {
                    break;
                }

                let data = u16::from_le_bytes([chunk[0], chunk[1]]);
                let status = chunk[2];
                let blk_type = status & controls::S610_RDS_BLK_TYPE_MASK;
                let errors =
                    (status >> controls::S610_RDS_ERRORS_SHIFT) & controls::S610_RDS_ERRORS_MASK;

                // Keep `rds_decoder` locked across publication so `reset_rds_state()`
                // cannot interleave a station reset ahead of a patch from the old generation.
                if let Some(patch) = decoder.process_block(data, blk_type, errors) {
                    self.sink.send_radio_state_patch(&patch);
                }
            }
        }

        self.rds_thread_running.store(false, Ordering::Release);
    }

    fn finish_search_worker(&self) {
        *self.search_thread_running.lock().unwrap() = false;
        self.search_thread_cond.notify_all();
    }

    fn seek_worker(&self, direction: i32) {
        struct RunningGuard<'a>(&'a ExynosCore);
        impl Drop for RunningGuard<'_> {
            fn drop(&mut self) {
                self.0.finish_search_worker();
            }
        }
        let _running_guard = RunningGuard(self);

        let mut found_khz: Option<u32> = None;
        let mut cancelled = false;

        {
            let _ioctl = self.ioctl_lock.lock().unwrap();
            let can_seek = self.v4l2.fd().is_some()
                && self.enabled.load(Ordering::Acquire)
                && !self.search_cancel.load(Ordering::Acquire);

            if can_seek {
                self.apply_mute(true);
                self.reset_rds_state();
                let seek_ok = self.perform_hw_seek(direction >= 0, true).is_ok();
                cancelled = self.search_cancel.load(Ordering::Acquire)
                    || !self.enabled.load(Ordering::Acquire);

                if seek_ok && !cancelled {
                    found_khz = self.read_frequency_khz();

                    if let Some(khz) = found_khz {
                        self.current_frequency_khz.store(khz, Ordering::Release);
                    } else {
                        log_msg!(
                            self.log,
                            "seek",
                            "failed to read frequency after hw seek; suppressing seek_done"
                        );
                    }
                }

                self.rds_generation.fetch_add(1, Ordering::AcqRel);
                {
                    let mut vol = self.volume.lock().unwrap();
                    let target = vol.desired;

                    if self.v4l2.set_ctrl(controls::S610_CID_AUDIO_VOLUME, target) {
                        vol.applied = Some(target);
                    }
                }
                self.apply_mute(false);
            }
        }

        let emit_done = found_khz.is_some() && !cancelled && self.enabled.load(Ordering::Acquire);

        if let Some(khz) = found_khz.filter(|_| emit_done) {
            self.publish_state(
                Some(khz as i32),
                None,
                MetricPatch::Absent,
                MetricPatch::Absent,
            );
            self.sink.send_native_event("seek_done");
        }

        self.finish_scan_or_seek_volume_sync(&self.seek_active);

        if emit_done {
            let _ = self.poll_signal_metric();
        }
    }

    fn search_worker(&self) {
        struct RunningGuard<'a>(&'a ExynosCore);
        impl Drop for RunningGuard<'_> {
            fn drop(&mut self) {
                self.0.finish_search_worker();
            }
        }
        let _running_guard = RunningGuard(self);

        let mut collector = ScanResultCollector::new();
        let region = *self.region.lock().unwrap();
        let (lower_khz, upper_khz) = get_exynos_band_bounds(region);
        let saved_khz = self.current_frequency_khz.load(Ordering::Acquire);
        let mut scan_failed = false;
        let mut cancelled = false;
        let mut publish_restored_state = false;
        let mut restored_khz = saved_khz;

        {
            let _ioctl = self.ioctl_lock.lock().unwrap();

            if self.v4l2.fd().is_none() {
                scan_failed = true;
            } else {
                self.apply_mute(true);

                // Samsung S610 kernel workaround for the lower band edge (e.g. 87.5 MHz):
                // `fm_rx_seek()` in `radio-s610.c` hardcodes `FM_TUNER_AUTONOMOUS_SEARCH_MODE_NEXT`,
                // which always steps `freq += spacing` *before* checking the channel. As a result,
                // both an upward scan from `lower_khz` and an upward wrap from `upper_khz` jump
                // straight to `lower_khz + spacing` and skip `lower_khz` (even Samsung's stock app
                // misses 87.5 MHz).
                //
                // To check `lower_khz` with the exact hardware RSSI/IF_COUNT detector, tune one
                // spacing step above it (`lower_khz + spacing`) and run a single non-wrapping
                // downward seek (`upward=false, wrap_around=false`):
                // - `fm_tuner_push_freq(down=true)` lands on `lower_khz`, where `fm_band_trim()`
                //   (`<= band_limit_lo`) immediately flags `hit_band_limit = true`.
                // - If a station is present at `lower_khz`, `hw_freq_seek` returns `Ok(())` at
                //   `lower_khz` and we record it.
                // - If no station is present, `wrap_around=false` stops immediately at `lower_khz`
                //   with `FLAG_BD_LMT` (`EINVAL` / errno 22) without scanning further down; that
                //   error is expected and ignored, and the normal upward scan proceeds from
                //   `lower_khz` to `upper_khz`.
                let probe_khz = lower_khz + self.spacing_khz.load(Ordering::Acquire).max(50);

                if probe_khz <= upper_khz
                    && self.tune_frequency_khz(probe_khz)
                    && self.perform_hw_seek(false, false).is_ok()
                    && self.read_frequency_khz() == Some(lower_khz)
                    && collector.add(lower_khz as i32) == ScanAddResult::Added
                {
                    self.sink.send_search_progress(collector.count());
                }

                if self.search_cancel.load(Ordering::Acquire)
                    || !self.enabled.load(Ordering::Acquire)
                {
                    cancelled = true;
                } else if !self.tune_frequency_khz(lower_khz) {
                    log_msg!(
                        self.log,
                        "search",
                        "failed to tune to lower band edge {lower_khz}"
                    );
                    scan_failed = true;
                } else {
                    let mut prev_khz = lower_khz;
                    let mut eagain_retries: usize = 0;

                    while !self.search_cancel.load(Ordering::Acquire) {
                        if !self.enabled.load(Ordering::Acquire) {
                            break;
                        }

                        match self.perform_hw_seek(true, false) {
                            Err(seek_errno) => {
                                let was_cancelled = self.search_cancel.load(Ordering::Acquire)
                                    || !self.enabled.load(Ordering::Acquire)
                                    || seek_errno == libc::ECANCELED;

                                if was_cancelled {
                                    cancelled = true;
                                } else if seek_errno == libc::EINVAL {
                                    // S610 returns EINVAL for FM_EVENT_BD_LMT on a non-wrapping seek;
                                    // confirm we reached the region upper edge before treating as done.
                                    let stopped = self.read_frequency_khz();
                                    scan_failed = stopped != Some(upper_khz);
                                    log_msg!(
                                        self.log,
                                        "search",
                                        "bounded seek EINVAL: stopped_khz={} upper_khz={upper_khz}",
                                        stopped.unwrap_or(0)
                                    );
                                } else if seek_errno == libc::EAGAIN {
                                    if eagain_retries < SEEK_EAGAIN_MAX_RETRIES {
                                        eagain_retries += 1;
                                        thread::sleep(Duration::from_millis(SEEK_EAGAIN_RETRY_MS));
                                        continue;
                                    }

                                    log_msg!(
                                        self.log,
                                        "search",
                                        "seek step failed with persistent EAGAIN after {} retries",
                                        eagain_retries
                                    );
                                    scan_failed = true;
                                } else if !matches!(seek_errno, libc::ENODATA | libc::ERANGE) {
                                    // Standard V4L2 VIDIOC_S_HW_FREQ_SEEK returns ENODATA when no
                                    // further station exists in the band and ERANGE at band limits.
                                    log_msg!(
                                        self.log,
                                        "search",
                                        "seek step failed with errno={seek_errno}"
                                    );
                                    scan_failed = true;
                                }
                                break;
                            }
                            Ok(()) => {
                                eagain_retries = 0;
                                let Some(found_khz) = self.read_frequency_khz() else {
                                    log_msg!(
                                        self.log,
                                        "search",
                                        "failed to read frequency after seek step"
                                    );
                                    scan_failed = true;
                                    break;
                                };

                                if found_khz <= prev_khz || found_khz > upper_khz {
                                    break;
                                }

                                if collector.add(found_khz as i32) == ScanAddResult::Added {
                                    self.sink.send_search_progress(collector.count());
                                }

                                prev_khz = found_khz;

                                if found_khz >= upper_khz {
                                    break;
                                }
                            }
                        }
                    }
                }

                let aborted = self.search_cancel.load(Ordering::Acquire)
                    || !self.enabled.load(Ordering::Acquire);

                if aborted {
                    cancelled = true;
                }

                self.reset_rds_state();

                if self.enabled.load(Ordering::Acquire) {
                    if !self.tune_frequency_khz(saved_khz) {
                        log_msg!(
                            self.log,
                            "search",
                            "failed to restore frequency_khz={saved_khz} after scan"
                        );
                        scan_failed = true;

                        if let Some(actual_khz) = self.read_frequency_khz() {
                            self.current_frequency_khz
                                .store(actual_khz, Ordering::Release);
                            restored_khz = actual_khz;
                            publish_restored_state = true;
                        }
                    }

                    self.rds_generation.fetch_add(1, Ordering::AcqRel);
                    {
                        let mut vol = self.volume.lock().unwrap();
                        let target = vol.desired;

                        if self.v4l2.set_ctrl(controls::S610_CID_AUDIO_VOLUME, target) {
                            vol.applied = Some(target);
                        }
                    }
                    self.apply_mute(false);
                }
            }
        }

        if publish_restored_state {
            self.publish_state(
                Some(restored_khz as i32),
                None,
                MetricPatch::Absent,
                MetricPatch::Absent,
            );
        }

        if self.enabled.load(Ordering::Acquire) && !cancelled {
            if scan_failed {
                self.sink.send_native_event("search_failed");
            } else {
                let sorted = collector.sorted();
                self.sink.send_search_done(&sorted);
            }
        }

        self.finish_scan_or_seek_volume_sync(&self.search_active);
    }

    fn poll_signal_metric(&self) -> bool {
        if !self.enabled.load(Ordering::Acquire) || self.is_scan_or_seek_active() {
            return false;
        }

        let (raw_rssi, raw_snr, stereo) = {
            let _ioctl = self.ioctl_lock.lock().unwrap();

            if self.v4l2.fd().is_none() {
                return false;
            }

            (
                self.v4l2.get_ctrl(controls::S610_CID_RSSI_CURR),
                self.v4l2.get_ctrl(controls::S610_CID_SNR_CURR),
                self.read_stereo_state(),
            )
        };

        if raw_rssi.is_none() && raw_snr.is_none() && stereo.is_none() {
            return false;
        }

        let rmssi = match raw_rssi {
            Some(v) => MetricPatch::Value((v as u8) as i8 as i32),
            None => MetricPatch::Absent,
        };

        let sinr = match raw_snr {
            Some(v) => MetricPatch::Value(v.clamp(-128, 127)),
            None => MetricPatch::Absent,
        };

        self.publish_state(None, stereo, rmssi, sinr);
        true
    }
}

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
    pub(crate) fn with_deps_and_stop_timeout(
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

        if self.core.ensure_open() {
            Ok(())
        } else {
            Err(ERR_FAILED)
        }
    }

    fn enable(&self, config: &StartupConfig) -> BackendResult {
        log_msg!(
            self.core.log,
            "enable",
            "requested freq={} region={} spacing={} stereo={} soft_mute={}",
            config.frequency_khz,
            config.region.as_str(),
            config.spacing_khz,
            i32::from(config.stereo),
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

            if !self.core.ensure_open() {
                return Err(ERR_FAILED);
            }

            self.core.apply_mute(true);
            self.core.v4l2.set_ctrl(
                controls::S610_CID_RSSI_TH,
                controls::S610_DEFAULT_RSSI_THRESHOLD,
            );
            self.core.v4l2.set_ctrl(
                controls::S610_CID_IF_COUNT1,
                controls::S610_DEFAULT_IF_COUNT1,
            );
            self.core.v4l2.set_ctrl(
                controls::S610_CID_IF_COUNT2,
                controls::S610_DEFAULT_IF_COUNT2,
            );
            self.core.v4l2.set_ctrl(
                controls::S610_CID_SOFT_STEREO_BLEND_COEFF,
                controls::S610_DEFAULT_BLEND_COEFF,
            );
            self.core
                .v4l2
                .set_ctrl(controls::S610_CID_SOFT_STEREO_BLEND, 0);

            if !self.core.apply_region(config.region) {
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
                    audmode: if config.stereo {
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
                    .set_ctrl(controls::S610_CID_AUDIO_VOLUME, target)
                {
                    vol.applied = Some(target);
                }
            }

            self.core.reset_rds_state();

            if !self.core.apply_rds(true) {
                log_msg!(self.core.log, "enable", "warning: failed to enable raw RDS");
            }

            if !self.core.tune_frequency_khz(config.frequency_khz) {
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
            Some(config.stereo),
            MetricPatch::Absent,
            MetricPatch::Absent,
        );
        let _ = self.core.poll_signal_metric();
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
        if self.core.is_scan_or_seek_active() {
            return Err(ERR_FAILED);
        }

        let ok = {
            let _ioctl = self.core.ioctl_lock.lock().unwrap();

            if self.core.v4l2.fd().is_none() {
                return Err(ERR_FAILED);
            }

            self.core.reset_rds_state();
            let ok = self.core.tune_frequency_khz(frequency_khz);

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
        if self.core.is_scan_or_seek_active() {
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
        if !self.core.enabled.load(Ordering::Acquire)
            || self.core.is_scan_or_seek_active()
            || self.core.is_search_worker_running()
        {
            return Err(ERR_FAILED);
        }

        if !self.core.stop_search_thread() {
            return Err(ERR_FAILED);
        }

        self.core.search_cancel.store(false, Ordering::Release);
        self.core.seek_active.store(true, Ordering::Release);
        *self.core.search_thread_running.lock().unwrap() = true;
        let core = Arc::clone(&self.core);
        let spawned = thread::Builder::new()
            .name("fm-s610-seek".into())
            .spawn(move || core.seek_worker(direction));

        match spawned {
            Ok(handle) => {
                *self.core.search_thread.lock().unwrap() = Some(handle);
                Ok(())
            }
            Err(_) => {
                self.core.seek_active.store(false, Ordering::Release);
                self.core.finish_search_worker();
                Err(ERR_FAILED)
            }
        }
    }

    fn set_power_mode(&self, low_power: bool) -> BackendResult {
        if self.core.is_scan_or_seek_active() {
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

    fn set_stereo(&self, enabled: bool) -> BackendResult {
        if self.core.is_scan_or_seek_active() {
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

            if self.core.is_scan_or_seek_active() {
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
            .set_ctrl(controls::S610_CID_AUDIO_VOLUME, target)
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
        if self.core.is_scan_or_seek_active() {
            return Err(ERR_FAILED);
        }

        let retuned_khz = {
            let _ioctl = self.core.ioctl_lock.lock().unwrap();

            if self.core.v4l2.fd().is_none() {
                return Err(ERR_FAILED);
            }

            if !self.core.apply_region(region) {
                return Err(ERR_CANT_SET_REGION);
            }

            let (lower_khz, upper_khz) = get_exynos_band_bounds(region);
            let cur = self.core.current_frequency_khz.load(Ordering::Acquire);
            let clamped = cur.clamp(lower_khz, upper_khz);

            if clamped != cur {
                self.core.reset_rds_state();

                if !self.core.tune_frequency_khz(clamped) {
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
        if self.core.is_scan_or_seek_active() {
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
        if self.core.v4l2.fd().is_none()
            || self.core.is_scan_or_seek_active()
            || self.core.is_search_worker_running()
        {
            return Err(ERR_FAILED);
        }

        if !self.core.stop_search_thread() {
            return Err(ERR_FAILED);
        }

        self.core.search_cancel.store(false, Ordering::Release);
        self.core.search_active.store(true, Ordering::Release);
        *self.core.search_thread_running.lock().unwrap() = true;
        let core = Arc::clone(&self.core);
        let spawned = thread::Builder::new()
            .name("fm-s610-scan".into())
            .spawn(move || core.search_worker());

        match spawned {
            Ok(handle) => {
                *self.core.search_thread.lock().unwrap() = Some(handle);
                Ok(())
            }
            Err(_) => {
                self.core.search_active.store(false, Ordering::Release);
                self.core.finish_search_worker();
                Err(ERR_FAILED)
            }
        }
    }

    fn cancel_search(&self) -> BackendResult {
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

        if self.core.v4l2.set_ctrl(controls::S610_CID_RSSI_TH, rssi_th) {
            Ok(())
        } else {
            Err(ERR_FAILED)
        }
    }

    fn set_slimbus(&self, _enabled: bool) -> BackendResult {
        Ok(())
    }

    fn request_signal_metric(&self) -> bool {
        self.core.poll_signal_metric()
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
