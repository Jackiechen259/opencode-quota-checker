import { fireEvent, render, screen } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import { Dashboard } from "./Dashboard";
import type { TokenUsageDay, TokenUsageDto, UsageReport } from "../types/models";

const report: UsageReport = {
  plan_type: "",
  fetched_at: 1_778_800_000_000,
  windows: [
    {
      key: "rolling-5h",
      label: "5 小时",
      quota: 100,
      used: 78,
      remaining: 22,
      percent: 78,
      subscribe_time: 1_778_806_132_000,
      reset_time: 1_778_806_132_000,
      reset_in_secs: 6_132,
    },
    {
      key: "weekly",
      label: "近一周",
      quota: 100,
      used: 52,
      remaining: 48,
      percent: 52,
      subscribe_time: 1_778_800_000_000,
      reset_time: 1_778_800_000_000,
      reset_in_secs: 0,
    },
  ],
};

const noToken: TokenUsageDto = {
  report: null,
  daily: [],
  period: null,
  loading: false,
  error: null,
  lastSuccessMs: null,
};

const tokenReport: TokenUsageDto = {
  report: {
    range: "30d",
    requests: 7_885,
    input_tokens: 26_017_766,
    output_tokens: 6_469_246,
    cache_read_tokens: 1_039_989_421,
    cache_write_tokens: 0,
    total_tokens: 1_072_476_433,
    cost_microcents: 1_388_554_159,
    fetched_at: 1_778_800_000_000,
  },
  daily: [],
  period: null,
  loading: false,
  error: null,
  lastSuccessMs: 1_778_800_000_000,
};

const tokenNow = Date.UTC(2026, 4, 16, 12);
const tokenPeriod = {
  starts_at: Date.UTC(2026, 4, 1),
  resets_at: Date.UTC(2026, 5, 1),
  estimated: false,
};
const daily: TokenUsageDay[] = [
  {
    date: "2026-04-30",
    requests: 9,
    input_tokens: 900,
    output_tokens: 0,
    cache_read_tokens: 0,
    cache_write_tokens: 0,
    total_tokens: 900,
    cost_microcents: 9_000,
  },
  {
    date: "2026-05-02",
    requests: 3,
    input_tokens: 60,
    output_tokens: 10,
    cache_read_tokens: 10,
    cache_write_tokens: 5,
    total_tokens: 85,
    cost_microcents: 500,
  },
  {
    date: "2026-05-10",
    requests: 2,
    input_tokens: 40,
    output_tokens: 10,
    cache_read_tokens: 10,
    cache_write_tokens: 5,
    total_tokens: 65,
    cost_microcents: 500,
  },
];

const rangedToken: TokenUsageDto = {
  report: {
    range: "30d",
    requests: 99,
    input_tokens: 900,
    output_tokens: 0,
    cache_read_tokens: 0,
    cache_write_tokens: 0,
    total_tokens: 900,
    cost_microcents: 9_000,
    fetched_at: tokenNow,
  },
  daily,
  period: tokenPeriod,
  loading: false,
  error: null,
  lastSuccessMs: tokenNow,
};

