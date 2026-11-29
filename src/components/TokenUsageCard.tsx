// Workspace token usage card: totals, token buckets, requests, and the
// Console-estimated cost for the default 30-day export, the current
// subscription period, or a custom UTC date range.
//
// The data is best-effort: a token-usage failure never affects the quota
// cards. The card therefore owns its own loading/error presentation and keeps
// the last successful report visible when a refresh fails.

import { useRef, useState, type KeyboardEvent, type ReactNode } from "react";
import { api } from "../services/tauri";
import { compact, number, relative, usdFromMicrocents } from "../lib/format";
import {
  addUtcDays,
  customBounds,
  formatDateLabel,
  inclusiveUtcDays,
  presetCustomRange,
  resolveEffectivePeriod,
  resolveTokenRange,
  seedCustomRange,
  shiftCustomRange,
  sumTokenDays,
  utcDate,
  type TokenRangeMode,
} from "../lib/tokenRange";
import type {
  AppError,
  TokenUsageDto,
  TokenUsageReport,
  UsageReport,
} from "../types/models";
import { Card, Notice, SectionHeader } from "./common";
import { Icons } from "./icons";

function permissionHint(error: AppError): boolean {
  return (
    error.code === "usage_permission_denied" ||
    error.code === "authentication_failed"
  );
}

function openConsole() {
  void api.openConsolePage().catch((caught) => {
    console.error("[token-usage] open_console_page failed", caught);
  });
}

function tokenErrorMessage(error: AppError): string {
  if (error.code === "parse_failed") {
    return "Token 用量接口返回了无法识别的数据。";
  }
  return error.user;
}

function TokenStat({
  label,
  value,
  exact,
}: {
  label: string;
  value: string;
  exact: string;
}) {
  return (
    <div className="stat-tile">
      <span className="stat-tile-label">{label}</span>
      <span className="stat-tile-value" title={exact}>
        {value}
      </span>
    </div>
  );
}

function TokenError({ error }: { error: AppError }) {
  return (
    <div className="token-usage-error">
      <Notice kind="warning">暂时无法读取 Token 用量：{tokenErrorMessage(error)}</Notice>
      {permissionHint(error) ? (
        <button type="button" className="btn btn-secondary" onClick={openConsole}>
          打开 Console
        </button>
      ) : null}
    </div>
  );
}

function TokenSkeleton() {
  return (
    <Card>
      <div
        className="token-usage-skeleton"
        aria-busy="true"
        aria-label="正在加载 Token 用量"
      >
        <span className="sk sk-line" style={{ width: 180, height: 32 }} aria-hidden="true" />
        <span className="sk sk-line" style={{ width: 120 }} aria-hidden="true" />
        <div className="overview-stats token-usage-stats" aria-hidden="true">
          {[0, 1, 2, 3].map((index) => (
            <span className="sk sk-tile" key={index} />
          ))}
        </div>
      </div>
    </Card>
  );
}

function TokenData({
  report,
  token,
  nowMs,
  rangeRow,
}: {
  report: TokenUsageReport;
  token: TokenUsageDto;
  nowMs: number;
  rangeRow?: ReactNode;
}) {
  const updatedAt = token.lastSuccessMs ?? report.fetched_at;
  return (
    <Card className="token-usage-card">
      {rangeRow}
      <div className="overview-hero token-usage-hero">
        <div className="token-usage-total">
          <span
            className="overview-hero-value"
            title={`${number(report.total_tokens)} 个 Token`}
          >
            {compact(report.total_tokens)}
          </span>
          <span className="token-usage-total-label">总 Token</span>
        </div>
        <span className="token-usage-cost" title="按模型牌价折算，非实际扣费">
          折算费用 {usdFromMicrocents(report.cost_microcents)}
        </span>
      </div>
      <div className="overview-stats token-usage-stats">
        <TokenStat
          label="输入"
          value={compact(report.input_tokens)}
          exact={number(report.input_tokens)}
        />
        <TokenStat
          label="输出"
          value={compact(report.output_tokens)}
          exact={number(report.output_tokens)}
        />
        <TokenStat
          label="缓存读取"
          value={compact(report.cache_read_tokens)}
          exact={number(report.cache_read_tokens)}
        />
        <TokenStat
          label="缓存写入"
          value={compact(report.cache_write_tokens)}
          exact={number(report.cache_write_tokens)}
        />
      </div>
      <div className="token-usage-meta">
        <span>{token.loading ? "更新中…" : `更新于 ${relative(updatedAt, nowMs)}`}</span>
        <span>请求 {number(report.requests)}</span>
        <span className="token-usage-note">
          含缓存读取；费用按模型牌价折算，不含 Web 搜索等附加服务，非实际扣费
        </span>
      </div>
      {token.error ? (
        <div className="token-usage-error">
          <Notice kind="warning">
            Token 用量更新失败：{tokenErrorMessage(token.error)}
          </Notice>
          {permissionHint(token.error) ? (
            <button type="button" className="btn btn-secondary" onClick={openConsole}>
              打开 Console
            </button>
          ) : null}
        </div>
      ) : null}
    </Card>
  );
}

