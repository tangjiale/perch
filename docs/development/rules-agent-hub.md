# Agent Hub 原生能力与转发规则

修改 `src-tauri/src/agent_hub/**`、`src/features/AgentHub.tsx`、`src/features/agent-hub/**` 前必须阅读并遵守本规则。

## 1. 纯转发与原生能力保留（所有 Agent 强制适用）
- **核心定位**：栖点 Agent Hub 对 Codex、Claude Code、Antigravity、OpenCode、DSH Harness、Grok、Kimi Code、MiniMax、Pi 及后续新增的任何 Agent 仅做会话聚合与协议转发，**必须完整保留对应 Agent 自身的原生体验与全部能力**。
- **严禁屏蔽原生扩展**：对应 Agent 已安装/配置的 **Skills、MCP Servers、Plugins 与 Hooks** 必须均可正常发现与自动调用。严禁向原生 CLI 传入会禁用或覆盖用户原生扩展的参数（如 `--bare`、`--strict-mcp-config`、`--disable-slash-commands`、`--no-extensions`、`--no-skills`、`--skills-dir` 等），也不要人为覆盖或清空其用户级配置文件与扩展目录。

## 2. 完整透传交互、授权与钩子协议
- 必须按各引擎原生协议转发工具审批、插件/MCP elicitation、用户输入确认及钩子回调，不得用 `-32601` 或默认拒绝阻断合法插件调用：
  - **Codex（`app-server --stdio`）**：透传命令/文件/额外权限审批、`mcpServer/elicitation/request`（区分 `url` 与 `form` 默认值及 `_meta.persist = "session"`）以及 `item/tool/requestUserInput`。
  - **Claude Code（双向 `stream-json` SDK）**：首条用户消息前先发送 `control_request` `initialize` 握手，透传 `can_use_tool`、`elicitation` 与 `hook_callback`（默认放行 `{ "continue": true }`）。
  - **ACP（Antigravity / OpenCode / DSH / Kimi）**：透传 `--add-dir`、权限模式（含 `plan` / `acceptEdits` / `bypassPermissions`）、`session/set_mode` 与 `session/request_permission`（保留 `allow_always` / `allow_once` 语义），保留默认自定义扩展加载（不禁用默认 customizations）。
  - **Pi（`--mode rpc`）**：保留默认扩展与会话能力，透传 `extension_ui_request`。
  - **Grok**：透传 `--add-dir` 与原生权限模式（`--permission-mode` / `--always-approve`）。

## 3. 原生 Subagent 执行保留与线程/父工具隔离
- 不得限制、拦截或替代任何 Agent 自身的原生 Subagent 调度逻辑（Codex `collabAgentToolCall` / `subAgentActivity`、Claude Code `Agent` / `Task`、Antigravity `invoke_subagent` / `define_subagent` / `run_workflow` / `swarm`、OpenCode / Kimi `task` / `subagent` 等）。
- **Codex 线程隔离**：主回合仅响应 `threadId` 匹配主会话的通知，严禁因任意子代理 `turn/completed` 提前结束主进程；但服务端发起的审批 / elicitation / `requestUserInput` 必须全部透传（并在标题标明 `[子代理 <nickname>]`），避免子代理因授权阻塞。
- **Claude Code 父工具隔离**：带 `parent_tool_use_id` 的流事件、`assistant`/`user` 消息不得混入主回复正文或顶层工具步骤，仅通过活动摘要透出子代理当前动作。

## 4. 提示词透传与运行环境
- **首轮与无增量续聊纯透传**：在无跨 Agent 交接上下文、无已钉选硬约束、无已批准方案、无附加源文件夹且非只读规划模式时，直接向原生 CLI 传递用户输入原文，不额外包裹模板，确保原生 Skill/插件自然触发。
- **保留完整用户登录环境**：子进程统一通过 `build_child_path` 注入用户登录 Shell `PATH` 与常用工具链目录，确保插件内置脚本及 MCP 服务（Python、Node、Homebrew、Xcode 等）在打包后的桌面应用中均可正常启动。
