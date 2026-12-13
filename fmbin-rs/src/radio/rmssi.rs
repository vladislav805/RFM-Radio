use std::fmt::Write as _;

pub const fn decode_rmssi(value: i32) -> i32 {
    (value as u8) as i8 as i32
}

pub fn format_frequency_list_khz<T: Copy + Into<i64>>(frequencies: &[T]) -> String {
    let mut out = String::new();

    for (idx, &freq) in frequencies.iter().enumerate() {
        if idx > 0 {
            out.push(' ');
        }

        let _ = write!(out, "{}", freq.into());
    }

    out
}

pub fn format_hex_dump(bytes: &[u8], max_bytes: usize) -> String {
    let limit = bytes.len().min(max_bytes);
    let mut out = String::with_capacity(limit.saturating_mul(3));

    for (idx, &b) in bytes[..limit].iter().enumerate() {
        if idx > 0 {
            out.push(' ');
        }

        let _ = write!(out, "{b:02x}");
    }

    out
}
