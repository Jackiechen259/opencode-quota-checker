# OpenCode Console Token 用量接口

应用通过 OpenCode Console 的 Usage export 接口读取**当前工作区的逐日 Token 用量**，用于仪表盘上的
“Token 用量”卡片。它与 [Go 用量接口](usage-api.md)是两个独立的数据源：Go 接口只给配额百分比，
Token 接口给输入/输出/缓存 token、请求数和折算费用。

> 这是 Console 文档化的 Usage export 接口，不再是网页内部的 `usage/summary` 汇总。
> 接口按 UTC 自然日返回 CSV，应用自行按天聚合并计算各统计范围。解析层 fail-closed：
> 缺列、非法日期或数值、非 CSV 一律报错，绝不把无法识别的响应当成零用量；只有“仅表头”
> 的空导出是合法的零用量。旧 `/console/api/usage/summary?range=30d` 不再由应用使用。

## 请求

```
GET https://opencode.ai/console/api/v2/usage/export?range=90d
Authorization: Bearer <Console API Key>
Accept: text/csv
User-Agent: opencode-quota-checker/<version>
```

- **API Key**：与 Go 配额使用同一枚 `oc_sk_...` personal API key；它已绑定创建时选择的工作区，
  因此**不发送** `x-opencode-org-id`（Go 接口的可选头）或 `x-org-id`。
- **权限**：Key 需要 **Usage › Read**，并且账号要能查看**整个工作区**的用量；Console 文档说明
  成员（member）自己的 Key 可能被拒绝。缺少权限时返回 403；应用提示“无法读取工作区用量：
  API Key 需要 Usage › Read 权限，或当前账号无权查看工作区用量”，并提供打开 Console 的按钮。
  Token 权限失败不影响 Go 配额卡片。
- **range**：只接受 `7d` / `30d` / `90d`。应用固定请求 `90d`（含今天在内的 90 个 UTC 自然日），
  所有统计范围都在本地过滤，因此切换范围不会触发新的网络请求；其它取值返回 400。

## 成功响应

`Content-Type: text/csv`。一行对应一个 `(day, user, provider, model)`，同一天会有多行：

```csv
day,user_type,user_id,user_name,provider,model,requests,input_tokens,output_tokens,cache_read_tokens,cache_write_5m_tokens,cache_write_1h_tokens,cost_micro_cents,cost_usd
2026-11-26,service_account,svcacct_1,CI Pipeline,opencode,claude-sonnet-5-5,10,100,20,30,4,6,1000,0.00001
2026-11-26,member,user_1,"Ada, Lovelace",opencode,claude-haiku-5-5,5,50,10,15,2,3,500,0.000005
2026-11-25,member,user_1,Ada,opencode,claude-sonnet-5-5,2,20,4,6,1,1,200,0.000002
```

| 列 | 含义 |
| --- | --- |
| `day` | UTC 自然日，`YYYY-MM-DD` |
| `user_type` / `user_id` / `user_name` | 用量归属的成员或服务账号；只用于分组，应用忽略 |
| `provider` / `model` | 提供方与模型名；只用于分组，应用忽略 |
| `requests` | 当天该分组的请求数 |
| `input_tokens` | 未命中缓存的输入 token |
| `output_tokens` | 输出 token |
| `cache_read_tokens` | 缓存读取 token |
| `cache_write_5m_tokens` / `cache_write_1h_tokens` | 5 分钟 / 1 小时缓存写入 token |
| `cost_micro_cents` | 按模型牌价折算的费用，单位 microcents（`1 USD = 100,000,000`） |
| `cost_usd` | 同一费用的十进制美元展示值；应用忽略，避免浮点误差 |

解析规则：

