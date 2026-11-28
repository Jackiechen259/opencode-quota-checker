//! Parses the OpenCode Console workspace usage export CSV.
//!
//! `GET /console/api/v2/usage/export?range=90d` returns one row per workspace,
//! user, provider and model per UTC day:
//!
//! ```csv
//! day,user_type,user_id,user_name,provider,model,requests,input_tokens,output_tokens,cache_read_tokens,cache_write_5m_tokens,cache_write_1h_tokens,cost_micro_cents,cost_usd
//! 2026-11-26,member,user_1,Ada,opencode,claude-haiku-5-5,5,50,10,15,2,3,500,0.000005
//! ```
//!
//! Columns are located by name, so their order and any extra columns are
//! irrelevant. Rows sharing a day are aggregated across users, providers and
//! models into one [`TokenUsageDay`]. Mapping rules:
//!
//! * `cache_write_5m_tokens` + `cache_write_1h_tokens` become
//!   [`TokenUsageDay::cache_write_tokens`].
//! * `total_tokens` sums input, output, cache read and cache write, matching
//!   the Console's own `totalTokens` getter.
//! * `cost_micro_cents` is kept in microcents (`1 USD = 100,000,000`) so the
//!   frontend owns the display rounding and no precision is lost here.
//!
//! A malformed export (missing columns, invalid dates or numbers, overflowing
//! totals) fails with a typed [`OpenCodeError::Parse`] error; it is never
//! reported as zero usage.

use crate::OpenCodeError;
use serde::{Deserialize, Serialize};

/// Label of the 30-day report carried by the DTO.
///
/// This is the aggregation window the application derives from the export; the
/// HTTP request range is [`TOKEN_EXPORT_RANGE`] (`"90d"`), not this value.
pub const TOKEN_USAGE_RANGE: &str = "30d";

/// Export window requested for the per-day usage CSV.
pub const TOKEN_EXPORT_RANGE: &str = "90d";

/// Display-ready workspace token usage for one period.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct TokenUsageReport {
    /// Label for the aggregated range, e.g. `"30d"`.
    pub range: String,
    /// Total requests in the period.
    pub requests: u64,
    /// Uncached input tokens.
    pub input_tokens: u64,
    /// Output tokens.
    pub output_tokens: u64,
    /// Cached input tokens read.
    pub cache_read_tokens: u64,
    /// Cached input tokens written (5-minute + 1-hour buckets).
    pub cache_write_tokens: u64,
    /// Sum of every token bucket.
    pub total_tokens: u64,
    /// Estimated cost in microcents (`1 USD = 100,000,000`).
    pub cost_microcents: u64,
    /// Fetch timestamp in milliseconds.
    pub fetched_at: i64,
}

/// One UTC day of the Console usage export, aggregated across rows.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct TokenUsageDay {
    /// UTC day in `YYYY-MM-DD` form.
    pub date: String,
    /// Total requests in the day.
    pub requests: u64,
    /// Uncached input tokens.
    pub input_tokens: u64,
    /// Output tokens.
    pub output_tokens: u64,
    /// Cached input tokens read.
    pub cache_read_tokens: u64,
    /// Cached input tokens written (5-minute + 1-hour buckets).
    pub cache_write_tokens: u64,
    /// Sum of every token bucket.
    pub total_tokens: u64,
    /// Estimated cost in microcents (`1 USD = 100,000,000`).
    pub cost_microcents: u64,
}

/// The Go subscription period a token report covers.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct TokenUsagePeriod {
    /// Period start in milliseconds since the Unix epoch.
    pub starts_at: i64,
    /// Period reset time in milliseconds since the Unix epoch.
    pub resets_at: i64,
    /// Whether the period dates are estimated rather than reported by the server.
    pub estimated: bool,
}

