//! Parses the OpenCode Console workspace token-usage summary and export.
//!
//! `GET /console/api/usage/summary?range=30d&includeLegacyKeys=true` returns
//! workspace-wide totals for the requested window:
//!
//! ```json
//! {
//!   "totalRequests": "123",
//!   "totalInputTokens": "1000",
//!   "totalOutputTokens": "2000",
//!   "totalCacheReadTokens": "3000",
//!   "totalCacheWrite5mTokens": "40",
//!   "totalCacheWrite1hTokens": "60",
//!   "totalCostMicroCents": "30000000",
//!   "services": []
//! }
//! ```
//!
//! Every numeric field is serialized as a decimal string because the Console
//! stores `BigInt` values. The parser accepts those strings or plain JSON
//! integers and rejects negative, fractional, non-numeric, missing, and
//! overflowing values with a typed [`OpenCodeError::Parse`] error. A payload
//! that cannot be understood is never reported as zero usage.
//!
//! Mapping rules:
//!
//! * `totalCacheWrite5mTokens` + `totalCacheWrite1hTokens` become
//!   [`TokenUsageReport::cache_write_tokens`].
//! * `total_tokens` sums input, output, cache read and cache write, matching
//!   the Console's own `totalTokens` getter.
//! * `totalCostMicroCents` is kept in microcents (`1 USD = 100,000,000`) so
//!   the frontend owns the display rounding and no precision is lost here.

use crate::serde_util::deserialize_u64;
use crate::OpenCodeError;
use serde::{Deserialize, Serialize};

/// Query range requested by the application.
pub const TOKEN_USAGE_RANGE: &str = "30d";

/// Export window requested for the per-day usage CSV.
pub const TOKEN_EXPORT_RANGE: &str = "90d";

/// Display-ready workspace token usage for one period.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct TokenUsageReport {
    /// Period the server aggregated, e.g. `"30d"`.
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

