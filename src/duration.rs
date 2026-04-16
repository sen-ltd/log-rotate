//! Duration parser. Accepts a subset of the Go / systemd-ish
//! duration language sufficient for log retention knobs.
//!
//! Grammar:
//!
//! ```text
//!     <digits>s   seconds
//!     <digits>m   minutes
//!     <digits>h   hours
//!     <digits>d   days
//!     <digits>w   weeks
//! ```
//!
//! No compound durations (`1h30m`) — if you're rotating logs every
//! 90 minutes, you're rotating them too often.

/// Parse a duration string like `7d`, `24h`, `30m` into seconds.
pub fn parse_duration(s: &str) -> Result<u64, String> {
    let s = s.trim();
    if s.is_empty() {
        return Err("empty duration".into());
    }

    let split = s
        .find(|c: char| !c.is_ascii_digit())
        .unwrap_or(s.len());
    let (num, suffix) = s.split_at(split);

    if num.is_empty() {
        return Err(format!("duration must start with digits: {s}"));
    }

    let n: u64 = num
        .parse()
        .map_err(|_| format!("bad number in duration: {num}"))?;

    let mul: u64 = match suffix {
        "" | "s" => 1,
        "m" => 60,
        "h" => 60 * 60,
        "d" => 24 * 60 * 60,
        "w" => 7 * 24 * 60 * 60,
        other => return Err(format!("unknown duration suffix: {other}")),
    };

    n.checked_mul(mul)
        .ok_or_else(|| format!("duration overflow: {s}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seconds() {
        assert_eq!(parse_duration("0").unwrap(), 0);
        assert_eq!(parse_duration("30").unwrap(), 30);
        assert_eq!(parse_duration("45s").unwrap(), 45);
    }

    #[test]
    fn minutes_hours() {
        assert_eq!(parse_duration("5m").unwrap(), 300);
        assert_eq!(parse_duration("2h").unwrap(), 7200);
    }

    #[test]
    fn days_weeks() {
        assert_eq!(parse_duration("7d").unwrap(), 7 * 86400);
        assert_eq!(parse_duration("1w").unwrap(), 7 * 86400);
        assert_eq!(parse_duration("2w").unwrap(), 14 * 86400);
    }

    #[test]
    fn empty_error() {
        assert!(parse_duration("").is_err());
    }

    #[test]
    fn bad_suffix_error() {
        assert!(parse_duration("1y").is_err());
        assert!(parse_duration("5ms").is_err());
    }

    #[test]
    fn bad_number_error() {
        assert!(parse_duration("d").is_err());
        assert!(parse_duration("abc").is_err());
    }
}
