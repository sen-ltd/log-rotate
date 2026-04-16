//! Size parser. Accepts plain bytes or SI/IEC suffixes.
//!
//! Grammar (case-insensitive):
//!
//! ```text
//!     <digits>
//!     <digits>K  | <digits>KB  | <digits>KiB
//!     <digits>M  | <digits>MB  | <digits>MiB
//!     <digits>G  | <digits>GB  | <digits>GiB
//! ```
//!
//! All multipliers are binary (1K = 1024), matching `logrotate` and
//! GNU `du -h`. `KB`/`K` are aliases — we do not try to be clever
//! about SI vs IEC; nobody writing a log rotation config cares about
//! the 2.4% difference and an alias is kinder than an error.

/// Parse a size string like `10M`, `500K`, `2G`, `1048576` into bytes.
pub fn parse_size(s: &str) -> Result<u64, String> {
    let s = s.trim();
    if s.is_empty() {
        return Err("empty size".into());
    }

    // Split digits from suffix.
    let split = s
        .find(|c: char| !c.is_ascii_digit())
        .unwrap_or(s.len());
    let (num, suffix) = s.split_at(split);

    if num.is_empty() {
        return Err(format!("size must start with digits: {s}"));
    }

    let n: u64 = num
        .parse()
        .map_err(|_| format!("bad number in size: {num}"))?;

    let mul: u64 = match suffix.to_ascii_uppercase().as_str() {
        "" | "B" => 1,
        "K" | "KB" | "KIB" => 1024,
        "M" | "MB" | "MIB" => 1024 * 1024,
        "G" | "GB" | "GIB" => 1024 * 1024 * 1024,
        other => return Err(format!("unknown size suffix: {other}")),
    };

    n.checked_mul(mul)
        .ok_or_else(|| format!("size overflow: {s}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plain_bytes() {
        assert_eq!(parse_size("0").unwrap(), 0);
        assert_eq!(parse_size("1024").unwrap(), 1024);
    }

    #[test]
    fn k_suffix() {
        assert_eq!(parse_size("1K").unwrap(), 1024);
        assert_eq!(parse_size("10kb").unwrap(), 10 * 1024);
        assert_eq!(parse_size("2KiB").unwrap(), 2 * 1024);
    }

    #[test]
    fn m_suffix() {
        assert_eq!(parse_size("10M").unwrap(), 10 * 1024 * 1024);
        assert_eq!(parse_size("1mb").unwrap(), 1024 * 1024);
    }

    #[test]
    fn g_suffix() {
        assert_eq!(parse_size("2G").unwrap(), 2u64 * 1024 * 1024 * 1024);
    }

    #[test]
    fn empty_is_error() {
        assert!(parse_size("").is_err());
        assert!(parse_size("   ").is_err());
    }

    #[test]
    fn bad_suffix_is_error() {
        assert!(parse_size("10Q").is_err());
        assert!(parse_size("10TB").is_err()); // we stop at G
    }

    #[test]
    fn bad_number_is_error() {
        assert!(parse_size("abc").is_err());
        assert!(parse_size("K").is_err());
    }
}
