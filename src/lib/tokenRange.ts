// Pure date-range math for the workspace token usage card.
//
// Dates are UTC `YYYY-MM-DD` strings compared lexicographically, and every
// range is inclusive. The Console export covers 90 days including today, so
// custom bounds and the subscription start are clamped to that window. Kept
// out of the component so the label rules and the aggregation are testable.

import type {
  TokenUsageDay,
  TokenUsagePeriod,
  TokenUsageReport,
  UsageReport,
} from "../types/models";

const DAY_MS = 86_400_000;

/** Days covered by the Console export CSV, including today. */
export const TOKEN_EXPORT_DAYS = 90;

/** Range selector state: the fixed default, the subscription period, or a custom window. */
export type TokenRangeMode = "30d" | "period" | "custom";

/** Resolved inclusive date range rendered by the card. */
export interface TokenRange {
  /** `null` for the default 30-day range, which uses the backend `report`. */
  start: string | null;
  end: string;
  label: string;
  note: string | null;
}

/** Format a timestamp as a UTC `YYYY-MM-DD` date. */
export function utcDate(ms: number): string {
  const date = new Date(ms);
  const year = date.getUTCFullYear();
  const month = String(date.getUTCMonth() + 1).padStart(2, "0");
  const day = String(date.getUTCDate()).padStart(2, "0");
  return `${year}-${month}-${day}`;
}

/** Shift a UTC date by whole days. */
export function addUtcDays(date: string, days: number): string {
  return utcDate(Date.parse(`${date}T00:00:00Z`) + days * DAY_MS);
}

/** Earliest and latest dates the custom picker may offer. */
export function customBounds(nowMs: number): { min: string; max: string } {
  const max = utcDate(nowMs);
  return { min: addUtcDays(max, -(TOKEN_EXPORT_DAYS - 1)), max };
}

/** `2026-05-01` → `5 月 1 日`. */
function formatDateLabel(date: string): string {
  const [, month, day] = date.split("-");
  return `${Number(month)} 月 ${Number(day)} 日`;
}

function clampDate(date: string, min: string, max: string): string {
  if (date < min) return min;
  if (date > max) return max;
  return date;
}

/**
 * The period the "本期订阅" range should show.
 *
 * The exact Go period wins. When the backend could not read the Go status,
 * fall back to the monthly quota window (`reset_time − 30 days`) and mark the
 * result estimated so the label never claims a precision it does not have.
 */
export function resolveEffectivePeriod(
  period: TokenUsagePeriod | null,
  quotaReport: UsageReport | null,
): TokenUsagePeriod | null {
  if (period !== null) return period;
  const monthly = quotaReport?.windows.find((window) => window.key === "monthly");
  if (!monthly) return null;
  return {
    starts_at: monthly.reset_time - 30 * DAY_MS,
    resets_at: monthly.reset_time,
    estimated: true,
  };
}

/**
 * Resolve the selected range into the dates and label the card renders.
 *
 * `30d` keeps `start: null` because the card renders the backend's 30-day
 * `report` directly.
 * `period` clamps the subscription start to the export window and notes when
 * data was dropped. `custom` clamps both ends and collapses an inverted range
 * so `start <= end` always holds.
 */
export function resolveTokenRange(args: {
  mode: TokenRangeMode;
  period: TokenUsagePeriod | null;
  customStart: string;
  customEnd: string;
  nowMs: number;
}): TokenRange {
  const { mode, period, customStart, customEnd, nowMs } = args;
  const today = utcDate(nowMs);
  const { min } = customBounds(nowMs);
  const defaultRange: TokenRange = {
    start: null,
    end: today,
    label: "近 30 天",
    note: null,
  };

  if (mode === "30d") return defaultRange;

  if (mode === "period") {
    if (period === null) return defaultRange;
    const rawStart = utcDate(period.starts_at);
    const start = clampDate(rawStart, min, today);
    return {
      start,
      end: today,
      label: `${period.estimated ? "约本期订阅" : "本期订阅"} · ${formatDateLabel(start)} – 今天`,
      note:
        rawStart < min ? "本期起点早于 90 天导出窗口，仅统计最近 90 天。" : null,
    };
  }

  const start = clampDate(customStart, min, today);
  let end = clampDate(customEnd, min, today);
  if (start > end) end = start;
  return {
    start,
    end,
    label:
      start === end
        ? formatDateLabel(start)
        : `${formatDateLabel(start)} – ${formatDateLabel(end)}`,
    note: null,
  };
}

/** Sum the daily series over an inclusive range, ignoring days outside it. */
export function sumTokenDays(
  days: TokenUsageDay[],
  start: string,
  end: string,
  nowMs: number,
): TokenUsageReport {
  const inRange = days.filter((day) => day.date >= start && day.date <= end);
  const sum = (pick: (day: TokenUsageDay) => number) =>
    inRange.reduce((total, day) => total + pick(day), 0);
  return {
    range: "custom",
    requests: sum((day) => day.requests),
    input_tokens: sum((day) => day.input_tokens),
    output_tokens: sum((day) => day.output_tokens),
    cache_read_tokens: sum((day) => day.cache_read_tokens),
    cache_write_tokens: sum((day) => day.cache_write_tokens),
    total_tokens: sum((day) => day.total_tokens),
    cost_microcents: sum((day) => day.cost_microcents),
    fetched_at: nowMs,
  };
}
