pub const MAX_SCAN_STATIONS: usize = 64;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScanAddResult {
    Added,
    Duplicate,
    Invalid,
    Full,
}

#[derive(Clone, Debug, Default)]
pub struct ScanResultCollector {
    frequencies_khz: Vec<i32>,
}

impl ScanResultCollector {
    pub fn new() -> Self {
        Self {
            frequencies_khz: Vec::with_capacity(MAX_SCAN_STATIONS),
        }
    }

    pub fn add(&mut self, frequency_khz: i32) -> ScanAddResult {
        if frequency_khz <= 0 {
            return ScanAddResult::Invalid;
        }

        if self.frequencies_khz.contains(&frequency_khz) {
            return ScanAddResult::Duplicate;
        }

        if self.frequencies_khz.len() >= MAX_SCAN_STATIONS {
            return ScanAddResult::Full;
        }

        self.frequencies_khz.push(frequency_khz);
        ScanAddResult::Added
    }

    pub fn sorted(&self) -> Vec<i32> {
        let mut result = self.frequencies_khz.clone();
        result.sort_unstable();
        result
    }

    pub fn count(&self) -> usize {
        self.frequencies_khz.len()
    }

    pub fn reset(&mut self) {
        self.frequencies_khz.clear();
    }
}
