// Workspace token usage card: totals, token buckets, requests, and the
// Console-estimated cost for the default 30-day export, the current
// subscription period, or a custom UTC date range.
//
// The data is best-effort: a token-usage failure never affects the quota
// cards. The card therefore owns its own loading/error presentation and keeps
// the last successful report visible when a refresh fails.

import { useState, type ReactNode } from "react";
import { api } from "../services/tauri";
import { compact, number, relative, usdFromMicrocents } from "../lib/format";
import {
  addUtcDays,
  customBounds,
  resolveEffectivePeriod,
  resolveTokenRange,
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
    (mode === "period" && !periodAvailable) || (mode === "custom" && !dailyAvailable)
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

  const bounds = customBounds(nowMs);
  const rangeRow = (
    <>
      {displayMode === "custom" ? (
        <div className="token-usage-range-row">
          <label>
            开始日期
            <input
              type="date"
              className="text-input token-usage-date-input"
              min={bounds.min}
              max={customEnd}
              value={customStart}
              onChange={(event) => {
                const value = event.target.value;
                const next =
                  value < bounds.min ? bounds.min : value > bounds.max ? bounds.max : value;
                setCustomStart(next);
                if (next > customEnd) setCustomEnd(next);
              }}
            />
          </label>
          <span>至</span>
          <label>
            结束日期
            <input
              type="date"
              className="text-input token-usage-date-input"
              min={customStart}
              max={bounds.max}
              value={customEnd}
              onChange={(event) => {
                const value = event.target.value;
                const next =
                  value < bounds.min ? bounds.min : value > bounds.max ? bounds.max : value;
                setCustomEnd(next);
                if (next < customStart) setCustomStart(next);
              }}
            />
          </label>
          <span className="token-usage-range-hint">UTC 日期 · 最多 90 天</span>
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
          <select
            className="text-input token-usage-range-select"
            aria-label="Token 用量统计范围"
            value={displayMode}
            onChange={(event) => setMode(event.target.value as TokenRangeMode)}
          >
            <option value="30d">近 30 天</option>
            <option value="period" disabled={!periodAvailable}>
              本期订阅
            </option>
            <option value="custom" disabled={!dailyAvailable}>
              自定义
            </option>
          </select>
        }
      />
      <TokenData report={activeReport} token={token} nowMs={nowMs} rangeRow={rangeRow} />
    </section>
  );
}