/// Parses the Console usage export CSV into per-day aggregates.
///
/// Columns are located by name, so their order and any extra columns are
/// irrelevant. The export's 5-minute and 1-hour cache-write buckets are summed
/// into [`TokenUsageDay::cache_write_tokens`], and `total_tokens` sums every
/// token bucket. Missing columns, invalid dates, invalid numbers, and
/// overflowing totals fail with [`OpenCodeError::Parse`] rather than reporting
/// zero usage.
pub fn parse_token_export(csv: &str) -> Result<Vec<TokenUsageDay>, OpenCodeError> {
    let mut reader = csv::ReaderBuilder::new()
        .trim(csv::Trim::All)
        .from_reader(csv.as_bytes());
    let headers = reader
        .headers()
        .map_err(|error| OpenCodeError::Parse(format!("invalid token export header: {error}")))?
        .clone();

    let column = |name: &str| {
        headers
            .iter()
            .position(|header| header.trim_start_matches('\u{feff}') == name)
            .ok_or_else(|| OpenCodeError::Parse(format!("token export is missing column {name}")))
    };
    let day = column("day")?;
    let requests = column("requests")?;
    let input = column("input_tokens")?;
    let output = column("output_tokens")?;
    let cache_read = column("cache_read_tokens")?;
    let cache_write_5m = column("cache_write_5m_tokens")?;
    let cache_write_1h = column("cache_write_1h_tokens")?;
    let cost = column("cost_micro_cents")?;

    let mut days = std::collections::BTreeMap::new();
    for record in reader.records() {
        let record = record
            .map_err(|error| OpenCodeError::Parse(format!("invalid token export row: {error}")))?;
        let value = |index: usize, name: &str| {
            record
                .get(index)
                .ok_or_else(|| OpenCodeError::Parse(format!("token export row is missing {name}")))
        };
        let raw_date = value(day, "day")?;
        let date = chrono::NaiveDate::parse_from_str(raw_date, "%Y-%m-%d")
            .map_err(|error| OpenCodeError::Parse(format!("invalid token export date: {error}")))?;
        let parse = |index: usize, name: &str| -> Result<u64, OpenCodeError> {
            value(index, name)?
                .parse::<u64>()
                .map_err(|error| OpenCodeError::Parse(format!("invalid {name}: {error}")))
        };

        let row_requests = parse(requests, "requests")?;
        let row_input = parse(input, "input_tokens")?;
        let row_output = parse(output, "output_tokens")?;
        let row_cache_read = parse(cache_read, "cache_read_tokens")?;
        let row_cache_write = parse(cache_write_5m, "cache_write_5m_tokens")?
            .checked_add(parse(cache_write_1h, "cache_write_1h_tokens")?)
            .ok_or_else(|| OpenCodeError::Parse("token cache-write overflowed u64".to_owned()))?;
        let row_total = row_input
            .checked_add(row_output)
            .and_then(|total| total.checked_add(row_cache_read))
            .and_then(|total| total.checked_add(row_cache_write))
            .ok_or_else(|| OpenCodeError::Parse("token total overflowed u64".to_owned()))?;
        let row_cost = parse(cost, "cost_micro_cents")?;

        let entry = days.entry(date).or_insert_with(|| TokenUsageDay {
            date: date.format("%Y-%m-%d").to_string(),
            requests: 0,
            input_tokens: 0,
            output_tokens: 0,
            cache_read_tokens: 0,
            cache_write_tokens: 0,
            total_tokens: 0,
            cost_microcents: 0,
        });
        entry.requests = entry
            .requests
            .checked_add(row_requests)
            .ok_or_else(|| OpenCodeError::Parse("token request total overflowed u64".to_owned()))?;
        entry.input_tokens = entry
            .input_tokens
            .checked_add(row_input)
            .ok_or_else(|| OpenCodeError::Parse("token input total overflowed u64".to_owned()))?;
        entry.output_tokens = entry
            .output_tokens
            .checked_add(row_output)
            .ok_or_else(|| OpenCodeError::Parse("token output total overflowed u64".to_owned()))?;
        entry.cache_read_tokens = entry
            .cache_read_tokens
            .checked_add(row_cache_read)
            .ok_or_else(|| {
                OpenCodeError::Parse("token cache-read total overflowed u64".to_owned())
            })?;
        entry.cache_write_tokens = entry
            .cache_write_tokens
            .checked_add(row_cache_write)
            .ok_or_else(|| {
                OpenCodeError::Parse("token cache-write total overflowed u64".to_owned())
            })?;
        entry.total_tokens = entry
            .total_tokens
            .checked_add(row_total)
            .ok_or_else(|| OpenCodeError::Parse("token total overflowed u64".to_owned()))?;
        entry.cost_microcents = entry
            .cost_microcents
            .checked_add(row_cost)
            .ok_or_else(|| OpenCodeError::Parse("token cost total overflowed u64".to_owned()))?;
    }

    Ok(days.into_values().collect())
}

