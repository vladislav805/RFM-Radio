//! Userspace seek and scan. Only the session worker can probe or restore a station.
use super::*;
use crate::radio::scan::{MAX_SCAN_STATIONS, ScanResultCollector};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Mode {
    Seek(i32),
    Search,
}

pub(super) struct Scan {
    pub mode: Mode,
    pub deadline: Instant,
    pub found: ScanResultCollector,
    pub channels: std::vec::IntoIter<u32>,
    // Previous valid channel and whether it is still a local peak.
    previous: Option<(u32, i32, bool)>,
    plateau_start: u32,
    resume_rds: bool,
}

pub(super) fn channels(c: StartupConfig, mode: Mode) -> Vec<u32> {
    let (lo, hi) = bounds(c.region);
    let mut grid: Vec<_> = (lo..=hi).step_by(c.spacing_khz as usize).collect();
    if let Mode::Seek(dir) = mode {
        if dir < 0 {
            grid.reverse()
        }
        let pos = grid.partition_point(|&f| {
            if dir < 0 {
                f >= c.frequency_khz
            } else {
                f <= c.frequency_khz
            }
        });
        grid.rotate_left(pos);
        grid.retain(|&f| f != c.frequency_khz);
    }
    grid
}

impl Scan {
    pub fn new(c: StartupConfig, mode: Mode) -> Self {
        let grid = channels(c, mode);
        let budget = if mode == Mode::Search {
            Duration::from_millis(grid.len() as u64 * 200 + 1000)
        } else {
            Duration::from_secs(60)
        };
        Self {
            mode,
            deadline: Instant::now() + budget,
            found: ScanResultCollector::new(),
            channels: grid.into_iter(),
            previous: None,
            plateau_start: 0,
            resume_rds: false,
        }
    }

    /// Keep the first equal-strength channel on a plateau. Never compare across wrap.
    pub fn sample(&mut self, freq: u32, raw: Option<i32>, step: u32) -> Option<u32> {
        // Experimental raw CQI floor from the cannon measurements, not GETRSSI.
        let level = raw.filter(|&v| v >= -235);
        let prev = self.previous.take();
        let adjacent = prev.is_some_and(|(f, _, _)| freq.abs_diff(f) == step);
        let candidate = self.plateau_start;
        if let Some(v) = level {
            if adjacent
                && let Some((_, last, rising)) = prev
                && last == v
            {
                self.previous = Some((freq, v, rising));
                return None;
            }
            self.plateau_start = freq;
            let rising = !adjacent || prev.is_none_or(|(_, last, _)| v > last);
            self.previous = Some((freq, v, rising));
        }
        let (_, last, rising) = prev?;
        (rising && (!adjacent || level.is_none_or(|v| last >= v))).then_some(candidate)
    }
}

impl Session {
    pub fn start_scan(&mut self, mode: Mode) -> BackendResult {
        let mut scan = Scan::new(self.config, mode);
        scan.resume_rds = self.radio.pause_rds()?;
        if let Err(e) = self.radio.mute(true) {
            if scan.resume_rds {
                self.radio.resume_rds();
            }
            return Err(e);
        }
        self.scan = Some(scan);
        Ok(())
    }

    pub fn step(&mut self) {
        let scan = self.scan.as_mut().unwrap();
        if Instant::now() >= scan.deadline {
            return self.finish_scan(Err("ERR_TIMEOUT"));
        }
        let next = scan.channels.next();
        let (freq, level) = match next {
            Some(f) => match self.radio.probe(f) {
                Ok(v) => (f, v),
                Err(e) => return self.finish_scan(Err(e)),
            },
            None => (0, None),
        };
        if Instant::now() >= scan.deadline {
            return self.finish_scan(Err("ERR_TIMEOUT"));
        }
        if let Some(f) = scan.sample(freq, level, self.config.spacing_khz as u32) {
            if scan.mode != Mode::Search {
                return self.finish_scan(Ok(Some(f)));
            }
            scan.found.add(f as i32);
            self.sink.send_search_progress(scan.found.count());
        }
        if next.is_none() || scan.found.count() >= MAX_SCAN_STATIONS {
            self.finish_scan(Ok(None))
        }
    }

    pub fn finish_scan(&mut self, result: BackendResult<Option<u32>>) {
        let Some(scan) = self.scan.take() else { return };
        let cancelled = result == Err(CANCELLED);
        let mut target = self.config;
        if let Ok(Some(f)) = result {
            target.frequency_khz = f;
        }
        let mut tuned = self.radio.tune(target);
        let failed = tuned.is_err() || result.is_err();
        if tuned.is_err() && target != self.config {
            target = self.config;
            tuned = self.radio.tune(target);
        }
        if tuned.is_ok() && scan.resume_rds {
            self.radio.resume_rds();
        }
        let restored = tuned.is_ok() && self.radio.mute(false).is_ok();
        if restored {
            self.station(target)
        }
        if !cancelled {
            if let Err(e) = result {
                log_msg!(LOG, "scan", "{:?} failed: {e}", scan.mode)
            }
            match scan.mode {
                Mode::Search if failed || !restored => self.sink.send_native_event("search_failed"),
                Mode::Search => self.sink.send_search_done(&scan.found.sorted()),
                Mode::Seek(_) => self.sink.send_native_event("seek_done"),
            };
        }
        if !restored {
            log_msg!(LOG, "scan", "failed to restore receiver");
            self.failed = true;
            self.sink.send_native_event("disabled");
        }
    }
}
