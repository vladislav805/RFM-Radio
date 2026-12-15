use std::sync::OnceLock;
use std::time::Instant;

pub fn monotonic_ms() -> u64 {
    static START: OnceLock<Instant> = OnceLock::new();
    START.get_or_init(Instant::now).elapsed().as_millis() as u64
}

pub struct PeriodicDeadline<F: Fn() -> u64 = fn() -> u64> {
    clock: F,
    interval_ms: u64,
    next_ms: u64,
}

impl<F: Fn() -> u64> PeriodicDeadline<F> {
    pub fn new(interval_ms: u64, clock: F) -> Self {
        let next_ms = clock().saturating_add(interval_ms);
        Self {
            clock,
            interval_ms,
            next_ms,
        }
    }

    pub fn interval_ms(&self) -> u64 {
        self.interval_ms
    }

    pub fn set_interval_ms(&mut self, interval_ms: u64) {
        let shortened = interval_ms < self.interval_ms;
        self.interval_ms = interval_ms;

        if shortened {
            self.next_ms = (self.clock)();
        } else {
            self.restart();
        }
    }

    pub fn remaining_ms(&self) -> i32 {
        let now_ms = (self.clock)();

        if self.next_ms > now_ms {
            (self.next_ms - now_ms).min(i32::MAX as u64) as i32
        } else {
            0
        }
    }

    pub fn is_due(&self) -> bool {
        (self.clock)() >= self.next_ms
    }

    pub fn restart(&mut self) {
        self.next_ms = (self.clock)().saturating_add(self.interval_ms);
    }
}