/// Sums the export days within the inclusive `start`..=`end` range into a
/// [`TokenUsageReport`].
///
/// `range` is recorded on the report for display and `now_ms` becomes the
/// fetch timestamp; dates are compared as `YYYY-MM-DD` strings.
pub fn token_report_for_range(
    days: &[TokenUsageDay],
    start: &str,
    end: &str,
    range: &str,
    now_ms: i64,
) -> Result<TokenUsageReport, OpenCodeError> {
    let mut report = TokenUsageReport {
        range: range.to_owned(),
        requests: 0,
        input_tokens: 0,
        output_tokens: 0,
        cache_read_tokens: 0,
        cache_write_tokens: 0,
        total_tokens: 0,
        cost_microcents: 0,
        fetched_at: now_ms,
    };
    let checked = |value: u64, add: u64, field: &str| {
        value
            .checked_add(add)
            .ok_or_else(|| OpenCodeError::Parse(format!("{field} overflowed u64")))
    };
    for day in days
        .iter()
        .filter(|day| day.date.as_str() >= start && day.date.as_str() <= end)
    {
        report.requests = checked(report.requests, day.requests, "token requests")?;
        report.input_tokens = checked(report.input_tokens, day.input_tokens, "token input")?;
        report.output_tokens = checked(report.output_tokens, day.output_tokens, "token output")?;
        report.cache_read_tokens = checked(
            report.cache_read_tokens,
            day.cache_read_tokens,
            "token cache read",
        )?;
        report.cache_write_tokens = checked(
            report.cache_write_tokens,
            day.cache_write_tokens,
            "token cache write",
        )?;
        report.total_tokens = checked(report.total_tokens, day.total_tokens, "token total")?;
        report.cost_microcents =
            checked(report.cost_microcents, day.cost_microcents, "token cost")?;
    }
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW_MS: i64 = 1_778_800_000_000;

    const EXPORT_CSV: &str =
        include_str!("../../../tests/fixtures/opencode-console/usage-export.csv");

    #[test]
    fn parses_and_aggregates_export_rows_by_day() {
        let days = parse_token_export(EXPORT_CSV).expect("the export parses");
        assert_eq!(days.len(), 3);
        assert_eq!(days[0].date, "2026-11-24");
        assert_eq!(days[2].date, "2026-11-26");
        assert_eq!(days[1].requests, 2);
        assert_eq!(days[2].requests, 15);
        assert_eq!(days[2].input_tokens, 150);
        assert_eq!(days[2].output_tokens, 30);
        assert_eq!(days[2].cache_read_tokens, 45);
        assert_eq!(days[2].cache_write_tokens, 15);
        assert_eq!(days[2].total_tokens, 240);
        assert_eq!(days[2].cost_microcents, 1_500);
    }

    #[test]
    fn accepts_reordered_columns_and_extra_columns() {
        let csv = "model,day,extra,cost_micro_cents,cache_write_1h_tokens,cache_write_5m_tokens,cache_read_tokens,output_tokens,input_tokens,requests\n\
                   x,2026-11-26,ignored,300,4,6,10,20,40,3\n";
        let days = parse_token_export(csv).expect("reordered columns parse");
        assert_eq!(days.len(), 1);
        assert_eq!(days[0].requests, 3);
        assert_eq!(days[0].input_tokens, 40);
        assert_eq!(days[0].output_tokens, 20);
        assert_eq!(days[0].cache_read_tokens, 10);
        assert_eq!(days[0].cache_write_tokens, 10);
        assert_eq!(days[0].total_tokens, 80);
        assert_eq!(days[0].cost_microcents, 300);
    }

    #[test]
    fn accepts_a_utf8_bom_on_the_header() {
        let csv = "\u{feff}day,requests,input_tokens,output_tokens,cache_read_tokens,cache_write_5m_tokens,cache_write_1h_tokens,cost_micro_cents\n\
                   2026-11-26,1,2,3,4,5,6,7\n";
        let days = parse_token_export(csv).expect("a BOM does not hide the first column");
        assert_eq!(days[0].cache_write_tokens, 11);
        assert_eq!(days[0].total_tokens, 20);
    }

    #[test]
    fn accepts_a_header_only_export() {
        let csv = "day,requests,input_tokens,output_tokens,cache_read_tokens,cache_write_5m_tokens,cache_write_1h_tokens,cost_micro_cents\n";
        assert!(parse_token_export(csv)
            .expect("an empty export is valid")
            .is_empty());
    }

    #[test]
    fn rejects_missing_columns() {
        let csv = "day,requests,input_tokens,output_tokens,cache_read_tokens,cache_write_5m_tokens,cost_micro_cents\n\
                   2026-11-26,1,2,3,4,5,7\n";
        let error = parse_token_export(csv).expect_err("a missing cache-write bucket must fail");
        assert!(matches!(error, OpenCodeError::Parse(_)));
    }

    #[test]
    fn rejects_invalid_dates_and_numbers() {
        let base = "day,requests,input_tokens,output_tokens,cache_read_tokens,cache_write_5m_tokens,cache_write_1h_tokens,cost_micro_cents\n";

        let bad_date = format!("{base}2026-13-01,1,2,3,4,5,6,7\n");
        assert!(matches!(
            parse_token_export(&bad_date).expect_err("invalid date"),
            OpenCodeError::Parse(_)
        ));

        for value in ["", "-1", "1.5", "abc"] {
            let csv = format!("{base}2026-11-26,{value},2,3,4,5,6,7\n");
            assert!(
                matches!(
                    parse_token_export(&csv).expect_err(value),
                    OpenCodeError::Parse(_)
                ),
                "{value:?} must fail"
            );
        }
    }

    #[test]
    fn rejects_overflowing_daily_totals() {
        let csv = "day,requests,input_tokens,output_tokens,cache_read_tokens,cache_write_5m_tokens,cache_write_1h_tokens,cost_micro_cents\n\
                   2026-11-26,18446744073709551615,1,1,1,0,0,1\n\
                   2026-11-26,1,1,1,1,0,0,1\n";
        let error = parse_token_export(csv).expect_err("daily overflow must fail");
        assert!(matches!(error, OpenCodeError::Parse(_)));
    }

    #[test]
    fn builds_a_report_for_an_inclusive_range() {
        let days = parse_token_export(EXPORT_CSV).expect("the export parses");
        let report = token_report_for_range(&days, "2026-11-25", "2026-11-26", "30d", NOW_MS)
            .expect("the range sums");

        assert_eq!(report.range, "30d");
        assert_eq!(report.requests, 17);
        assert_eq!(report.input_tokens, 170);
        assert_eq!(report.output_tokens, 34);
        assert_eq!(report.cache_read_tokens, 51);
        assert_eq!(report.cache_write_tokens, 17);
        assert_eq!(report.total_tokens, 272);
        assert_eq!(report.cost_microcents, 1_700);
        assert_eq!(report.fetched_at, NOW_MS);
    }

    #[test]
    fn builds_a_zero_report_for_an_empty_range() {
        let days = parse_token_export(EXPORT_CSV).expect("the export parses");
        let report = token_report_for_range(&days, "2026-11-20", "2026-11-21", "30d", NOW_MS)
            .expect("an empty range is valid");
        assert_eq!(report.requests, 0);
        assert_eq!(report.total_tokens, 0);
        assert_eq!(report.cost_microcents, 0);
    }
}
