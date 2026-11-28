import { describe, expect, it } from "vitest";
import {
  addUtcDays,
  customBounds,
  resolveEffectivePeriod,
  resolveTokenRange,
  sumTokenDays,
  utcDate,
} from "./tokenRange";
import type { TokenUsageDay, TokenUsagePeriod, UsageReport } from "../types/models";

const NOW = Date.UTC(2026, 4, 16, 12); // 2026-05-16
const period: TokenUsagePeriod = {
  starts_at: Date.UTC(2026, 4, 1),
  resets_at: Date.UTC(2026, 5, 1),
  estimated: false,
};

const quotaReport: UsageReport = {
  plan_type: "",
  fetched_at: NOW,
  windows: [
    {
      key: "monthly",
      label: "近一月",
      quota: 100,
      used: 10,
      remaining: 90,
      percent: 10,
      subscribe_time: Date.UTC(2026, 5, 1),
      reset_time: Date.UTC(2026, 5, 1),
      reset_in_secs: 0,
    },
  ],
};

const days: TokenUsageDay[] = [
  {
    date: "2026-05-02",
    requests: 1,
    input_tokens: 10,
    output_tokens: 0,
    cache_read_tokens: 0,
    cache_write_tokens: 0,
    total_tokens: 10,
    cost_microcents: 100,
  },
  {
    date: "2026-05-10",
    requests: 2,
    input_tokens: 20,
    output_tokens: 5,
    cache_read_tokens: 5,
    cache_write_tokens: 5,
    total_tokens: 35,
    cost_microcents: 200,
  },
  {
    date: "2026-05-15",
    requests: 3,
    input_tokens: 30,
    output_tokens: 5,
    cache_read_tokens: 5,
    cache_write_tokens: 5,
    total_tokens: 45,
    cost_microcents: 300,
  },
];

describe("token range helpers", () => {
  it("formats and shifts UTC dates", () => {
    expect(utcDate(NOW)).toBe("2026-05-16");
    expect(addUtcDays("2026-05-16", -89)).toBe("2026-02-16");
    expect(addUtcDays("2026-12-31", 1)).toBe("2027-01-01");
  });

  it("bounds a custom range to the 90-day export window", () => {
    expect(customBounds(NOW)).toEqual({ min: "2026-02-16", max: "2026-05-16" });
  });

  it("prefers the exact Go period and falls back to the monthly quota window", () => {
    expect(resolveEffectivePeriod(period, null)).toEqual(period);
    expect(resolveEffectivePeriod(null, quotaReport)).toEqual({
      starts_at: Date.UTC(2026, 5, 1) - 30 * 86_400_000,
      resets_at: Date.UTC(2026, 5, 1),
      estimated: true,
    });
    expect(resolveEffectivePeriod(null, null)).toBeNull();
  });

  it("resolves the 30-day default", () => {
    expect(
      resolveTokenRange({
        mode: "30d",
        period,
        customStart: "2026-05-01",
        customEnd: "2026-05-16",
        nowMs: NOW,
      }),
    ).toEqual({ start: null, end: "2026-05-16", label: "近 30 天", note: null });
  });

  it("resolves and clamps the subscription period", () => {
    expect(
      resolveTokenRange({
        mode: "period",
        period,
        customStart: "2026-05-01",
        customEnd: "2026-05-16",
        nowMs: NOW,
      }),
    ).toEqual({
      start: "2026-05-01",
      end: "2026-05-16",
      label: "本期订阅 · 5 月 1 日 – 今天",
      note: null,
    });

    const oldPeriod = { ...period, starts_at: Date.UTC(2026, 0, 1) };
    expect(
      resolveTokenRange({
        mode: "period",
        period: oldPeriod,
        customStart: "2026-05-01",
        customEnd: "2026-05-16",
        nowMs: NOW,
      }),
    ).toEqual({
      start: "2026-02-16",
      end: "2026-05-16",
      label: "本期订阅 · 2 月 16 日 – 今天",
      note: "本期起点早于 90 天导出窗口，仅统计最近 90 天。",
    });
  });

  it("labels an estimated period", () => {
    const estimated = resolveEffectivePeriod(null, quotaReport)!;
    expect(
      resolveTokenRange({
        mode: "period",
        period: estimated,
        customStart: "2026-05-01",
        customEnd: "2026-05-16",
        nowMs: NOW,
      }).label,
    ).toContain("约本期订阅");
  });

  it("clamps a custom range and fixes start > end", () => {
    expect(
      resolveTokenRange({
        mode: "custom",
        period,
        customStart: "2026-05-20",
        customEnd: "2026-05-10",
        nowMs: NOW,
      }),
    ).toEqual({
      start: "2026-05-16",
      end: "2026-05-16",
      label: "5 月 16 日",
      note: null,
    });
  });

  it("sums an inclusive day range", () => {
    const report = sumTokenDays(days, "2026-05-10", "2026-05-15", NOW);
    expect(report.requests).toBe(5);
    expect(report.input_tokens).toBe(50);
    expect(report.output_tokens).toBe(10);
    expect(report.cache_read_tokens).toBe(10);
    expect(report.cache_write_tokens).toBe(10);
    expect(report.total_tokens).toBe(80);
    expect(report.cost_microcents).toBe(500);
    expect(report.fetched_at).toBe(NOW);
  });
});
