//! Text for sizes, speeds and progress.

pub fn bytes(n: u64) -> String {
    const UNITS: [&str; 4] = ["KB", "MB", "GB", "TB"];
    if n < 1024 {
        return format!("{n} B");
    }
    let mut value = n as f64 / 1024.0;
    let mut unit = 0;
    // 1023.95 would print as "1024.0".
    while value >= 1023.95 && unit + 1 < UNITS.len() {
        value /= 1024.0;
        unit += 1;
    }
    format!("{value:.1} {}", UNITS[unit])
}

/// Between 0 and 1. Nothing to transfer counts as `done`.
pub fn fraction(part: u64, total: u64, done: bool) -> f32 {
    match total {
        0 if done => 1.0,
        0 => 0.0,
        _ => (part as f64 / total as f64).min(1.0) as f32,
    }
}

/// Rounds down, so that 100% means everything arrived.
pub fn percent(fraction: f32) -> u32 {
    (fraction * 100.0).floor() as u32
}

/// Local date and time, to the minute. `seconds` since the Unix epoch.
pub fn timestamp(seconds: u64) -> String {
    i64::try_from(seconds)
        .ok()
        .and_then(|s| jiff::Timestamp::from_second(s).ok())
        .map_or_else(String::new, |time| {
            time.to_zoned(jiff::tz::TimeZone::system())
                .strftime("%Y-%m-%d %H:%M")
                .to_string()
        })
}

/// The fingerprint's two ends, enough to compare by eye.
pub fn short_fingerprint(fingerprint: &str) -> String {
    let chars: Vec<char> = fingerprint.chars().collect();
    if chars.len() <= 16 {
        return fingerprint.to_string();
    }
    let head: String = chars[..8].iter().collect();
    let tail: String = chars[chars.len() - 8..].iter().collect();
    format!("{head}…{tail}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes_use_binary_units() {
        assert_eq!(bytes(0), "0 B");
        assert_eq!(bytes(1023), "1023 B");
        assert_eq!(bytes(1536), "1.5 KB");
        assert_eq!(bytes(1024 * 1024 - 1), "1.0 MB");
        assert_eq!(bytes(3 * 1024 * 1024 * 1024), "3.0 GB");
    }

    #[test]
    fn progress_is_bounded() {
        assert_eq!(fraction(0, 0, false), 0.0);
        assert_eq!(fraction(0, 0, true), 1.0);
        assert_eq!(fraction(20, 10, false), 1.0);
        assert_eq!(percent(fraction(999, 1000, false)), 99);
    }

    #[test]
    fn long_fingerprints_are_shortened() {
        assert_eq!(short_fingerprint("abc"), "abc");
        assert_eq!(
            short_fingerprint("0123456789abcdefXYZ98765432"),
            "01234567…98765432"
        );
    }
}