/// Parses the Console usage summary into the shared token report.
///
/// `range` is the query value the caller requested (the response does not echo
/// it), and `now_ms` is stored as the fetch timestamp for display.
pub fn parse_token_usage(
    json: &str,
    range: &str,
    now_ms: i64,
) -> Result<TokenUsageReport, OpenCodeError> {
    let response: TokenUsageResponse = serde_json::from_str(json)
        .map_err(|error| OpenCodeError::Parse(format!("invalid token usage response: {error}")))?;

    let cache_write_tokens = response
        .total_cache_write_5m_tokens
        .checked_add(response.total_cache_write_1h_tokens)
        .ok_or_else(|| OpenCodeError::Parse("token cache-write total overflowed u64".to_owned()))?;
    let total_tokens = response
        .total_input_tokens
        .checked_add(response.total_output_tokens)
        .and_then(|total| total.checked_add(response.total_cache_read_tokens))
        .and_then(|total| total.checked_add(cache_write_tokens))
        .ok_or_else(|| OpenCodeError::Parse("token total overflowed u64".to_owned()))?;

    Ok(TokenUsageReport {
        range: range.to_owned(),
        requests: response.total_requests,
        input_tokens: response.total_input_tokens,
        output_tokens: response.total_output_tokens,
        cache_read_tokens: response.total_cache_read_tokens,
        cache_write_tokens,
        total_tokens,
        cost_microcents: response.total_cost_micro_cents,
        fetched_at: now_ms,
    })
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

/// The subset of the Console summary the application consumes.
///
/// Required fields are not `Option`: a missing field is a contract change and
/// must fail rather than silently read as zero.
#[derive(Debug, Deserialize)]
struct TokenUsageResponse {
    #[serde(rename = "totalRequests", deserialize_with = "deserialize_u64")]
    total_requests: u64,
    #[serde(rename = "totalInputTokens", deserialize_with = "deserialize_u64")]
    total_input_tokens: u64,
    #[serde(rename = "totalOutputTokens", deserialize_with = "deserialize_u64")]
    total_output_tokens: u64,
    #[serde(rename = "totalCacheReadTokens", deserialize_with = "deserialize_u64")]
    total_cache_read_tokens: u64,
    #[serde(
        rename = "totalCacheWrite5mTokens",
        deserialize_with = "deserialize_u64"
    )]
    total_cache_write_5m_tokens: u64,
    #[serde(
        rename = "totalCacheWrite1hTokens",
        deserialize_with = "deserialize_u64"
    )]
    total_cache_write_1h_tokens: u64,
    #[serde(rename = "totalCostMicroCents", deserialize_with = "deserialize_u64")]
    total_cost_micro_cents: u64,
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW_MS: i64 = 1_778_800_000_000;

    fn summary(
        requests: &str,
        input: &str,
        output: &str,
        cache_read: &str,
        cache_write_5m: &str,
        cache_write_1h: &str,
        cost: &str,
    ) -> String {
        format!(
            r#"{{"totalRequests":{requests},"totalInputTokens":{input},"totalOutputTokens":{output},"totalCacheReadTokens":{cache_read},"totalCacheWrite5mTokens":{cache_write_5m},"totalCacheWrite1hTokens":{cache_write_1h},"totalCostMicroCents":{cost},"services":[]}}"#
        )
    }

    fn valid() -> String {
        summary(
            r#""123""#,
            r#""1000""#,
            r#""2000""#,
            r#""3000""#,
            r#""40""#,
            r#""60""#,
            r#""30000000""#,
        )
    }

    #[test]
    fn parses_string_totals_and_computes_the_buckets() {
        let report =
            parse_token_usage(&valid(), TOKEN_USAGE_RANGE, NOW_MS).expect("the summary is valid");

        assert_eq!(report.range, "30d");
        assert_eq!(report.requests, 123);
        assert_eq!(report.input_tokens, 1000);
        assert_eq!(report.output_tokens, 2000);
        assert_eq!(report.cache_read_tokens, 3000);
        assert_eq!(report.cache_write_tokens, 100);
        assert_eq!(report.total_tokens, 6100);
        assert_eq!(report.cost_microcents, 30_000_000);
        assert_eq!(report.fetched_at, NOW_MS);
    }

    #[test]
    fn accepts_plain_json_integers() {
        let json = summary("1", "10", "20", "30", "4", "6", "100");
        let report =
            parse_token_usage(&json, TOKEN_USAGE_RANGE, NOW_MS).expect("integers are accepted");
        assert_eq!(report.total_tokens, 70);
        assert_eq!(report.cache_write_tokens, 10);
    }

    #[test]
    fn rejects_a_missing_required_field() {
        let json = r#"{"totalRequests":"1","totalInputTokens":"10","totalOutputTokens":"20","totalCacheReadTokens":"30","totalCacheWrite5mTokens":"4","totalCostMicroCents":"0"}"#;
        let error = parse_token_usage(json, TOKEN_USAGE_RANGE, NOW_MS)
            .expect_err("a missing cache-write bucket must fail");
        assert!(matches!(error, OpenCodeError::Parse(_)));
    }

    #[test]
    fn rejects_negative_fractional_and_non_numeric_values() {
        for value in [r#""-1""#, r#""1.5""#, r#""abc""#, "1.5", "-1"] {
            let json = summary("1", "10", "20", "30", "4", "6", value);
            let error = parse_token_usage(&json, TOKEN_USAGE_RANGE, NOW_MS).expect_err(value);
            assert!(
                matches!(error, OpenCodeError::Parse(_)),
                "value {value} must fail, got {error:?}"
            );
        }
    }

    #[test]
    fn rejects_overflowing_totals() {
        let json = summary(
            "1",
            "10",
            "20",
            "30",
            r#""18446744073709551615""#,
            r#""1""#,
            "0",
        );
        let error = parse_token_usage(&json, TOKEN_USAGE_RANGE, NOW_MS)
            .expect_err("cache-write overflow must fail");
        assert!(matches!(error, OpenCodeError::Parse(_)));
    }

    #[test]
    fn keeps_zero_usage_as_a_valid_report() {
        let json = summary("0", "0", "0", "0", "0", "0", "0");
        let report =
            parse_token_usage(&json, TOKEN_USAGE_RANGE, NOW_MS).expect("an empty window is valid");
        assert_eq!(report.total_tokens, 0);
        assert_eq!(report.cost_microcents, 0);
    }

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
