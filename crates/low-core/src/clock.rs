//! The computer's own time zone, for dates the apps show ("Yesterday", "Mar 4").

/// Seconds east of UTC in the system's time zone at Unix time `unix` (summer time
/// included); 0 when the time zone cannot be read.
pub fn utc_offset(unix: i64) -> i32 {
    jiff::Timestamp::from_second(unix)
        .map(|t| jiff::tz::TimeZone::system().to_offset(t).seconds())
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_offset_is_within_a_day() {
        let o = super::utc_offset(1_790_000_000);
        assert!(o.abs() <= 18 * 3600, "{o}");
    }
}
