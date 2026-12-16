use crate::radio::scan::ScanResultCollector;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum V4l2ScanTerminal {
    None,
    Completed(Vec<i32>),
    Cancelled,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Status {
    Idle,
    SeekStarting,
    Seeking,
    Scanning,
    Cancelling,
}

/// Manages state and station collection for sequential V4L2 hardware scans and seeks.
///
/// Why the `SeekStarting` / `tune_pending` / `seek_tune_seen` dance exists:
///
/// In both Qualcomm Tavarua/Iris (`radio-iris`) and Richwave RTC6226
/// (`vendor_qcom_opensource_bt-kernel`, `rtc6226/radio-rtc6226-i2c.c`), a completed
/// hardware seek emits two events back-to-back: `EVT_SEEK_COMPLETE` followed by
/// `EVT_TUNE_SUCC` (the actual frequency the tuner landed on). Events are drained
/// asynchronously by `event_thread_loop()` while `VIDIOC_S_HW_FREQ_SEEK` runs on the
/// command thread.
///
/// Two real races happen without this state machine:
/// 1. Fast seek: the interrupt queues `SEEK_COMPLETE` + `TUNE_SUCC` and the event
///    thread consumes `TUNE_SUCC` *before* `VIDIOC_S_HW_FREQ_SEEK` returns to the
///    command thread. `begin_seek()` enters `SeekStarting` before the ioctl, `on_tune()`
///    records `seek_tune_seen = true`, and `start_seek()` immediately emits `seek_done`
///    once the ioctl succeeds (otherwise `seek_done` would be lost forever).
/// 2. Trailing tune: a `TUNE_SUCC` from a just-issued `setfreq` arrives right after
///    `seek()` starts; `tune_pending` swallows that stale `TUNE_SUCC` so it does not
///    falsely complete the new seek.
#[derive(Debug)]
pub struct V4l2ScanState {
    status: Status,
    tune_pending: bool,
    seek_tune_seen: bool,
    pending_frequency_khz: i32,
    stations: ScanResultCollector,
}

impl Default for V4l2ScanState {
    fn default() -> Self {
        Self::new()
    }
}

impl V4l2ScanState {
    pub fn new() -> Self {
        Self {
            status: Status::Idle,
            tune_pending: false,
            seek_tune_seen: false,
            pending_frequency_khz: 0,
            stations: ScanResultCollector::new(),
        }
    }

    pub fn on_tune_requested(&mut self) {
        if self.status == Status::Idle {
            self.tune_pending = true;
        }
    }

    pub fn tune_failed(&mut self) {
        if self.status == Status::Idle {
            self.tune_pending = false;
        }
    }

    pub fn begin_seek(&mut self) -> bool {
        if self.status != Status::Idle {
            return false;
        }

        self.status = Status::SeekStarting;
        self.seek_tune_seen = false;
        true
    }

    /// Transitions seek state after `VIDIOC_S_HW_FREQ_SEEK` succeeds.
    /// Returns `(started, already_completed_during_start)`.
    pub fn start_seek(&mut self) -> (bool, bool) {
        if self.status != Status::Idle && self.status != Status::SeekStarting {
            return (false, false);
        }

        if self.status == Status::SeekStarting && self.seek_tune_seen {
            self.reset();
            return (true, true);
        }

        self.status = Status::Seeking;
        self.seek_tune_seen = false;
        (true, false)
    }

    pub fn seek_failed(&mut self) {
        if matches!(self.status, Status::SeekStarting | Status::Seeking) {
            self.status = Status::Idle;
            self.seek_tune_seen = false;
        }
    }

    pub fn start(&mut self) -> bool {
        if self.status != Status::Idle {
            return false;
        }

        self.status = Status::Scanning;
        self.tune_pending = false;
        self.pending_frequency_khz = 0;
        self.stations.reset();
        true
    }

    pub fn start_failed(&mut self) {
        if self.status == Status::Scanning {
            self.reset();
        }
    }

    pub fn begin_cancel(&mut self) -> bool {
        if self.status != Status::Scanning {
            return false;
        }

        self.status = Status::Cancelling;
        self.pending_frequency_khz = 0;
        true
    }

    pub fn cancel_failed(&mut self) {
        if self.status == Status::Cancelling {
            self.status = Status::Scanning;
        }
    }

    /// Returns `true` when an active single seek completes on this tune event.
    pub fn on_tune(&mut self, frequency_khz: i32) -> bool {
        match self.status {
            Status::Idle => {
                self.tune_pending = false;
                false
            }
            Status::SeekStarting => {
                if self.tune_pending {
                    self.tune_pending = false;
                    return false;
                }

                self.seek_tune_seen = true;
                false
            }
            Status::Seeking => {
                if self.tune_pending {
                    self.tune_pending = false;
                    return false;
                }

                self.reset();
                true
            }
            Status::Scanning => {
                if frequency_khz > 0 {
                    self.pending_frequency_khz = frequency_khz;
                }

                false
            }
            Status::Cancelling => false,
        }
    }

    pub fn on_scan_next(&mut self, fallback_frequency_khz: i32) -> i32 {
        if self.status != Status::Scanning {
            return 0;
        }

        let frequency_khz = if self.pending_frequency_khz > 0 {
            self.pending_frequency_khz
        } else {
            fallback_frequency_khz
        };

        self.pending_frequency_khz = 0;

        if frequency_khz <= 0 {
            return 0;
        }

        self.stations.add(frequency_khz);
        frequency_khz
    }

    pub fn station_count(&self) -> usize {
        self.stations.count()
    }

    pub fn on_seek_complete(&mut self) -> V4l2ScanTerminal {
        match self.status {
            Status::SeekStarting | Status::Seeking => {
                self.tune_pending = false;
                V4l2ScanTerminal::None
            }
            Status::Cancelling => {
                self.reset();
                V4l2ScanTerminal::Cancelled
            }
            Status::Scanning => {
                let sorted = self.stations.sorted();
                self.reset();
                V4l2ScanTerminal::Completed(sorted)
            }
            Status::Idle => V4l2ScanTerminal::None,
        }
    }

    pub fn busy(&self) -> bool {
        self.status != Status::Idle
    }

    pub fn is_scan_in_progress(&self) -> bool {
        matches!(self.status, Status::Scanning | Status::Cancelling)
    }

    pub fn reset(&mut self) {
        self.status = Status::Idle;
        self.tune_pending = false;
        self.seek_tune_seen = false;
        self.pending_frequency_khz = 0;
        self.stations.reset();
    }
}