- 按**列名**定位，列顺序可以变化，多余列忽略；兼容 UTF-8 BOM、CRLF 与带引号的逗号。
- 解析器读取的七个数值列（`requests`、`input_tokens`、`output_tokens`、`cache_read_tokens`、`cache_write_5m_tokens`、`cache_write_1h_tokens`、`cost_micro_cents`）按十进制整数解析：空值、负数、小数或溢出都报 `Parse` 错误。
- 被忽略的列（`user_type`、`user_id`、`user_name`、`provider`、`model`、`cost_usd`）是可选的，应用既不要求也不校验其内容；`cost_usd` 是十进制美元展示值，不参与计算。
- 应用**按 `day`（UTC）求和**，跨成员、服务账号、Provider 和模型聚合成一行 `TokenUsageDay`。
- 只有表头、没有数据行是合法的空导出：得到空序列，30 天汇总为 0，而不是错误。

## 归一化

| 应用字段（`TokenUsageDay`） | 来源 |
| --- | --- |
| `date` | `day`（`YYYY-MM-DD`，UTC） |
| `requests` | `requests` 按天求和 |
| `input_tokens` | `input_tokens` 按天求和 |
| `output_tokens` | `output_tokens` 按天求和 |
| `cache_read_tokens` | `cache_read_tokens` 按天求和 |
| `cache_write_tokens` | `cache_write_5m_tokens + cache_write_1h_tokens` 按天求和 |
| `total_tokens` | 上述四个 token 桶之和（与 Console 的 `totalTokens` 一致） |
| `cost_microcents` | `cost_micro_cents` 按天求和 |

**费用换算**：`1 USD = 100,000,000 microcents`，即 `dollars = cost_microcents / 1e8`。
前端只做显示换算，不修改原始整数。`cost_micro_cents` 是按模型牌价估算的折算值，不是实际扣费；
Go 订阅内用量不产生额外账单。

## 统计口径

- **工作区级**：导出覆盖 API Key 所属工作区的全部成员与服务账号，不是单机、单 Key 或单会话；
  导出没有 `includeLegacyKeys` 参数。
- **只有模型 token 用量**：不含 Web 搜索等附加服务。Token 桶与旧 `usage/summary` 一致，
  但费用可能略低，因为旧接口包含附加服务费用。
- **按 UTC 自然日**：所有日期与范围都是 UTC 闭区间；导出最多覆盖今天在内的 90 天。
- **费用是折算值**：按模型牌价估算，不是实际扣费。

## 统计范围（应用行为）

每次成功刷新时，后端会：

- 请求 90 天导出并解析成 `daily` 逐日序列（按日期升序）；
- 用 `today − 29 天` 到 `today`（UTC）生成近 30 天汇总 `report`，`range = "30d"`；
- 尝试从 `/console/api/go/status` 读取 Go 订阅周期，写入 `period`。

DTO 同时下发 `report`、`daily` 与 `period`，前端在本地切换范围并重新求和：

| 选项 | 范围 | 来源与规则 |
| --- | --- | --- |
| `今天` | `today`（UTC 当日） | 由前端从 `daily` 汇总当日记录 |
| `近 7 天` | `today − 6` 至 `today`（UTC，闭区间） | 由前端从 `daily` 汇总最近 7 天记录 |
| `近 30 天`（默认） | `today − 29` 至 `today`（UTC，闭区间） | 直接使用后端从 90 天导出生成的最近 30 天 `report`，不额外请求 |
| `本期订阅` | Go 计费周期起点至 `today` | 起点取 `/console/api/go/status` 的 `access.starts_at`；Go 状态不可用或缺少 `access` / `month` 时，前端用**月度配额窗口**估算：`starts_at = monthly.reset_time − 30 天`、`resets_at = monthly.reset_time`、`estimated = true`，副标题标“约本期订阅” |
| `自定义` | 用户选择的 UTC 闭区间 | 可选范围是 `today − 89` 至 `today`；支持一键选择 `近 14 天` / `近 60 天` / `近 90 天` 及按当前区间宽度前后翻页；超出边界的值夹到边界；开始日期晚于结束日期时自动联动调整另一端 |

- 本期起点早于 90 天导出窗口时，起点夹到最早导出日（`today − 89`），卡片提示
  “本期起点早于 90 天导出窗口，仅统计最近 90 天。”
