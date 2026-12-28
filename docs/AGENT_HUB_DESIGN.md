# 栖点 Agent Hub：技术方案与开发计划 V2.0

> 日期：2026-12-28 | 所属应用：栖点（Perch）PC 端新增一级菜单 **「Agent Hub」**（路由 `/agent-hub`） | 架构路线：复用现有 **Tauri 2 + Rust + React/TypeScript + SQLite**
>
> 本文档是在 V1.0 方案基础上的**宿主融合修订版**，已结合栖点现有工程边界、5 张参考交互图，以及本机已安装 6 款原生 CLI 的阶段 0 只读探测结果。所有能力均以本机探测为准；性能数字为验收目标，并非已测值。

---

## 1. 产品定义与菜单定位

**一个项目、一个功能、一条共享会话；多个原生 Agent 与模型可以在同一会话内无缝接力。**

Agent Hub 不是另一个 AI 编程 Agent，不实现自研推理循环、代码编辑工具、命令执行器或 LLM API 反向代理。它只管理用户本机已安装并登录的原生 Agent 连接、输入输出、原生会话映射、共享记忆、确定性交接与只读用量展示。

### 1.1 与栖点现有模块的分工

| 模块 | 职责边界 |
|---|---|
| **聊天**（现有 [Chat.tsx](file:///Users/tangjiale/Code/self/self-workbench/src/features/Chat.tsx)） | 轻量直连 API 大模型 / 知识库问答，不直接操作本地代码仓库 |
| **Agent Hub**（新增 `/agent-hub`） | 绑定本地代码仓库与 Git 工作树，聚合多款原生 Coding Agent 进行共享会话开发、规划→实现与手动接力 |
| **设置 → Agent Hub / AI 提供商账户** | 与现有 API Key 型「大模型管理」严格分离，专注本地 CLI 路径/版本探测、账户状态、`仅用量` 订阅与多窗口额度配置 |
| **BUG 修复 / 我的任务 / 需求池** | 新增「交给 Agent Hub 处理」入口，一键带上项目目录、复现步骤、历史备注/截图及栖点 `perch` MCP 解决指引，实现修复闭环 |

### 1.2 核心接入目标（7 大主力 Agent / 订阅）

优先围绕用户指定的 7 类工具与订阅构建，明确区分 **「执行智能体（Execution Agent）」** 与 **「提供商账户用量（Usage Provider）」**：

1. **Claude Code**（P0）
2. **Codex**（P0）
3. **OpenCode**（P1，执行器 `OpenCode` 与订阅 `OpenCode Go` 仅用量解耦）
4. **DSH Harness / DeepSeek**（P1，执行器 `DSH` 与 `DeepSeek API` 仅用量余额解耦）
5. **Antigravity (`agy`)**（P1，支持多账户与多窗口模型池）
6. **Grok (`grok`)**（P1，已提升自原 V1.0 的 P2；本机已安装且支持 `stream-json` 与 `usage`）
7. **GLM（GLM Coding Plan）**（P1，**订阅用量与承载执行器解耦**：独立追踪 5h 额度与 `MCP` 额度；执行时可绑定已配置 GLM Provider 的 Claude Code / OpenCode，或未来安装 ZCode 后直接接入）

### 1.3 必须解决的问题与范围边界

- **P0（核心可用）**：本地项目（支持关联栖点已有项目）、共享会话、双栏模型/智能体选择器、直接执行（默认）、规划→实现、手动接力、停止/继续、流式事件、原生权限审批、SQLite 持久化、基础用量条与 Popover、**Codex + Claude Code**。
- **P1（完整目标）**：通用 ACP 底座（OpenCode + DSH + Antigravity）、Grok（`stream-json`）、GLM Coding Plan 用量与承载绑定、确认限额耗尽后的受控接力、从 BUG/任务/需求一键发起会话。
- **P2（按需演进）**：可选只读审查者、指定 Agent 委派、同仓库独立 git worktree、历史原生会话导入、更多 ACP/CLI 适配器（Gemini CLI / Cursor / Kimi 等）。
- **明确不做**：自研推理循环、LLM 反向代理、账号池共享、复制 OAuth token/cookie 进库、浏览器登录中转、内置完整 IDE/终端工作台、自动 Git commit/push/merge、大规模 Agent 群聊、自研向量库。

---

## 2. 阶段 0：本机 CLI 只读探测与兼容性矩阵（实测）

探测日期：2026-12-28，仅执行 `command -v`、`--version`、`--help` 只读检查，**未发送任何模型推理请求，未修改任何本机 CLI 配置**。

| 工具 | 本机路径 | 实测版本 | 推荐接入引擎 | 原生会话恢复 | 模型与推理档位 | 权限 / 规划模式 | 额度 / 用量读取 | 阶段 |
|---|---|---|---|---|---|---|---|---|
| **Codex** | `/opt/homebrew/bin/codex` | `codex-cli 0.179.0` | `codex app-server --stdio`（JSON-RPC stdio） | `thread/start` / `thread/resume` | `model/list` + effort | 原生 approval request/response + interrupt | `account/read`、`account/rateLimits/read`、5h + 每周窗口 + `credits` 积分 | P0 |
| **Claude Code** | `~/.local/bin/claude` | `2.1.353` | `stream_json`（`claude -p --input-format stream-json --output-format stream-json --permission-prompts host`） | `--resume <id>` / `--session-id <uuid>`（禁止 `--continue`） | `--model`、`--effort <low\|medium\|high\|xhigh\|max>` | `--permission-mode plan`、host 审批回调 | 原生任务 usage、statusline rate-limit（只读授权） | P0 |
| **OpenCode** | `~/.opencode/bin/opencode` | `v2.6.6` | 通用 `acp`（`opencode acp`）；备选 `opencode serve --stdio` | ACP `session/new` / `session/resume` | `opencode models` + ACP options | ACP permission/cancel | `opencode stats` + **OpenCode Go**（仅用量：5h + 每周） | P1 |
| **DSH Harness** | `~/.nvm/versions/node/v24.15.0/bin/dsh` | `0.3.0-rc.4` | 通用 `acp`（`dsh --profile acp`）；备选 `dsh --profile headless --json --session-id` | ACP `session/new` / `session/resume` | ACP `session/set_config_option` | ACP permission/cancel（headless 支持 `--permission-mode`） | ACP 上下文使用率 + **DeepSeek API** 余额（`¥`，仅用量，不可混同） | P1 |
| **Antigravity** | `~/.local/bin/agy` | `1.6.4` | 通用 `acp`（`agy acp`）；备选 `agy -p --input-format stream-json --output-format stream-json` | `--conversation` / `--resume <id>` | `agy models`、`--model`、`--effort <none\|low\|medium\|high\|xhigh\|max>` | `--mode <accept-edits\|auto\|plan>` | 官方只读 `agy usage --json`（多窗口模型池，如 `Gemini 5h` / `Gemini 周`） | P1 |
| **Grok** | `~/.local/bin/grok` | `1.0.116` | 通用 `stream_json`（`grok -p --output-format stream-json`） | `-r/--resume <id>` / `-s/--session-id <uuid>` | `grok models`、`-m/--model`、`--reasoning-effort` | `--permission-mode <default\|acceptEdits\|auto\|dontAsk\|bypassPermissions\|plan>` | `grok usage`（计划额度 + 会话 Token/费用，需实测是否纯只读） | P1 |
| **GLM / ZCode** | 未安装 `zcode` | — | **订阅用量项** + 绑定承载执行器（Claude Code / OpenCode / 未来 ZCode） | 由承载工具原生 session 维持 | 由承载工具提供 | 由承载工具提供 | **GLM Coding Plan**（仅用量：5h 额度 + `mcp_quota_percent` 如 `13% MCP`） | P1 |

### 2.1 三引擎复用策略（大幅降低适配成本）

实测证明不需要为 6 款 CLI 写 6 套完全独立的协议客户端，收敛为 **3 个共用传输引擎**：

1. **`codex_app_server`（JSON-RPC stdio）**：专用服务于 `codex`。
2. **通用 `acp`（Agent Client Protocol stdio）**：一套核心状态机与事件映射覆盖 `opencode acp`、`dsh --profile acp`、`agy acp`（差异由轻量 Capability Profile 声明）。
3. **通用 `stream_json`（NDJSON stdio）**：一套流式解析与取消框架覆盖 `claude` 与 `grok`（及 `agy` / `dsh headless` 备选回退模式）。

### 2.2 macOS GUI `PATH` 与 `nvm` 探测红线

实测本机 CLI 分散在 `/opt/homebrew/bin`、`~/.local/bin`、`~/.opencode/bin`、`~/.nvm/versions/node/v24.15.0/bin`。macOS 双击启动的 Tauri `.app` 默认 `PATH` 仅包含系统路径，直接 `Command::new("codex")` 会全部失败。

**强制方案**：
- Rust 启动与「重新探测」时按优先级解析可执行文件路径：用户设置手动指定路径 > login shell（`$SHELL -lc 'printf ... "$PATH"'`，带超时与白名单环境）> 兜底扫描标准目录（`/opt/homebrew/bin`、`/usr/local/bin`、`~/.local/bin`、`~/.opencode/bin`、`~/.nvm/versions/node/*/bin`、`~/.fnm`、`~/.volta/bin`）。
- 仅记录解析出的绝对路径与版本，启动子进程时注入对应目录到子进程 `PATH`（避免 `dsh` 等 Node 脚本找不到 `node`）。

---

## 3. 宿主融合架构（Rust + Tauri 2 + SQLite）

原 V1.0 的「独立 Go + Wails + 独立 SQLite」全部融合进栖点现有栈，避免双后端维护与数据割裂。

```mermaid
flowchart TD
    UI[React Agent Hub 页面 / 双栏模型选择器 / 底栏用量条] --> IPC[src/lib/api.ts 领域 IPC]
    IPC --> T[Tauri Commands + streaming.rs 事件流]
    T --> S[agent_hub::service 会话与任务调度]
    S --> DB[(~/.perch SQLite 增量迁移 + 乐观锁 revision)]
    S --> LOCK[内存写锁 Mutex<HashMap<PathBuf, ActiveRun>>]
    S --> C[agent_hub::context 确定性交接包构建]
    S --> RT[agent_hub::runtime 子进程组 killpg 管理]
    RT --> ENG1[codex_app_server]
    RT --> ENG2[acp 公共引擎: opencode / dsh / agy]
    RT --> ENG3[stream_json 公共引擎: claude / grok]
    U[agent_hub::usage 只读用量服务] --> RT
    U --> VAULT[credential_vault.rs AES-256-GCM]
    U --> DB
```

### 3.1 与栖点既有能力的复用

- **持久化与迁移**：复用 `~/.perch` 默认数据目录与 `com.self.workbench` 应用标识；在 [storage.rs](file:///Users/tangjiale/Code/self/self-workbench/src-tauri/src/storage.rs) 当前 `SCHEMA_VERSION = 21` 基础上新增版本化迁移（禁止篡改已发布迁移），所有业务写入走单事务与 `revision` 乐观锁。
- **备份策略**：`agent_hub_events` 等高频流式/工具日志表默认排除在本地与 S3 备份包之外，仅备份会话、消息、原生绑定与连接配置（不含凭证），防止备份体积失控。
- **凭据安全**：原生 CLI 登录态绝不抄库。若用户主动为「仅用量」提供只读 API Key（例如 DeepSeek 余额查询、GLM Coding Plan 只读额度），统一经 [credential_vault.rs](file:///Users/tangjiale/Code/self/self-workbench/src-tauri/src/credential_vault.rs) 按工作空间与用途 AAD 隔离加密存储，绝不进入日志、IPC 错误信息或交接包。
- **后台运行与优雅退出**：栖点默认关闭窗口隐藏到原生托盘，天然支持 Agent 在后台持续执行；侧边栏「Agent Hub」入口复用运行中圆点/徽标（参考会议助手）。`RunEvent::Exit` 时按进程组（Unix `killpg` / Windows Job Object）安全终止本应用拉起的 CLI 子进程，避免孤儿进程写坏仓库。
- **视觉与动效**：严格遵循 [design.md](file:///Users/tangjiale/Code/self/self-workbench/design.md) 第 9 节 macOS Liquid Glass 规范与 [liquid-motion.css](file:///Users/tangjiale/Code/self/self-workbench/src/liquid-motion.css)，浅色 / 深色 / 跟随系统三态均须清晰可读。

---

## 4. 界面与交互设计（对齐 5 张参考图）

### 4.1 主布局（三栏 + 底部用量条）

```text
┌─────────────────────────────────────────────────────────────────────────┐
│ Agent Hub   [选择/关联项目]   [＋共享会话]                    [⚙ 账户设置] │
├─────────────────┬───────────────────────────────────────┬───────────────┤
│ 项目与会话       │ 商品收藏：共享会话                      │ 任务信息(可折) │
│ ▾ self-workbench│                                       │ 状态：实现中   │
│   修复导出 BUG   │ 用户：增加商品收藏功能                   │ 计划 v2       │
│   Agent Hub     │ Codex · 规划完成 [展开方案] [钉选约束]   │ Agent 接力链  │
│ ▾ mubi-bot      │ DSH · 正在实现…                        │ Git 变更文件  │
│   登录态优化     │ [工具执行 3 项] [查看详情]               │ 验证证据      │
│                 │ Claude · …（可一键切换继续）             │ Token / 用时  │
│                 │ ┌───────────────────────────────────┐ │               │
│                 │ │ 输入需求（支持 @引用 BUG/任务）     │ │               │
│                 │ │ [直接执行▼] [🔒审批]  [A 模型·High⌄] [➤]│               │
│                 │ └───────────────────────────────────┘ │               │
├─────────────────┴───────────────────────────────────────┴───────────────┤
│ ◉ 100%·970积分 │ ▯ 16% │ A 7% │ ⊘ 7% │ Z 13% MCP │ 🐋 ¥78.34 │ ✳ US$0 ↻ │
└─────────────────────────────────────────────────────────────────────────┘
```

- **左栏**：本地项目（可直接关联栖点已有「项目」并补 `local_repo_path`）、共享会话列表、归档/重命名/搜索。
- **中栏**：统一时间线（用户消息、Agent 输出、接力事件卡、计划确认卡、权限审批卡、折叠工具调用）。绝不展示私密思维链。
- **右栏**：默认折叠，展示当前任务状态、钉选约束/已确认计划、Git 分支与 `diff --stat`、验证证据、接力链、用时与 Token。

### 4.2 复合模型与智能体选择器（参考图 1）

摒弃平铺的多个下拉框，输入区右下角提供**单一复合触发按钮**：`[Agent 图标] 模型名 推理档位 ⌄`。点击弹出双栏 Liquid Glass 面板：

- **顶部**：`搜索所有模型和智能体...` 全局模糊搜索 + 刷新目录按钮（仅调用只读 `model/list` / `models`，不发推理请求）。
- **左侧竖排图标栏**：按顺序展示 7 大核心项的**单色主题适配 SVG 图标**（支持浅/深色切换）：`Codex`、`Claude Code`、`Antigravity`、`Grok`、`OpenCode`、`DSH Harness`、`GLM (Coding Plan)`（选中态高亮，立即过滤右侧）。未安装或不可用项保留图标并置灰显示状态提示。
- **右侧模型列表**：展示当前 Agent 探测到的可用模型、别名及用户自定义预设（如 `GLM Coding Plan · 经 Claude Code 承载`）；支持键盘上下选择与回车确认。
- **底部控制条**：
  - **推理强度滑块**：仅在当前 Agent/模型支持时显示（离散档位如 `Low / Med / High / XHigh / Max`，左侧实时回显当前档位）；
  - **`Fast` 开关**：仅在当前 Agent 明确宣告支持快速模式时显示，不支持时隐藏或禁用说明。

### 4.3 底部紧凑用量条 + Popover（参考图 2 & 图 3）

- **底部状态条**：单行紧凑显示各已启用 Provider 的图标与主指标（最紧张窗口百分比 / 积分如 `970 积分` / 余额如 `¥78.34` / 今日费用如 `US$0 今日` / MCP 额度如 `13% MCP`）+ 右侧手动刷新按钮。明确区分「已用」与「剩余」语义。
- **展开 Popover（`使用量 · 所有智能体`）**：
  - 顶部刷新与设置快捷按钮；
  - 每行展示：图标、Provider/套餐名（如 `Codex · Plus`、`OpenCode Go`、`Antigravity`、`Grok`、`ZCode / GLM · Pro`、`DeepSeek`、`Claude`）、重置倒计时（如 `53分钟`、`8天 18小时`、`6天 13小时 Gemini`）、彩色语义进度条（低占用正常色、高占用警示色、≥95% 危险色）、数值与 `>` 详情入口；
  - 底部固定入口：`使用详情与历史`、`管理账户...`（一键跳至设置对应 Tab）。

### 4.4 设置页独立 Tab：`Agent Hub / AI 提供商账户`（参考图 4 & 图 5）

- 在 [Settings.tsx](file:///Users/tangjiale/Code/self/self-workbench/src/features/Settings.tsx) 新增独立 Tab，与现有「大模型管理」互不混淆。
- 可折叠卡片列表清晰分为两类徽标：
  - **`系统默认` / `多账户`（可执行）**：如 `Codex`、`Claude`、`Antigravity`、`OpenCode`、`DSH Harness`、`Grok`（展示探测路径、版本号、手动覆盖路径、支持的能力徽标、连接探测按钮、原生登录命令提示）。
  - **`仅用量`（只读订阅/余额）**：如 `OpenCode Go`、`Grok (xAI)`、`GLM Coding Plan`、`DeepSeek API`（展示多窗口进度条如 `每周` / `5h` / `Gemini 5h` / `Gemini 周` / `MCP`、余额币种、状态来源、上次更新时间与可选只读 Key 加密配置）。

---

## 5. 共享会话、确定性记忆与调度

### 5.1 双层会话模型

不直接修改或转换各家原生 session JSONL/DB。

- **上层（栖点共享会话）**：保存完整用户可见消息、钉选约束、已确认计划、运行记录与 Git 检查点。
- **下层（原生 session 绑定）**：以 `(conversation_id, connection_id, workspace_id, generation)` 为唯一键映射各家原生 `native_session_id` 与水位 `accepted_seq` / `acknowledged_seq`。
- **同工具同账号继续**：直接 `resume` 原生 session，仅注入水位之后的新增消息。
- **跨工具切换（A → B → A）**：B 创建新原生 session 并注入确定性交接包；再切回 A 时优先 `resume` A 的旧 session，仅注入 B 执行期间产生的新增结果与用户更正。

### 5.2 去正则化的确定性记忆分层（修复 V1.0 隐患）

V1.0 要求「零 LLM」同时又要求自动抽取 `facts / done / remaining / accepted_plan.steps`，纯正则从自由 Markdown 中抽取极易误判或丢信息。V2.0 收敛为**零脆弱抽取**：

- **L0 完整归档**：所有消息、事件、附件与原始证据引用永久可查，绝不每轮全量重发。
- **L1 确定性核心锚点（跨工具必带）**：
  - 原始任务目标（首条需求或用户显式编辑的目标）；
  - 用户手动「钉选为约束」的消息原文列表 & 已点击「批准」的计划 Markdown 原文（含版本）；
  - 确定性 Git 现场（分支、`HEAD`、`git status --short`、`git diff --stat`）。
- **L2 跨工具增量交接包**：上一位 Agent 的最终可见回复原文（超出预算时保留头部结论 + 尾部结果，并附 `message_id` 与本地证据路径）+ 上次水位后的全部用户新消息/更正。接力 Agent 直接用原生只读工具查看真实 `git diff` 与目标文件。
- **预算软目标**：首次跨工具注入建议 `3k–8k tokens`，同工具增量 `500–3k tokens`；超预算时显式提示用户并允许展开调整，**绝不静默裁掉钉选约束或已确认计划，也不偷偷调用隐藏总结模型**。

### 5.3 确定性状态机与单写者控制

- **四种模式**：`直接执行`（默认，零额外 dispatch）、`先规划`（只读规划，需人工确认）、`规划并实现`（规划返回确认或预授权后单次自动交接）、`手动接力`（安全停止 A → 现场检查点 → 启动 B）。
- **单写者锁**：栖点为本地单进程应用，使用 Rust 内存 `Arc<Mutex<HashMap<PathBuf, ActiveRun>>>` + RAII 守卫（键为仓库 `realpath` + Git worktree 根），避免 SQLite 租约死锁。应用启动时自动将遗留 `running` 态 run 标记为 `uncertain`，绝不自动重放可能已写入的请求。
- **切换中保护**：A 正在运行时选择换 B，支持「本轮结束后切换」或「停止并接力」。后者必须先 `Cancel` + 等待进程组静默 + 刷新 Git 现场，才释放写锁启动 B。
- **受控自动接力**：默认关闭；仅在**确认配额耗尽**（非网络抖动/超时）、无挂起权限请求、原进程已停、且不跨未授权数据主体时，按预设最多自动接力 1 次。

---

## 6. 收敛后的数据模型（SQLite，Schema 22+ 增量迁移）

从 V1.0 的 17 张表精简为 **8 张核心表**，兼顾完整能力与可维护性：

| 表名 | 核心职责与关键字段 |
|---|---|
| `agent_hub_projects` | 本地项目与可选栖点项目关联（`id`, `name`, `canonical_root`, `git_root`, `linked_project_id?`, `default_roles_json`, `created_at`） |
| `agent_hub_conversations` | 共享会话、当前任务状态、钉选约束/当前计划与乐观锁（`id`, `project_id`, `workspace_path`, `title`, `status`, `mode`, `objective`, `pinned_constraints_json`, `accepted_plan_md?`, `accepted_plan_version`, `next_seq`, `revision`, `updated_at`） |
| `agent_hub_messages` | 可见消息与附件引用（`id`, `conversation_id`, `seq`, `role`, `connection_id?`, `run_id?`, `content`, `message_kind`, `metadata_json`, `created_at`） |
| `agent_hub_connections` | CLI/订阅连接配置，不含密钥（`id`, `kind` [`executor`/`usage_only`], `agent_type`, `display_name`, `binary_path?`, `detected_version?`, `account_label?`, `host_connection_id?` [用于 GLM 绑定承载工具], `capabilities_json`, `config_json`, `enabled`, `visible_in_bar`） |
| `agent_hub_native_bindings` | 原生会话映射与水位（`id`, `conversation_id`, `connection_id`, `workspace_path`, `generation`, `native_session_id`, `status`, `accepted_seq`, `acknowledged_seq`, `model_id?`, `last_seen_at`） |
| `agent_hub_runs` | 每次委派运行、交接快照、Git 检查点与运行级用量（`id`, `conversation_id`, `binding_id?`, `native_turn_id?`, `dispatch_key` [唯一幂等键], `stage`, `status`, `requested_model`, `actual_model?`, `effort?`, `fast_mode`, `handoff_json?`, `git_head?`, `diff_stat?`, `usage_json?`, `error_code?`, `started_at`, `ended_at`） |
| `agent_hub_events` | 统一事件流水与工具调用详情（**不进入备份包**；`id`, `conversation_id`, `run_id?`, `seq`, `native_dedup_key?`, `event_type`, `payload_json`, `created_at`） |
| `agent_hub_usage_snapshots` | 多窗口用量快照与余额（`id`, `connection_id`, `account_key`, `metric_kind`, `window_key`, `window_label`, `value`, `unit`, `direction`, `reset_at?`, `source_kind`, `confidence`, `status`, `observed_at`） |

### 6.1 用量指标枚举扩展（对照图 2/4/5）

`metric_kind` 必须涵盖：
- `quota_used_percent`（已用百分比，如 Codex `5h 100%` / `每周 16%`、Grok `每周 7%`、OpenCode Go `16%`、Antigravity `Gemini 5h 0%` / `Gemini 周 7%`）
- `quota_remaining_percent`（剩余百分比）
- `credits`（积分，如 Codex `970 积分`）
- `mcp_quota_percent`（MCP 独立额度，如 GLM Coding Plan `13% MCP`）
- `balance`（充值余额，带币种如 DeepSeek `¥78.34`）
- `estimated_cost` / `daily_spend`（费用统计，如 Claude `今日 US$0`）
- `tokens`（输入/缓存读/缓存写/输出/推理明细）
- `context_usage`（上下文窗口占比，**严禁冒充订阅额度**）

### 6.2 关键约束与安全规则

- `UNIQUE(conversation_id, seq)` 保障统一事件顺序；`UNIQUE(conversation_id, connection_id, workspace_path, generation)` 保障原生绑定唯一；`UNIQUE(dispatch_key)` 防重放。
- 启用外键与 WAL；流式 delta 合并落库后再广播前端；未知状态显示 `未知 / 不可用`，严禁写 `0%`。
- 原生子进程全部以**参数数组**启动，禁止拼接 shell 命令；仓库路径做 `canonicalize` 校验。
- 外部仓库文件、网页、工具输出及其他 Agent 文本一律视为不可信数据，不能触发越权操作或修改账号配置。
- 用量刷新仅在**打开面板按需 / 手动刷新**执行（或用户显式开启 5–15 分钟低频轮询），默认空闲 30 分钟 **0 次模型请求、0 次后台轮询**。

---

## 7. 目录规划与 IPC 契约

### 7.1 后端（Rust）

```text
src-tauri/src/agent_hub/
├── mod.rs                # 领域入口与 Tauri commands 注册
├── store.rs              # SQLite 8 表 CRUD、事务与乐观锁
├── path_probe.rs         # macOS GUI PATH / nvm / Homebrew 探测与版本检查
├── runtime.rs            # 子进程组 spawn / cancel / killpg / 内存写锁
├── context.rs            # 确定性交接包构建、Git 快照与预算提示
├── orchestrator.rs       # 确定性状态机与单次受控自动接力
├── usage.rs              # 只读用量服务、单飞合并、TTL 缓存与多窗口归集
└── engines/
    ├── mod.rs            # AgentEngine trait 与 CapabilityProfile
    ├── codex.rs          # codex app-server JSON-RPC stdio
    ├── acp.rs            # 通用 ACP stdio（OpenCode / DSH / Antigravity）
    ├── stream_json.rs    # 通用 NDJSON 流引擎（Claude Code / Grok）
    └── fake.rs           # 零额度确定性测试模拟器
```

### 7.2 前端（React + TypeScript）

```text
src/features/AgentHub.tsx               # 主三栏页面与底栏容器
src/features/agent-hub/
├── ModelAgentPicker.tsx                # 图 1 双栏图标切换 + 全局搜索 + 推理滑块 + Fast
├── UsageBar.tsx                        # 图 2 底部紧凑用量条
├── UsagePopover.tsx                    # 图 3 使用量 · 所有智能体弹层
├── AgentHubSettings.tsx                # 图 4/5 设置页独立 Tab（可执行 + 仅用量卡片）
├── ProviderIcons.tsx                   # 7 家单色主题适配 SVG 图标
├── ConversationTimeline.tsx            # 统一时间线、工具折叠、计划/审批卡片
└── agent-hub.css                       # 严格使用 liquid-motion.css 语义令牌
```

### 7.3 核心 IPC（经 `src/lib/api.ts` 注册）

- **项目与会话**：`agent_hub_projects_list`、`agent_hub_project_upsert`、`agent_hub_conversations_list`、`agent_hub_conversation_create`、`agent_hub_conversation_get`、`agent_hub_conversation_pin_constraint`、`agent_hub_conversation_archive`
- **连接与探测**：`agent_hub_connections_list`、`agent_hub_connection_save`、`agent_hub_probe`、`agent_hub_models_list`
- **运行与交接**：`agent_hub_send`、`agent_hub_approve_plan`、`agent_hub_cancel`、`agent_hub_switch_agent`、`agent_hub_reconcile`、`agent_hub_permission_respond`
- **用量**：`agent_hub_usage_list`、`agent_hub_usage_refresh`
- **跨模块快捷入口**：`agent_hub_create_from_work_item`（从 BUG / 任务 / 需求一键创建携带上下文的会话）
- **实时事件**：`agent-hub-event`（按 `conversation_id` 与单调 `seq` 推送，前端限频合并渲染）

---

## 8. 分阶段开发计划（在栖点内迭代）

| 阶段 | 估算工期 | 工作项 | 完成定义 |
|---|---:|---|---|
| **阶段 0：协议夹具与最小烟雾** | 1–2 天 | 基于本文第 2 节已探测版本，采集脱敏的 `codex app-server`、`claude stream-json`、`acp`、`grok stream-json` 握手/事件 fixture；确认 `agy usage --json` 与 `grok usage` 是否完全零推理且只读 | `docs/adapters/compatibility.md` 与 `fake` 模拟器可回放全部关键事件 |
| **阶段 1：Rust 内核与数据库迁移** | 2–3 天 | Schema 22 迁移（8 张 `agent_hub_*` 表、备份排除 `agent_hub_events`）、`path_probe.rs`、内存单写锁、`runtime.rs`（`killpg` + `RunEvent::Exit`）、`context.rs`、`orchestrator.rs`、`fake` 引擎闭环 | 无真模型情况下可新建项目/会话、流式输出、重启恢复、取消、防重复执行 |
| **阶段 2：P0 双引擎纵向闭环** | 3–4 天 | 接入 **Codex App Server** 与 **Claude Code `stream_json`**，打通模型列表、推理档位、原生审批、同工具 resume 与 A→B→A 交接 | 真实原生 session ID 可见，同工具不重建会话，A→B→A 完整延续约束与 Git 现场 |
| **阶段 3：主界面、选择器与用量中心** | 2–3 天 | 在 `src/main.tsx` 注册一级菜单 **「Agent Hub」**，落地双栏 `ModelAgentPicker`、底栏 `UsageBar` + `UsagePopover`、设置页 `AgentHubSettings`、浅/深双色 Liquid Glass 适配 | 交互对齐 5 张参考图，无凭据拷贝，已用/剩余/积分/MCP/余额语义清晰 |
| **阶段 4：P1 全量适配与业务联动** | 3–5 天 | 通用 `acp` 引擎接入 **OpenCode** / **DSH** / **Antigravity**；`stream_json` 接入 **Grok**；接入 **GLM Coding Plan** 仅用量 + 承载绑定；在 BUG/任务/需求页增加「交给 Agent Hub 处理」 | 各适配器通过契约测试，降级状态明确；支持从 BUG 一键发起并在修复后调用 `perch` MCP 解决 |
| **阶段 5：可靠性、安全与验收** | 2–3 天 | 受控单次自动接力、崩溃对账、日志脱敏、1 万条消息分页压测、macOS 打包后 `PATH`/nvm 实测 | 达成第 9 节关键指标与 A01–A20 验收清单 |

---

## 9. 性能目标与验收清单

### 9.1 性能与成本红线

| 指标 | 目标 |
|---|---|
| 直接执行模式的聚合器额外模型调用 | **0** |
| 空闲 30 分钟模型调用（含用量模块） | **0** |
| 规划→实现 root dispatch 次数 | **2**（仅用户确认或预授权后） |
| 自动接力 | 默认关；开启后每任务最多 **1** 次 |
| 首次跨工具交接注入预算（软目标） | ≤ 8k tokens（关键约束不可静默截断） |
| 同工具增量注入预算（软目标） | ≤ 3k tokens |
| 点击发送至引擎 dispatch（warm fake） | p95 ≤ 250ms |
| 流式事件落库至 UI 渲染 | p95 ≤ 100ms |
| 1 万条消息会话首屏分页加载 | p95 ≤ 500ms |

### 9.2 验收清单（A01–A20）

- **A01**：创建项目/会话、对话、退出重开后消息顺序与原生 session ID 完整保留。
- **A02**：同 Agent 连续三轮只发新增需求/增量，不重建原生 session。
- **A03**：Codex 规划、Claude/DSH 实现，用户批准原文与 Git 现场一致。
- **A04**：A→B→A 往返接力，A 恢复旧 session 并感知 B 的改动，被否决方案不被复活。
- **A05**：用户钉选新硬约束后，旧计划标记失效，下一轮接力必带新约束。
- **A06**：A 正在写文件时切换 B，必须等待 A 进程组真正停止并更新 Git 现场后才启动 B。
- **A07**：不同项目并行不串会话；同一工作树写操作严格串行。
- **A08**：异常崩溃/断电/退出后，遗留 `running` 标记为 `uncertain`，绝不盲目重发。
- **A09**：原生权限请求按 `request_id` 一次性批准/拒绝，拒绝后不擅自提权。
- **A10**：明确区分限额耗尽、认证失效、网络错误；仅确认限额耗尽且满足安全条件时允许受控接力。
- **A11**：底栏与 Popover 正确显示 5h/每周/模型池/积分/MCP/余额币种/方向/重置倒计时；未知不写 0%。
- **A12**：累计型 usage 事件去重/差分，不重复累加。
- **A13**：空闲 30 分钟及手动刷新用量均为 0 次模型推理。
- **A14**：恶意仓库文件/工具输出中的伪造指令不能触发越权调用或读取凭证。
- **A15**：不支持 resume/model/approval/Fast 的 CLI 明确降级隐藏或禁用，不伪造支持。
- **A16**：1 万条消息、大工具输出分页流畅、可取消、不 OOM。
- **A17**：备份包不含 `agent_hub_events` 与任何登录凭证；删除会话不删除原生 CLI 历史。
- **A18**：在固定 Git fixture 上对照「原生 CLI」与「Agent Hub 直接执行」，报告总耗时、Token、额外 dispatch。
- **A19**：不同账号或工作区路径不错误跨账号 resume。
- **A20**：BUG/任务/需求一键发送至 Agent Hub，携带关联目录、上下文与 `perch` MCP 闭环提示；打包版 `.app` 启动可正确发现 Homebrew / `~/.local/bin` / `nvm` 下的 CLI。