export function TokenUsageCard({
  token,
  nowMs,
  quotaReport,
}: {
  token: TokenUsageDto;
  nowMs: number;
  quotaReport: UsageReport | null;
}) {
  // Rules of Hooks: state stays above the loading/error early returns.
  const [mode, setMode] = useState<TokenRangeMode>("30d");
  const [customStart, setCustomStart] = useState(() => addUtcDays(utcDate(nowMs), -29));
  const [customEnd, setCustomEnd] = useState(() => utcDate(nowMs));
  const [customTouched, setCustomTouched] = useState(false);
  const optionRefs = useRef<Partial<Record<TokenRangeMode, HTMLButtonElement | null>>>({});

  if (!token.report && token.error) {
    return (
      <section className="dashboard-details token-usage">
        <SectionHeader
          icon={<Icons.Activity size={16} />}
          title="Token 用量"
          subtitle="当前工作区 · 全部模型 · 近 30 天"
        />
        <Card>
          <TokenError error={token.error} />
        </Card>
      </section>
    );
  }

  if (!token.report) {
    return (
      <section className="dashboard-details token-usage">
        <SectionHeader
          icon={<Icons.Activity size={16} />}
          title="Token 用量"
          subtitle="当前工作区 · 全部模型 · 近 30 天"
          trailing={<span className="details-count">正在加载…</span>}
        />
        <TokenSkeleton />
      </section>
    );
  }

  const dailyAvailable = token.lastSuccessMs !== null;
  const effectivePeriod = resolveEffectivePeriod(token.period, quotaReport);
  const periodAvailable = dailyAvailable && effectivePeriod !== null;
  const displayMode: TokenRangeMode =
    (mode === "period" && !periodAvailable) || (mode !== "30d" && !dailyAvailable)
      ? "30d"
      : mode;
  const range = resolveTokenRange({
    mode: displayMode,
    period: effectivePeriod,
    customStart,
    customEnd,
    nowMs,
  });
  const activeReport =
    range.start === null
      ? token.report
      : sumTokenDays(token.daily, range.start, range.end, nowMs);

  const today = utcDate(nowMs);
  const bounds = customBounds(nowMs);
  const periodStart = effectivePeriod ? utcDate(effectivePeriod.starts_at) : null;
  const clampedPeriodStart = periodStart
    ? periodStart < bounds.min
      ? bounds.min
      : periodStart > today
        ? today
        : periodStart
    : null;

  const selectMode = (nextMode: TokenRangeMode) => {
    if (nextMode === "custom" && !customTouched) {
      const seeded = seedCustomRange(displayMode, effectivePeriod, nowMs);
      setCustomStart(seeded.start);
      setCustomEnd(seeded.end);
    }
    setMode(nextMode);
  };

  const rangeOptions: Array<{
    value: TokenRangeMode;
    label: string;
    icon?: ReactNode;
    disabled: boolean;
    title: string;
  }> = [
    {
      value: "today",
      label: "今天",
      disabled: !dailyAvailable,
      title: dailyAvailable ? formatDateLabel(today) : "逐日用量暂不可用",
    },
    {
      value: "7d",
      label: "近 7 天",
      disabled: !dailyAvailable,
      title: dailyAvailable
        ? `${formatDateLabel(addUtcDays(today, -6))} – 今天`
        : "逐日用量暂不可用",
    },
    {
      value: "30d",
      label: "近 30 天",
      disabled: false,
      title: `${formatDateLabel(addUtcDays(today, -29))} – 今天`,
    },
    {
      value: "period",
      label: "本期订阅",
      disabled: !periodAvailable,
      title:
        periodAvailable && clampedPeriodStart && effectivePeriod
          ? `${effectivePeriod.estimated ? "约 " : ""}${formatDateLabel(clampedPeriodStart)} – 今天`
          : !dailyAvailable
            ? "逐日用量暂不可用"
            : "暂未获取到订阅周期",
    },
    {
      value: "custom",
      label: "自定义",
      icon: <Icons.Calendar size={13} />,
      disabled: !dailyAvailable,
      title: dailyAvailable ? "自定义 UTC 日期范围（最多 90 天）" : "逐日用量暂不可用",
    },
  ];

  const handleOptionKeyDown = (
    event: KeyboardEvent<HTMLButtonElement>,
    currentValue: TokenRangeMode,
  ) => {
    const enabled = rangeOptions.filter((option) => !option.disabled);
    if (enabled.length === 0) return;
    const currentIndex = enabled.findIndex((option) => option.value === currentValue);
    let targetIndex: number | null = null;
    if (event.key === "ArrowRight" || event.key === "ArrowDown") {
      targetIndex = currentIndex === -1 ? 0 : (currentIndex + 1) % enabled.length;
    } else if (event.key === "ArrowLeft" || event.key === "ArrowUp") {
      targetIndex =
        currentIndex === -1 ? 0 : (currentIndex - 1 + enabled.length) % enabled.length;
    } else if (event.key === "Home") {
      targetIndex = 0;
    } else if (event.key === "End") {
      targetIndex = enabled.length - 1;
    }
    if (targetIndex === null) return;
    event.preventDefault();
    const target = enabled[targetIndex];
    selectMode(target.value);
    optionRefs.current[target.value]?.focus();
  };

  const effectiveStart = range.start ?? customStart;
  const effectiveEnd = range.end;
  const dayCount = inclusiveUtcDays(effectiveStart, effectiveEnd);
  const customPresets = [14, 60, 90].map((days) => ({
    days,
    label: `近 ${days} 天`,
    ...presetCustomRange(days, nowMs),
  }));

  const rangeRow = (
    <>
      {displayMode === "custom" ? (
        <div className="token-usage-custom-bar">
          <div className="token-usage-custom-picker">
            <button
              type="button"
              className="token-range-step-btn"
              aria-label="上一区间"
              title="向前移动一个时间段"
              disabled={effectiveStart <= bounds.min}
              onClick={() => {
                const shifted = shiftCustomRange(effectiveStart, effectiveEnd, -1, nowMs);
                setCustomStart(shifted.start);
                setCustomEnd(shifted.end);
                setCustomTouched(true);
              }}
            >
              <Icons.ChevronLeft size={14} />
            </button>
            <div className="token-usage-date-group">
              <input
                type="date"
                aria-label="开始日期"
                title="开始日期 (UTC)"
                className="token-usage-date-input"
                min={bounds.min}
                max={bounds.max}
                value={effectiveStart}
                onChange={(event) => {
                  const value = event.target.value;
                  if (!value) return;
                  const next =
                    value < bounds.min ? bounds.min : value > bounds.max ? bounds.max : value;
                  setCustomStart(next);
                  if (next > effectiveEnd) setCustomEnd(next);
                  setCustomTouched(true);
                }}
              />
              <span className="token-usage-date-sep" aria-hidden="true">
                至
              </span>
              <input
                type="date"
                aria-label="结束日期"
                title="结束日期 (UTC)"
                className="token-usage-date-input"
                min={bounds.min}
                max={bounds.max}
                value={effectiveEnd}
                onChange={(event) => {
                  const value = event.target.value;
                  if (!value) return;
                  const next =
                    value < bounds.min ? bounds.min : value > bounds.max ? bounds.max : value;
                  setCustomEnd(next);
                  if (next < effectiveStart) setCustomStart(next);
                  setCustomTouched(true);
                }}
              />
            </div>
            <button
              type="button"
              className="token-range-step-btn"
              aria-label="下一区间"
              title="向后移动一个时间段"
              disabled={effectiveEnd >= bounds.max}
              onClick={() => {
                const shifted = shiftCustomRange(effectiveStart, effectiveEnd, 1, nowMs);
                setCustomStart(shifted.start);
                setCustomEnd(shifted.end);
                setCustomTouched(true);
              }}
            >
              <Icons.ChevronRight size={14} />
            </button>
            <span className="token-range-days-badge">共 {dayCount} 天</span>
          </div>
          <div className="token-usage-custom-presets">
            {customPresets.map((preset) => {
              const isMatch =
                effectiveStart === preset.start && effectiveEnd === preset.end;
              return (
                <button
                  key={preset.days}
                  type="button"
                  className="token-range-preset-chip"
                  aria-pressed={isMatch}
                  onClick={() => {
                    setCustomStart(preset.start);
                    setCustomEnd(preset.end);
                    setCustomTouched(true);
                  }}
                >
                  {preset.label}
                </button>
              );
            })}
            <span
              className="token-usage-range-hint"
              title="按 UTC 自然日统计，最多回溯 90 天"
            >
              UTC · 90 天内
            </span>
          </div>
        </div>
      ) : null}
      {range.note ? <p className="token-usage-range-note">{range.note}</p> : null}
      {!dailyAvailable ? (
        <p className="token-usage-range-note">逐日用量暂不可用，仅显示近 30 天汇总。</p>
      ) : null}
      {dailyAvailable && mode !== displayMode ? (
        <p className="token-usage-range-note">该范围暂不可用，已显示近 30 天汇总。</p>
      ) : null}
    </>
  );

  return (
    <section className="dashboard-details token-usage">
      <SectionHeader
        icon={<Icons.Activity size={16} />}
        title="Token 用量"
        subtitle={`当前工作区 · 全部模型 · ${range.label}`}
        trailing={
          <div
            className="token-range-segmented"
            role="radiogroup"
            aria-label="Token 用量统计范围"
          >
            {rangeOptions.map((option) => {
              const isActive = displayMode === option.value;
              return (
                <button
                  key={option.value}
                  ref={(node) => {
                    optionRefs.current[option.value] = node;
                  }}
                  type="button"
                  role="radio"
                  className="token-range-btn"
                  aria-checked={isActive}
                  disabled={option.disabled}
                  tabIndex={isActive ? 0 : -1}
                  title={option.title}
                  onClick={() => selectMode(option.value)}
                  onKeyDown={(event) => handleOptionKeyDown(event, option.value)}
                >
                  {option.icon}
                  <span>{option.label}</span>
                </button>
              );
            })}
          </div>
        }
      />
      <TokenData report={activeReport} token={token} nowMs={nowMs} rangeRow={rangeRow} />
    </section>
  );
}