describe("Dashboard", () => {
  it("renders the overview hero and every quota window", () => {
    render(
      <Dashboard
        report={report}
        loading={false}
        error={null}
        token={noToken}
        nowMs={1_778_800_000_000}
        onRefresh={() => {}}
      />,
    );
    expect(screen.getByText("最高负载")).toBeInTheDocument();
    expect(screen.getByText("78%")).toBeInTheDocument();
    expect(screen.getAllByText("5 小时").length).toBeGreaterThan(0);
    expect(screen.getByText("近一周")).toBeInTheDocument();
    expect(screen.getByText("共 2 个窗口")).toBeInTheDocument();
  });

  it("renders the workspace token card with totals, requests and cost", () => {
    render(
      <Dashboard
        report={report}
        loading={false}
        error={null}
        token={tokenReport}
        nowMs={1_778_800_000_000}
        onRefresh={() => {}}
      />,
    );
    expect(screen.getByText("Token 用量")).toBeInTheDocument();
    expect(screen.getByText("10.72亿")).toBeInTheDocument();
    expect(screen.getByText("2601.78万")).toBeInTheDocument();
    expect(screen.getByText("请求 7,885")).toBeInTheDocument();
    expect(screen.getByText(/折算费用 \$13\.89/)).toBeInTheDocument();
    expect(screen.getByText(/全部模型/)).toBeInTheDocument();
  });

  it("shows a loading skeleton before the first token report", () => {
    render(
      <Dashboard
        report={report}
        loading={false}
        error={null}
        token={{
          report: null,
          daily: [],
          period: null,
          loading: true,
          error: null,
          lastSuccessMs: null,
        }}
        nowMs={0}
        onRefresh={() => {}}
      />,
    );
    expect(screen.getByLabelText("正在加载 Token 用量")).toBeInTheDocument();
  });

  it("shows an actionable permission hint when token usage is forbidden", () => {
    render(
      <Dashboard
        report={report}
        loading={false}
        error={null}
        token={{
          report: null,
          daily: [],
          period: null,
          loading: false,
          lastSuccessMs: null,
          error: {
            code: "usage_permission_denied",
            user: "无法读取工作区 Token 用量：API Key 需要 Usage › Read 权限。",
            detail: "403",
          },
        }}
        nowMs={0}
        onRefresh={() => {}}
      />,
    );
    expect(screen.getByText(/暂时无法读取 Token 用量/)).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "打开 Console" })).toBeInTheDocument();
  });

  it("keeps the last token report when a refresh fails", () => {
    render(
      <Dashboard
        report={report}
        loading={false}
        error={null}
        token={{
          ...tokenReport,
          error: {
            code: "rate_limited",
            user: "请求过于频繁，请稍后重试。",
            detail: "429",
          },
        }}
        nowMs={1_778_800_000_000}
        onRefresh={() => {}}
      />,
    );
    expect(screen.getByText("10.72亿")).toBeInTheDocument();
    expect(screen.getByText(/Token 用量更新失败/)).toBeInTheDocument();
  });

  it("shows the loading skeleton while fetching", () => {
    render(
      <Dashboard
        report={null}
        loading
        error={null}
        token={noToken}
        nowMs={0}
        onRefresh={() => {}}
      />,
    );
    expect(screen.getByText("正在安全地加载用量数据…")).toBeInTheDocument();
  });

  it("shows the empty state before the first report", () => {
    render(
      <Dashboard
        report={null}
        loading={false}
        error={null}
        token={noToken}
        nowMs={0}
        onRefresh={() => {}}
      />,
    );
    expect(screen.getByText("还没有配额数据")).toBeInTheDocument();
  });

  it("shows the error notice without losing the previous report", () => {
    render(
      <Dashboard
        report={report}
        loading={false}
        error={{ code: "rate_limited", user: "请求过于频繁，请稍后重试。", detail: "429" }}
        token={noToken}
        nowMs={1_778_800_000_000}
        onRefresh={() => {}}
      />,
    );
    expect(screen.getByText(/暂时无法更新配额数据/)).toBeInTheDocument();
    expect(screen.getByText("最高负载")).toBeInTheDocument();
  });

  it("refresh button triggers the callback", () => {
    const onRefresh = vi.fn();
    render(
      <Dashboard
        report={null}
        loading={false}
        error={null}
        token={noToken}
        nowMs={0}
        onRefresh={onRefresh}
      />,
    );
    screen.getByRole("button", { name: "立即刷新" }).click();
    expect(onRefresh).toHaveBeenCalledTimes(1);
  });

  it("switches the token card to the current subscription period", () => {
    render(
      <Dashboard
        report={report}
        loading={false}
        error={null}
        token={rangedToken}
        nowMs={tokenNow}
        onRefresh={() => {}}
      />,
    );

    fireEvent.click(screen.getByRole("radio", { name: "本期订阅" }));

    expect(screen.getByTitle("150 个 Token")).toBeInTheDocument();
    expect(screen.getByText("请求 5")).toBeInTheDocument();
    expect(screen.getByText(/5 月 1 日/)).toBeInTheDocument();
  });

  it("switches to today and 7-day presets directly", () => {
    const todayEntry: TokenUsageDay = {
      date: "2026-05-16",
      requests: 4,
      input_tokens: 100,
      output_tokens: 20,
      cache_read_tokens: 0,
      cache_write_tokens: 0,
      total_tokens: 120,
      cost_microcents: 400,
    };
    render(
      <Dashboard
        report={report}
        loading={false}
        error={null}
        token={{ ...rangedToken, daily: [...daily, todayEntry] }}
        nowMs={tokenNow}
        onRefresh={() => {}}
      />,
    );

    fireEvent.click(screen.getByRole("radio", { name: "今天" }));
    expect(screen.getByTitle("120 个 Token")).toBeInTheDocument();
    expect(screen.getByText("请求 4")).toBeInTheDocument();
    expect(screen.getByText(/今天 · 5 月 16 日/)).toBeInTheDocument();

    fireEvent.click(screen.getByRole("radio", { name: "近 7 天" }));
    expect(screen.getByTitle("185 个 Token")).toBeInTheDocument();
    expect(screen.getByText("请求 6")).toBeInTheDocument();
    expect(screen.getByText(/近 7 天 · 5 月 10 日 – 今天/)).toBeInTheDocument();
  });

  it("supports keyboard navigation across enabled range options", () => {
    render(
      <Dashboard
        report={report}
        loading={false}
        error={null}
        token={{ ...rangedToken, period: null }}
        nowMs={tokenNow}
        onRefresh={() => {}}
      />,
    );

    const radio30d = screen.getByRole("radio", { name: "近 30 天" });
    const radioCustom = screen.getByRole("radio", { name: "自定义" });
    const radioToday = screen.getByRole("radio", { name: "今天" });
    const radio7d = screen.getByRole("radio", { name: "近 7 天" });

    radio30d.focus();
    // Period is disabled, so ArrowRight skips it and lands on Custom.
    fireEvent.keyDown(radio30d, { key: "ArrowRight" });
    expect(radioCustom).toHaveAttribute("aria-checked", "true");
    expect(radioCustom).toHaveFocus();

    fireEvent.keyDown(radioCustom, { key: "Home" });
    expect(radioToday).toHaveAttribute("aria-checked", "true");
    expect(radioToday).toHaveFocus();

    fireEvent.keyDown(radioToday, { key: "End" });
    expect(radioCustom).toHaveAttribute("aria-checked", "true");

    fireEvent.keyDown(radioCustom, { key: "ArrowLeft" });
    expect(radio30d).toHaveAttribute("aria-checked", "true");

    fireEvent.keyDown(radio30d, { key: "ArrowLeft" });
    expect(radio7d).toHaveAttribute("aria-checked", "true");
  });

  it("supports a custom date range", () => {
    render(
      <Dashboard
        report={report}
        loading={false}
        error={null}
        token={rangedToken}
        nowMs={tokenNow}
        onRefresh={() => {}}
      />,
    );

    fireEvent.click(screen.getByRole("radio", { name: "自定义" }));
    fireEvent.change(screen.getByLabelText("开始日期"), {
      target: { value: "2026-05-10" },
    });
    fireEvent.change(screen.getByLabelText("结束日期"), {
      target: { value: "2026-05-10" },
    });

    expect(screen.getByTitle("65 个 Token")).toBeInTheDocument();
    expect(screen.getByText("请求 2")).toBeInTheDocument();
    expect(screen.getByText("共 1 天")).toBeInTheDocument();
  });

  it("supports quick preset chips, window shifting, and safer date edits in custom mode", () => {
    render(
      <Dashboard
        report={report}
        loading={false}
        error={null}
        token={rangedToken}
        nowMs={tokenNow}
        onRefresh={() => {}}
      />,
    );

    // First switch from 近 7 天 seeds custom range to 7 days.
    fireEvent.click(screen.getByRole("radio", { name: "近 7 天" }));
    fireEvent.click(screen.getByRole("radio", { name: "自定义" }));
    expect(screen.getByLabelText("开始日期")).toHaveValue("2026-05-10");
    expect(screen.getByLabelText("结束日期")).toHaveValue("2026-05-16");
    expect(screen.getByText("共 7 天")).toBeInTheDocument();

    // Shift back one 7-day window -> 2026-05-03 .. 2026-05-09, then forward back to today.
    const prevBtn = screen.getByRole("button", { name: "上一区间" });
    const nextBtn = screen.getByRole("button", { name: "下一区间" });
    expect(nextBtn).toBeDisabled();

    fireEvent.click(prevBtn);
    expect(screen.getByLabelText("开始日期")).toHaveValue("2026-05-03");
    expect(screen.getByLabelText("结束日期")).toHaveValue("2026-05-09");
    expect(nextBtn).toBeEnabled();

    fireEvent.click(nextBtn);
    expect(screen.getByLabelText("开始日期")).toHaveValue("2026-05-10");
    expect(screen.getByLabelText("结束日期")).toHaveValue("2026-05-16");

    // Quick preset chips update dates and active state.
    const chip14 = screen.getByRole("button", { name: "近 14 天" });
    fireEvent.click(chip14);
    expect(chip14).toHaveAttribute("aria-pressed", "true");
    expect(screen.getByText("共 14 天")).toBeInTheDocument();
    expect(screen.getByLabelText("开始日期")).toHaveValue("2026-05-03");

    // Clearing the date input does not snap to bounds.min.
    fireEvent.change(screen.getByLabelText("开始日期"), { target: { value: "" } });
    expect(screen.getByLabelText("开始日期")).toHaveValue("2026-05-03");

    // Selecting start > end auto-adjusts end; end < start auto-adjusts start.
    fireEvent.change(screen.getByLabelText("结束日期"), {
      target: { value: "2026-05-01" },
    });
    expect(screen.getByLabelText("开始日期")).toHaveValue("2026-05-01");
    expect(screen.getByLabelText("结束日期")).toHaveValue("2026-05-01");

    fireEvent.change(screen.getByLabelText("开始日期"), {
      target: { value: "2026-05-05" },
    });
    expect(screen.getByLabelText("开始日期")).toHaveValue("2026-05-05");
    expect(screen.getByLabelText("结束日期")).toHaveValue("2026-05-05");

    // Switching away and back preserves user-edited custom dates.
    fireEvent.click(screen.getByRole("radio", { name: "近 30 天" }));
    fireEvent.click(screen.getByRole("radio", { name: "自定义" }));
    expect(screen.getByLabelText("开始日期")).toHaveValue("2026-05-05");
    expect(screen.getByLabelText("结束日期")).toHaveValue("2026-05-05");

    // 90-day preset disables previous-window button at export min bound.
    fireEvent.click(screen.getByRole("button", { name: "近 90 天" }));
    expect(screen.getByText("共 90 天")).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "上一区间" })).toBeDisabled();
  });

  it("disables daily ranges when the export has never succeeded", () => {
    render(
      <Dashboard
        report={report}
        loading={false}
        error={null}
        token={{
          ...rangedToken,
          lastSuccessMs: null,
        }}
        nowMs={tokenNow}
        onRefresh={() => {}}
      />,
    );

    expect(screen.getByRole("radio", { name: "今天" })).toBeDisabled();
    expect(screen.getByRole("radio", { name: "近 7 天" })).toBeDisabled();
    expect(screen.getByRole("radio", { name: "近 30 天" })).toBeEnabled();
    expect(screen.getByRole("radio", { name: "本期订阅" })).toBeDisabled();
    expect(screen.getByRole("radio", { name: "自定义" })).toBeDisabled();
    expect(screen.getByText(/逐日用量暂不可用/)).toBeInTheDocument();
  });

  it("estimates the period from the monthly quota window", () => {
    const monthly = {
      key: "monthly",
      label: "近一月",
      quota: 100,
      used: 10,
      remaining: 90,
      percent: 10,
      subscribe_time: Date.UTC(2026, 5, 1),
      reset_time: Date.UTC(2026, 5, 1),
      reset_in_secs: 0,
    };
    render(
      <Dashboard
        report={{ ...report, windows: [...report.windows, monthly] }}
        loading={false}
        error={null}
        token={{ ...rangedToken, period: null }}
        nowMs={tokenNow}
        onRefresh={() => {}}
      />,
    );

    fireEvent.click(screen.getByRole("radio", { name: "本期订阅" }));

    expect(screen.getByText(/约本期订阅/)).toBeInTheDocument();
    expect(screen.getByTitle("150 个 Token")).toBeInTheDocument();
  });

  it("shows zero for a successful empty export", () => {
    render(
      <Dashboard
        report={report}
        loading={false}
        error={null}
        token={{
          ...rangedToken,
          report: { ...rangedToken.report!, total_tokens: 0, requests: 0 },
          daily: [],
          lastSuccessMs: tokenNow,
        }}
        nowMs={tokenNow}
        onRefresh={() => {}}
      />,
    );

    fireEvent.click(screen.getByRole("radio", { name: "本期订阅" }));

    expect(screen.getByTitle("0 个 Token")).toBeInTheDocument();
  });

  it("keeps the range selector usable after a refresh failure", () => {
    render(
      <Dashboard
        report={report}
        loading={false}
        error={null}
        token={{
          ...rangedToken,
          error: { code: "rate_limited", user: "请求过于频繁，请稍后重试。", detail: "429" },
        }}
        nowMs={tokenNow}
        onRefresh={() => {}}
      />,
    );

    expect(screen.getByRole("radio", { name: "本期订阅" })).toBeEnabled();
    expect(screen.getByText(/Token 用量更新失败/)).toBeInTheDocument();
  });
});
