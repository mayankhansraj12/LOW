//! `cargo xtask prices-check`: the rows of `crates/low-core/src/prices.toml` whose page was
//! read more than 90 days ago, for the release checklist. Reads the file only: nothing is
//! fetched. Fails when a row is stale or has no `as_of`.

use std::path::Path;

/// A row is stale after this many days.
pub const STALE_DAYS: i64 = 90;

/// One `[[prices]]` row as far as the check needs it.
#[derive(Debug, PartialEq, Eq)]
pub struct Row {
    pub provider: String,
    pub model: String,
    pub as_of: Option<String>,
}

/// The rows of a price table, read line by line (`provider`, `model` and `as_of` keys of
/// each `[[prices]]`; tiers are skipped).
pub fn rows(text: &str) -> Vec<Row> {
    let mut out: Vec<Row> = Vec::new();
    let mut in_row = false;
    for line in text.lines().map(str::trim) {
        if line.starts_with('[') {
            in_row = line == "[[prices]]";
            if in_row {
                out.push(Row {
                    provider: String::new(),
                    model: String::new(),
                    as_of: None,
                });
            }
            continue;
        }
        let (Some(row), true) = (out.last_mut(), in_row) else {
            continue;
        };
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        let value = value.trim().trim_matches('"').to_string();
        match key.trim() {
            "provider" => row.provider = value,
            "model" => row.model = value,
            "as_of" => row.as_of = Some(value),
            _ => {}
        }
    }
    out
}

/// Days since 1970-01-01 of a `YYYY-MM-DD` date (proleptic Gregorian).
pub fn days(date: &str) -> Option<i64> {
    let mut it = date.splitn(3, '-');
    let y: i64 = it.next()?.parse().ok()?;
    let m: i64 = it.next()?.parse().ok()?;
    let d: i64 = it.next()?.parse().ok()?;
    if !(1..=12).contains(&m) || !(1..=31).contains(&d) {
        return None;
    }
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    Some(era * 146_097 + doe - 719_468)
}

/// Today in UTC, as days since 1970-01-01.
fn today() -> i64 {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64);
    secs.div_euclid(86_400)
}

/// The lines to print for rows that are stale or undated on day `today`.
pub fn stale(rows: &[Row], today: i64) -> Vec<String> {
    rows.iter()
        .filter_map(|r| {
            let name = format!("{}/{}", r.provider, r.model);
            match r.as_of.as_deref().map(|d| (d, days(d))) {
                None => Some(format!("{name}: no as_of")),
                Some((d, None)) => Some(format!("{name}: as_of `{d}` is not a date")),
                Some((d, Some(n))) if today - n > STALE_DAYS => {
                    Some(format!("{name}: read on {d}, {} days ago", today - n))
                }
                Some(_) => None,
            }
        })
        .collect()
}

pub fn run(root: &Path) -> Result<(), String> {
    let path = root.join("crates/low-core/src/prices.toml");
    let text = std::fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    let rows = rows(&text);
    let lines = stale(&rows, today());
    if lines.is_empty() {
        println!(
            "{} price rows, none older than {STALE_DAYS} days",
            rows.len()
        );
        return Ok(());
    }
    for l in &lines {
        println!("{l}");
    }
    Err(format!(
        "{} of {} price rows need checking against the providers' pages",
        lines.len(),
        rows.len()
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_rows_and_flags_old_or_undated_ones() {
        let text = "version = \"2026-11-29\"\n[[prices]]\nprovider = \"anthropic\"\nmodel = \"a\"\nas_of = \"2026-11-29\"\n[[prices.tier]]\nabove = 1\n[[prices]]\nprovider = \"openai\"\nmodel = \"b\"\nas_of = \"2026-01-01\"\n[[prices]]\nprovider = \"openai\"\nmodel = \"c\"\n";
        let r = rows(text);
        assert_eq!(r.len(), 3);
        assert_eq!(r[0].as_of.as_deref(), Some("2026-11-29"));
        let today = days("2026-12-01").unwrap();
        assert_eq!(
            stale(&r, today),
            [
                "openai/b: read on 2026-01-01, 334 days ago",
                "openai/c: no as_of"
            ]
        );
    }

    #[test]
    fn counts_days_like_the_calendar() {
        assert_eq!(days("1970-01-01"), Some(0));
        assert_eq!(days("2000-03-01"), Some(11_017));
        assert_eq!(
            days("2026-11-29").unwrap() - days("2026-08-31").unwrap(),
            90
        );
        assert_eq!(days("2026-13-01"), None);
    }

    #[test]
    fn the_shipped_table_reads() {
        let text = include_str!("../../crates/low-core/src/prices.toml");
        let r = rows(text);
        assert!(!r.is_empty());
        assert!(r.iter().all(|r| r.as_of.is_some() && !r.model.is_empty()));
    }
}