- 精确周期与月度配额窗口都不可用时，“本期订阅”选项禁用；`lastSuccessMs` 为空
  （首次加载或刚切换 Key）时，“今天”、“近 7 天”、“本期订阅”和“自定义”都禁用，只显示近 30 天汇总。
- 范围选择只影响 Token 卡，不会持久化，重启后回到“近 30 天”；Go 页 Models 卡仍使用后端
  生成的 30 天 `report` 作为回退。

## 错误语义

Token 刷新成功与否只由**导出请求**决定：Go 状态只是“本期订阅”的辅助信息，它失败不会写入
Token 卡错误，也不会让本次刷新失败。

| 状态码 / 情况 | 应用映射 | 用户可见文案 |
| --- | --- | --- |
| `401` | `AuthenticationFailed` | API Key 无效或已被撤销，请在 OpenCode Console 重新创建 |
| `403` | `UsagePermissionDenied` | 无法读取工作区用量：API Key 需要 Usage › Read 权限，或当前账号无权查看工作区用量 |
| `429` | `RateLimited` | 请求过于频繁，请稍后重试 |
| `400`（`range` 非法或 Cloudflare 拦截） | `Http` | 服务请求失败（HTTP 400） |
| `503`（逐日汇总尚未就绪） | `Http` | 服务请求失败（HTTP 503） |
| 其它 4xx/5xx | `Http` | 服务请求失败（HTTP nnn） |
| 缺列 / 非法日期 / 空值 / 负数 / 小数 / 溢出 | `Parse` | Token 用量接口返回了无法识别的数据 |
| 网络失败 / 超时 | `Request` | 网络请求失败，请检查网络连接 / 请求超时，请稍后重试 |

`Http` 错误的详情字段保留响应体前 500 字符（超出部分截断）；错误信息不包含 API Key。

导出失败时**保留上一次成功的数据**：`report`、`daily`、`period` 与 `lastSuccessMs` 都不变，
只在卡片上追加警告，范围切换仍然可用。解析失败不会显示为 0。切换或清除凭据会递增
generation，旧 Key 的在飞响应直接丢弃，不会覆盖新 Key 的数据。

## 刷新与节流

- Token 请求在独立任务中执行，不阻塞配额请求；失败只更新 Token 状态，不影响 Go 配额、告警、
  托盘或悬浮窗。
- 后台监控：Token 请求最多**每 5 分钟**一次（按“尝试”计时，失败后也不会每个配额周期重试）；
  Go 配额仍按用户配置的 30–3600 秒轮询。没有额外的后台轮询。
- 手动刷新、保存/测试凭据会强制请求一次；若已有 Token 请求在飞则跳过。
- 切换 `今天 / 近 7 天 / 近 30 天 / 本期订阅 / 自定义` 只使用已有的 `report` / `daily`，不发起网络请求：`近 30 天` 直接显示后端生成的 `report`，其余范围由前端从 `daily` 汇总。

## 失效排查

```bash
curl -sS -i "https://opencode.ai/console/api/v2/usage/export?range=90d" \
  -H "Authorization: Bearer $OPENCODE_API_KEY" \
  -H "Accept: text/csv" \
  -H "User-Agent: opencode-quota-checker/0.0.0"
```

1. `401` → 重新创建 Key；`403` → 在 Console 的 Key 权限中勾选 **Usage › Read**，并确认账号
   能查看整个工作区。
2. `400` → 两种可能：`range` 只能是 `7d` / `30d` / `90d`（应用固定使用 `90d`）；或连续快速请求被 Cloudflare 以 HTML 拦截，稍后重试，不要把轮询调得更快。
3. `503` → Console 的逐日汇总尚未就绪，稍后重试；应用会保留上次成功的数据。
4. `200` 但应用报“无法识别数据” → CSV 表头可能变化，用上面的命令对照列名表更新
   `crates/opencode-core/src/token_usage.rs` 与
   `tests/fixtures/opencode-console/usage-export.csv`。
