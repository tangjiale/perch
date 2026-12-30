use std::sync::atomic::AtomicBool;
use std::sync::Arc;

use serde_json::json;

use crate::storage::Store;

use super::context::{build_dispatch_prompt, mask_secrets};
use super::engines::{acp, codex, fake, stream_json, EngineCallbacks, EngineTurnRequest};
use super::store;
use super::types::*;

struct RecordingCallbacks {
    deltas: std::sync::Mutex<Vec<String>>,
    sessions: std::sync::Mutex<Vec<String>>,
    tools: std::sync::Mutex<Vec<String>>,
}

impl RecordingCallbacks {
    fn new() -> Self {
        Self {
            deltas: std::sync::Mutex::new(Vec::new()),
            sessions: std::sync::Mutex::new(Vec::new()),
            tools: std::sync::Mutex::new(Vec::new()),
        }
    }
}

impl EngineCallbacks for RecordingCallbacks {
    fn on_process_started(&self, _pid: u32) {}
    fn on_delta(&self, text: &str) {
        self.deltas.lock().unwrap().push(text.to_string());
    }
    fn on_thinking(&self, _text: &str) {}
    fn on_activity(&self, _summary: &str) {}
    fn on_tool(&self, phase: &str, name: &str, _detail: &serde_json::Value, _dedup: Option<&str>) {
        self.tools.lock().unwrap().push(format!("{phase}:{name}"));
    }
    fn on_status(&self, _status: &str) {}
    fn on_permission(&self, _id: &str, _title: &str, _detail: &serde_json::Value) -> String {
        "allow_once".into()
    }
    fn on_native_session(&self, sid: &str) {
        self.sessions.lock().unwrap().push(sid.to_string());
    }
}

#[test]
fn schema_22_backup_excludes_agent_hub_events_and_restarts_mark_uncertain() {
    let dir = tempfile::tempdir().unwrap();
    let ws = tempfile::tempdir().unwrap();
    let store = Store::open_at(dir.path().to_path_buf()).unwrap();
    assert_eq!(
        store
            .conn
            .lock()
            .unwrap()
            .query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0))
            .unwrap(),
        crate::storage::SCHEMA_VERSION
    );

    let conns = store::list_connections(&store).unwrap();
    assert!(conns.iter().any(|c| c.id == "codex" && c.kind == "executor"));
    assert!(conns.iter().any(|c| c.id == "claude" && c.kind == "executor"));
    assert!(conns.iter().any(|c| c.id == "grok" && c.kind == "executor"));
    assert!(conns.iter().any(|c| c.id == "kimi" && c.kind == "executor"));
    assert!(conns.iter().any(|c| c.id == "pi" && c.kind == "executor"));
    assert!(conns
        .iter()
        .any(|c| c.id == "glm_coding_plan" && c.kind == "usage_only"));
    assert!(conns
        .iter()
        .any(|c| c.id == "minimax" && c.kind == "usage_only" && c.host_connection_id.as_deref() == Some("claude")));
    assert!(conns
        .iter()
        .any(|c| c.id == "deepseek_api" && c.host_connection_id.as_deref() == Some("dsh")));

    // 真实 Store 的 settings 表含 CHECK(json_valid(value))，验证加密密钥读写删闭环。
    store::save_usage_secret(&store, "deepseek_api", "sk-test-secret-123").unwrap();
    assert_eq!(
        store::read_usage_secret(&store, "deepseek_api").unwrap().as_deref(),
        Some("sk-test-secret-123")
    );
    store::delete_usage_secret(&store, "deepseek_api").unwrap();
    assert!(store::read_usage_secret(&store, "deepseek_api").unwrap().is_none());

    // 用量展示与自动刷新偏好默认 15 分钟、非法间隔归一为 15。
    let default_prefs = store::read_usage_preferences(&store);
    assert!(!default_prefs.show_in_global_statusbar);
    assert_eq!(default_prefs.auto_refresh_minutes, 15);
    let saved_prefs = store::save_usage_preferences(
        &store,
        AgentHubUsagePreferences {
            show_in_global_statusbar: true,
            auto_refresh_minutes: 99,
            default_connection_id: Some("  ".into()),
            default_model_id: Some("".into()),
            default_effort: Some("high".into()),
            default_fast_mode: true,
            default_exec_connection_id: Some(" ".into()),
            default_exec_model_id: Some("".into()),
            default_exec_effort: Some("low".into()),
            default_exec_fast_mode: true,
            default_auto_handoff: false,
            default_permission_mode: "invalid_mode".into(),
        },
    )
    .unwrap();
    assert!(saved_prefs.show_in_global_statusbar);
    assert_eq!(saved_prefs.auto_refresh_minutes, 15);
    assert_eq!(saved_prefs.default_permission_mode, "default");
    assert_eq!(saved_prefs.default_connection_id, None);
    assert_eq!(saved_prefs.default_model_id, None);
    assert!(!saved_prefs.default_fast_mode);
    assert_eq!(saved_prefs.default_exec_connection_id, None);
    assert_eq!(saved_prefs.default_exec_model_id, None);
    assert!(!saved_prefs.default_exec_fast_mode);
    let saved_prefs2 = store::save_usage_preferences(
        &store,
        AgentHubUsagePreferences {
            show_in_global_statusbar: true,
            auto_refresh_minutes: 30,
            default_connection_id: Some("codex".into()),
            default_model_id: Some("gpt-6.3-astra".into()),
            default_effort: Some("high".into()),
            default_fast_mode: true,
            default_exec_connection_id: Some("claude".into()),
            default_exec_model_id: Some("claude-sonnet-4".into()),
            default_exec_effort: Some("medium".into()),
            default_exec_fast_mode: false,
            default_auto_handoff: true,
            default_permission_mode: "bypassPermissions".into(),
        },
    )
    .unwrap();
    assert_eq!(saved_prefs2.auto_refresh_minutes, 30);
    assert_eq!(saved_prefs2.default_permission_mode, "bypassPermissions");
    assert_eq!(saved_prefs2.default_connection_id.as_deref(), Some("codex"));
    assert_eq!(saved_prefs2.default_model_id.as_deref(), Some("gpt-6.3-astra"));
    assert!(saved_prefs2.default_fast_mode);
    assert_eq!(saved_prefs2.default_exec_connection_id.as_deref(), Some("claude"));
    assert_eq!(saved_prefs2.default_exec_model_id.as_deref(), Some("claude-sonnet-4"));
    assert!(saved_prefs2.default_auto_handoff);
    assert_eq!(store::read_usage_preferences(&store), saved_prefs2);

    let proj = store::upsert_project(&store, ws.path().to_str().unwrap(), Some("demo"), None).unwrap();
    let conv = store::create_conversation(&store, &proj.id, "功能开发", Some("实现收藏"), Some("direct"), Some("codex"), None, Some("high"), Some(true), Some("claude"), Some("claude-sonnet-4"), Some("medium"), Some(false), Some(true)).unwrap();
    assert_eq!(conv.permission_mode, "bypassPermissions");
    assert_eq!(conv.active_effort.as_deref(), Some("high"));
    assert!(conv.active_fast_mode);
    assert_eq!(conv.exec_connection_id.as_deref(), Some("claude"));
    assert_eq!(conv.exec_model_id.as_deref(), Some("claude-sonnet-4"));
    assert!(conv.auto_handoff);
    let updated_collab = store::update_conversation_collab(&store, &conv.id, Some("plan_and_implement"), Some("grok"), Some("grok-4.7-build-fast"), Some("low"), Some(true), Some(false)).unwrap();
    assert_eq!(updated_collab.mode, "plan_and_implement");
    assert_eq!(updated_collab.exec_connection_id.as_deref(), Some("grok"));
    assert_eq!(updated_collab.exec_model_id.as_deref(), Some("grok-4.7-build-fast"));
    assert!(updated_collab.exec_fast_mode);
    assert!(!updated_collab.auto_handoff);
    assert!(updated_collab.revision > conv.revision);
    store::append_event(&store, &conv.id, None, Some("dedup-1"), "tool.started", json!({"name":"bash"})).unwrap();
    // 去重键相同应跳过
    assert!(store::append_event(&store, &conv.id, None, Some("dedup-1"), "tool.started", json!({"name":"bash"})).unwrap().is_none());
    assert_eq!(store::list_events(&store, &conv.id).unwrap().len(), 1);

    // 遗留 running 任务在重启后应被标记为 uncertain
    store::create_run(&store, "run-1", &conv.id, None, "codex", "codex", "req-1", "implementing", None, None, false, None, None, None).unwrap();
    store::update_run_status(&store, "run-1", "running").unwrap();
    store::set_conversation_status(&store, &conv.id, "implementing").unwrap();

    // 导出备份，验证备份库已排除 agent_hub_events
    let archive = dir.path().join("backup.zip");
    store.backup(&archive).unwrap();
    drop(store);

    let reopened = Store::open_at(dir.path().to_path_buf()).unwrap();
    let runs = store::list_runs(&reopened, &conv.id).unwrap();
    assert_eq!(runs[0].status, "uncertain");
    assert_eq!(runs[0].error_code.as_deref(), Some("app_restarted"));
    assert_eq!(store::get_conversation(&reopened, &conv.id).unwrap().status, "paused");

    let file = std::fs::File::open(&archive).unwrap();
    let mut zip = zip::ZipArchive::new(file).unwrap();
    let mut db_file = tempfile::NamedTempFile::new().unwrap();
    std::io::copy(&mut zip.by_name("workbench.sqlite3").unwrap(), &mut db_file).unwrap();
    let backup_conn = rusqlite::Connection::open(db_file.path()).unwrap();
    let event_count: i64 = backup_conn
        .query_row("SELECT COUNT(*) FROM agent_hub_events", [], |r| r.get(0))
        .unwrap();
    assert_eq!(event_count, 0);
}

#[test]
fn parsers_handle_codex_agy_grok_and_opencode_outputs() {
    let codex_models = json!({
        "result": {
            "data": [
                {
                    "id": "gpt-6.3-astra",
                    "model": "gpt-6.3-astra",
                    "displayName": "GPT-6.3-Astra",
                    "hidden": false,
                    "additionalSpeedTiers": ["fast"],
                    "serviceTiers": [{"id": "priority", "name": "Fast"}],
                    "supportedReasoningEfforts": [{"reasoningEffort": "low"}, {"reasoningEffort": "high"}]
                },
                { "id": "hidden-model", "hidden": true }
            ]
        }
    });
    let models = codex::parse_models_response("codex", &codex_models);
    assert_eq!(models.len(), 1);
    assert_eq!(models[0].effort_levels, vec!["low", "high"]);
    assert!(models[0].supports_fast);

    let codex_rl = json!({
        "result": {
            "rateLimits": {
                "planType": "plus",
                "primary": {"usedPercent": 100, "windowDurationMins": 300, "resetsAt": 1798443186},
                "secondary": {"usedPercent": 16, "windowDurationMins": 10080, "resetsAt": 1799029986},
                "credits": {"hasCredits": true, "balance": "970.068"}
            }
        }
    });
    let (plan, snaps) = codex::parse_rate_limits_response("codex", "a@b.com", &codex_rl);
    assert_eq!(plan.as_deref(), Some("plus"));
    assert_eq!(snaps.len(), 3);
    assert_eq!(snaps[0].window_label, "5h");
    assert_eq!(snaps[1].window_label, "每周");
    assert_eq!(snaps[2].metric_kind, "credits");

    let agy_usage = json!({
        "command": {
            "data": {
                "groups": [
                    {
                        "name": "Gemini Models",
                        "buckets": [
                            {"id": "gemini-weekly", "window": "weekly", "remaining_fraction": 0.90, "reset_time": "2027-01-03T19:42:10Z"},
                            {"id": "gemini-5h", "window": "5h", "remaining_fraction": 0.92, "reset_time": "2026-12-28T11:42:09Z"}
                        ]
                    }
                ]
            }
        }
    });
    let agy_snaps = acp::parse_agy_usage_json("antigravity", "default", &agy_usage);
    assert_eq!(agy_snaps.len(), 2);
    assert_eq!(agy_snaps[0].window_label, "Gemini 周");
    assert_eq!(agy_snaps[0].value, Some(10.0));
    assert_eq!(agy_snaps[1].value, Some(8.0));

    let agy_models = acp::parse_agy_models_output(
        "antigravity",
        "Fetching...\n\
gemini-4-neon-high\tGemini Neon (High)\n\
gemini-4-neon-xhigh\tGemini Neon (XHigh)\n\
gemini-4-neon-medium\tGemini Neon (Medium)\n\
gemini-4-neon-low\tGemini Neon (Low)\n\
gemini-4-carbon-medium\tGemini Carbon (Medium)\n\
gemini-4-carbon-high\tGemini Carbon (High)\n\
gemini-4-carbon-low\tGemini Carbon (Low)\n\
gemini-pro-orchestrator-neon\tOrchestrator (Neon)\n",
    );
    assert_eq!(agy_models.len(), 3);
    assert_eq!(agy_models[0].id, "gemini-4-neon");
    assert_eq!(agy_models[0].display_name, "Gemini Neon");
    assert_eq!(
        agy_models[0].effort_levels,
        vec!["low", "medium", "high", "xhigh"]
    );
    assert!(agy_models[0].is_default);
    assert_eq!(agy_models[1].id, "gemini-4-carbon");
    assert_eq!(agy_models[1].display_name, "Gemini Carbon");
    assert_eq!(agy_models[1].effort_levels, vec!["low", "medium", "high"]);
    assert_eq!(agy_models[2].id, "gemini-pro-orchestrator-neon");
    assert_eq!(agy_models[2].display_name, "Orchestrator (Neon)");
    assert!(agy_models[2].effort_levels.is_empty());
    assert_eq!(
        acp::resolve_agy_model_id("gemini-4-neon", Some("xhigh")),
        "gemini-4-neon-xhigh"
    );
    assert_eq!(
        acp::resolve_agy_model_id("gemini-4-neon-low", Some("high")),
        "gemini-4-neon-low"
    );
    assert_eq!(
        acp::resolve_agy_model_id("gemini-pro-orchestrator-neon", Some("high")),
        "gemini-pro-orchestrator-neon"
    );

    assert_eq!(
        super::sanitize_attachment_filename("../../etc/passwd"),
        "passwd"
    );
    assert_eq!(
        super::sanitize_attachment_filename("   "),
        "attachment.bin"
    );
    assert_eq!(
        super::infer_mime_and_is_image("shot.png", None),
        ("image/png".to_string(), true)
    );
    assert_eq!(
        super::infer_mime_and_is_image("doc.pdf", Some("application/pdf")),
        ("application/pdf".to_string(), false)
    );
    let att_block = super::format_attachments_prompt_block(&[
        AgentHubAttachment {
            id: "1".into(),
            name: "shot.png".into(),
            path: "/tmp/shot.png".into(),
            mime_type: "image/png".into(),
            size: 2048,
            is_image: true,
        },
        AgentHubAttachment {
            id: "2".into(),
            name: "spec.md".into(),
            path: "/tmp/spec.md".into(),
            mime_type: "text/markdown".into(),
            size: 512,
            is_image: false,
        },
    ]);
    assert!(att_block.contains("[图片 #1] shot.png (image/png, 2 KB): /tmp/shot.png"));
    assert!(att_block.contains("[文件 #1] spec.md (text/markdown, 512 B): /tmp/spec.md"));

    let grok_models = stream_json::parse_grok_models_output("grok", "Available:\n  * grok-4.7 (default)\n  - grok-4.7-build-fast\n");
    assert_eq!(grok_models.len(), 2);
    assert!(grok_models[0].is_default);
    assert!(!grok_models[1].supports_fast);

    let oc_models = acp::parse_opencode_models_output("opencode", "openai/gpt-5.4\nopenai/gpt-5.4-fast\n");
    assert_eq!(oc_models.len(), 2);
    assert!(!oc_models[1].supports_fast);

    let oc_stats = acp::parse_opencode_stats_json("opencode", &json!({"cost": 1.25}));
    assert_eq!(oc_stats.len(), 1);
    assert_eq!(oc_stats[0].metric_kind, "daily_spend");
    assert_eq!(oc_stats[0].value, Some(1.25));

    let glm_quota = json!({
        "code": 200,
        "data": {
            "limits": [
                {"type": "TOKENS_LIMIT", "unit": 3, "percentage": 16, "nextResetTime": 1777819631597i64},
                {"type": "TOKENS_LIMIT", "unit": 6, "percentage": 4, "nextResetTime": 1778262784969i64},
                {"type": "TIME_LIMIT", "unit": 5, "percentage": 13, "nextResetTime": 1778262784969i64}
            ]
        }
    });
    let glm_snaps = acp::parse_glm_quota_json("glm_coding_plan", &glm_quota);
    assert_eq!(glm_snaps.len(), 3);
    assert_eq!(glm_snaps[0].window_label, "5h");
    assert_eq!(glm_snaps[0].value, Some(16.0));
    assert_eq!(glm_snaps[1].window_label, "每周");
    assert_eq!(glm_snaps[2].metric_kind, "mcp_quota_percent");
    assert_eq!(glm_snaps[2].value, Some(13.0));

    let opencode_go_usage = json!({
        "rollingUsage": {"usagePercent": 0, "resetInSec": 14220},
        "weeklyUsage": {"usagePercent": 12.5, "resetInSec": 576000},
        "monthlyUsage": {"usagePercent": 16, "resetsAt": "2027-01-06T00:00:00Z"},
        "zenBalance": 5.5
    });
    let oc_go_snaps = acp::parse_opencode_go_usage_json("opencode_go", &opencode_go_usage);
    assert_eq!(oc_go_snaps.len(), 4);
    assert_eq!(oc_go_snaps[0].window_key, "primary");
    assert_eq!(oc_go_snaps[0].window_label, "5h");
    assert_eq!(oc_go_snaps[0].value, Some(0.0));
    assert!(oc_go_snaps[0].reset_at.is_some());
    assert_eq!(oc_go_snaps[1].window_key, "secondary");
    assert_eq!(oc_go_snaps[1].value, Some(12.5));
    assert_eq!(oc_go_snaps[2].window_key, "monthly");
    assert_eq!(oc_go_snaps[2].window_label, "每月");
    assert_eq!(oc_go_snaps[3].metric_kind, "balance");
    assert_eq!(oc_go_snaps[3].window_label, "Zen 余额");
    assert_eq!(oc_go_snaps[3].value, Some(5.5));

    let grok_usage = json!({
        "status": "ok",
        "plan": "Pro",
        "period": "weekly",
        "usedPercent": 7.4,
        "resetsAt": "2026-12-30T08:00:00Z"
    });
    let (grok_plan, grok_snaps) = stream_json::parse_grok_usage_json("grok", &grok_usage);
    assert_eq!(grok_plan.as_deref(), Some("Pro"));
    assert_eq!(grok_snaps.len(), 1);
    assert_eq!(grok_snaps[0].window_key, "weekly");
    assert_eq!(grok_snaps[0].value, Some(7.4));
    assert_eq!(
        grok_snaps[0].reset_at.as_deref(),
        Some("2026-12-30T08:00:00Z")
    );

    let opencode_cli_limits = json!({
        "location": {"directory": "/tmp"},
        "data": {
            "workspace": {"id": "org_1", "name": "Personal"},
            "go": {
                "rolling": {"percent": 0, "limited": false, "resetsAt": 1798457403000i64},
                "weekly": {"percent": 0, "limited": false, "resetsAt": 1799020800000i64},
                "monthly": {"percent": 16, "limited": false, "resetsAt": 1799197304000i64}
            },
            "budgets": []
        }
    });
    let (oc_ws, oc_cli_snaps) =
        acp::parse_opencode_cli_usage_limits("opencode_go", &opencode_cli_limits);
    assert_eq!(oc_ws.as_deref(), Some("Personal"));
    assert_eq!(oc_cli_snaps.len(), 3);
    assert_eq!(oc_cli_snaps[0].window_label, "5h");
    assert_eq!(oc_cli_snaps[0].value, Some(0.0));
    assert_eq!(oc_cli_snaps[0].source_kind, "opencode api");
    assert_eq!(oc_cli_snaps[1].window_label, "每周");
    assert_eq!(oc_cli_snaps[2].window_label, "每月");
    assert_eq!(oc_cli_snaps[2].value, Some(16.0));
    assert!(oc_cli_snaps[2].reset_at.as_deref().unwrap().contains("T"));

    let grok_auth_meta = json!({
        "email": "jialesmile@foxmail.com",
        "subscription_tier": "SuperGrok"
    });
    let grok_billing = json!({
        "config": {
            "creditUsagePercent": 7.0,
            "currentPeriod": {
                "type": "USAGE_PERIOD_TYPE_WEEKLY",
                "start": "2026-12-23T01:26:08.460+00:00",
                "end": "2026-12-30T01:26:08.460+00:00"
            },
            "prepaidBalance": {"val": 0}
        },
        "subscription_tier": "SuperGrok"
    });
    let (g_label, g_acp_snaps) =
        stream_json::parse_grok_acp_billing_json("grok", Some(&grok_auth_meta), &grok_billing);
    assert_eq!(
        g_label.as_deref(),
        Some("jialesmile@foxmail.com (SuperGrok)")
    );
    assert_eq!(g_acp_snaps.len(), 1);
    assert_eq!(g_acp_snaps[0].window_label, "每周");
    assert_eq!(g_acp_snaps[0].value, Some(7.0));
    assert_eq!(
        g_acp_snaps[0].reset_at.as_deref(),
        Some("2026-12-30T01:26:08.460+00:00")
    );

    let glm_models_resp = json!({
        "data": [
            {"id": "embedding-3"},
            {"id": "cogview-4"},
            {"id": "glm-4.5-air"},
            {"id": "glm-5"},
            {"id": "glm-4.7"},
            {"id": "glm-4.6"}
        ]
    });
    let glm_models = acp::parse_glm_models_json("glm_coding_plan", "claude", &glm_models_resp);
    assert_eq!(
        glm_models.iter().map(|m| m.id.as_str()).collect::<Vec<_>>(),
        vec!["glm-5", "glm-4.7", "glm-4.6", "glm-4.5-air"]
    );
    assert!(glm_models[0].is_default);
    assert_eq!(glm_models[0].display_name, "GLM-5");
    assert_eq!(glm_models[0].effort_levels, vec!["low", "medium", "high"]);
    assert!(!glm_models[3].supports_fast);

    let ds_default = acp::default_dsh_models("dsh");
    assert_eq!(
        ds_default.iter().map(|m| m.id.as_str()).collect::<Vec<_>>(),
        vec!["deepseek-flash", "deepseek-v4-pro"]
    );
    assert_eq!(ds_default[0].display_name, "DeepSeek Flash");
    assert!(ds_default[0].is_default);
    assert!(!ds_default[0].supports_fast);
    assert_eq!(ds_default[1].display_name, "DeepSeek V4 Pro");

    let ds_api_resp = json!({
        "data": [
            {"id": "deepseek-v4-pro"},
            {"id": "deepseek-flash"}
        ]
    });
    let ds_parsed = acp::parse_deepseek_models_json("dsh", "dsh", "DSH Harness", &ds_api_resp);
    assert_eq!(
        ds_parsed.iter().map(|m| m.id.as_str()).collect::<Vec<_>>(),
        vec!["deepseek-flash", "deepseek-v4-pro"]
    );
    assert_eq!(ds_parsed[0].display_name, "DeepSeek Flash");
    assert_eq!(ds_parsed[1].display_name, "DeepSeek V4 Pro");
}

#[test]
fn context_handoff_resume_and_secret_masking_work_deterministically() {
    let git = AgentHubGitSnapshot {
        is_git: true,
        branch: Some("feat/hub".into()),
        head: Some("abc1234".into()),
        status_short: "M src/main.tsx".into(),
        diff_stat: "1 file changed".into(),
        files: Vec::new(),
        total_additions: 0,
        total_deletions: 0,
    };
    let constraints = vec![AgentHubConstraint {
        id: "c1".into(),
        text: "禁止修改现有路由约定".into(),
        source_msg_id: None,
        created_at: 1,
    }];
    let history = vec![
        AgentHubMessage {
            id: "m1".into(),
            conversation_id: "conv".into(),
            seq: 1,
            role: "user".into(),
            connection_id: None,
            agent_type: None,
            run_id: None,
            content: "实现 Agent Hub".into(),
            message_kind: "text".into(),
            metadata: json!({}),
            created_at: 1,
        },
        AgentHubMessage {
            id: "m2".into(),
            conversation_id: "conv".into(),
            seq: 2,
            role: "assistant".into(),
            connection_id: Some("codex".into()),
            agent_type: Some("codex".into()),
            run_id: Some("r1".into()),
            content: "方案已完成，包含 8 张表".into(),
            message_kind: "plan".into(),
            metadata: json!({}),
            created_at: 2,
        },
    ];

    // 跨工具接力（claude 无原生 session）必带 L1 硬约束、计划原文、Git 现场与上一位 Agent 回复
    let extra_dirs = vec![std::path::PathBuf::from("/tmp/shared-lib")];
    let handoff = build_dispatch_prompt(
        "conv",
        "实现 Agent Hub",
        &constraints,
        Some("1. 建表\n2. 接 UI"),
        2,
        &git,
        &extra_dirs,
        &history,
        "开始实现，密钥 sk-1234567890abcdefghijklmnop",
        "claude",
        "claude",
        Some("claude-sonnet-4-6"),
        0,
        false,
        "implementing",
    );
    assert!(!handoff.is_resume);
    assert!(handoff.prompt.contains("禁止修改现有路由约定"));
    assert!(handoff.prompt.contains("已批准方案（v2）"));
    assert!(handoff.prompt.contains("feat/hub"));
    assert!(handoff.prompt.contains("/tmp/shared-lib"));
    assert!(handoff.prompt.contains("附加源文件夹"));
    assert!(handoff.prompt.contains("方案已完成，包含 8 张表"));
    assert!(handoff.prompt.contains("sk-***REDACTED***"));
    assert!(!handoff.prompt.contains("abcdefghijklmnop"));

    // 同工具 resume 只发增量与新需求
    let resume = build_dispatch_prompt(
        "conv",
        "实现 Agent Hub",
        &constraints,
        Some("1. 建表\n2. 接 UI"),
        2,
        &git,
        &extra_dirs,
        &history,
        "补充单测",
        "codex",
        "codex",
        Some("gpt-6.3-astra"),
        2,
        true,
        "implementing",
    );
    assert!(resume.is_resume);
    assert!(!resume.prompt.contains("已批准方案（v2）"));
    assert!(resume.prompt.contains("补充单测"));

    assert_eq!(
        mask_secrets("Bearer perch_mcp_1234567890abcdef"),
        "Bearer perch_mcp_***REDACTED***"
    );

    // fake 引擎可零费用执行并保留 session 语义
    let cb = RecordingCallbacks::new();
    let req = EngineTurnRequest {
        run_id: "r-fake".into(),
        conversation_id: "conv".into(),
        connection_id: "codex".into(),
        agent_type: "codex".into(),
        binary_path: std::path::PathBuf::from("/bin/true"),
        workspace_path: std::path::PathBuf::from("."),
        additional_dirs: Vec::new(),
        prompt: "hi".into(),
        resume_session_id: Some("sid-123".into()),
        model_id: None,
        effort: None,
        fast_mode: false,
        permission_mode: "default".into(),
        stage: "implementing".into(),
        cancelled: Arc::new(AtomicBool::new(false)),
    };
    let res = fake::run_fake_turn(&req, &cb);
    assert_eq!(res.native_session_id.as_deref(), Some("sid-123"));
    assert!(res.final_text.contains("resume=true"));
}

#[test]
fn memory_writer_lock_prevents_concurrent_writers_on_same_workspace() {
    let mgr = super::runtime::AgentHubManager::default();
    let ws = std::path::PathBuf::from("/tmp/perch-lock-test");
    let h1 = super::runtime::ActiveRunHandle {
        run_id: "r1".into(),
        conversation_id: "c1".into(),
        workspace_lock_key: Some(ws.clone()),
        cancelled: Arc::new(AtomicBool::new(false)),
        pid: Arc::new(std::sync::atomic::AtomicU32::new(0)),
    };
    let h2 = super::runtime::ActiveRunHandle {
        run_id: "r2".into(),
        conversation_id: "c2".into(),
        workspace_lock_key: Some(ws.clone()),
        cancelled: Arc::new(AtomicBool::new(false)),
        pid: Arc::new(std::sync::atomic::AtomicU32::new(0)),
    };
    mgr.try_register_run(h1).unwrap();
    assert!(mgr.try_register_run(h2.clone()).is_err());
    // 只读规划任务不抢写锁
    let h3 = super::runtime::ActiveRunHandle {
        run_id: "r3".into(),
        conversation_id: "c3".into(),
        workspace_lock_key: None,
        cancelled: Arc::new(AtomicBool::new(false)),
        pid: Arc::new(std::sync::atomic::AtomicU32::new(0)),
    };
    mgr.try_register_run(h3).unwrap();
    mgr.release_run("r1");
    mgr.try_register_run(h2).unwrap();
    mgr.release_run("r2");
    mgr.release_run("r3");
    assert_eq!(mgr.active_run_count(), 0);
}

#[test]
fn multi_folder_projects_migrate_from_schema_22_and_save_independently() {
    let dir = tempfile::tempdir().unwrap();
    let ws1 = tempfile::tempdir().unwrap();
    let ws2 = tempfile::tempdir().unwrap();
    let ws3 = tempfile::tempdir().unwrap();
    let ws1_str = ws1.path().to_string_lossy().to_string();
    let ws2_str = ws2.path().to_string_lossy().to_string();
    let ws3_str = ws3.path().to_string_lossy().to_string();

    // 先建库并回退到 Schema 22 状态（带旧项目与会话），模拟线上升级路径
    let store = Store::open_at(dir.path().to_path_buf()).unwrap();
    {
        let conn = store.conn.lock().unwrap();
        conn.execute_batch("PRAGMA foreign_keys=OFF;").unwrap();
        conn.execute_batch(
            "DROP TABLE IF EXISTS agent_hub_conversations;
             DROP TABLE IF EXISTS agent_hub_projects;
             CREATE TABLE agent_hub_projects (
               id TEXT PRIMARY KEY,
               name TEXT NOT NULL,
               canonical_root TEXT NOT NULL UNIQUE,
               git_root TEXT,
               linked_project_id TEXT,
               default_roles_json TEXT NOT NULL DEFAULT '{}',
               created_at INTEGER NOT NULL,
               updated_at INTEGER NOT NULL
             );
             CREATE TABLE agent_hub_conversations (
               id TEXT PRIMARY KEY,
               project_id TEXT NOT NULL REFERENCES agent_hub_projects(id) ON DELETE CASCADE,
               workspace_path TEXT NOT NULL,
               title TEXT NOT NULL,
               status TEXT NOT NULL DEFAULT 'ready',
               mode TEXT NOT NULL DEFAULT 'direct',
               permission_mode TEXT NOT NULL DEFAULT 'default',
               objective TEXT NOT NULL DEFAULT '',
               pinned_constraints_json TEXT NOT NULL DEFAULT '[]',
               accepted_plan_md TEXT,
               accepted_plan_version INTEGER NOT NULL DEFAULT 0,
               active_connection_id TEXT,
               active_model_id TEXT,
               active_effort TEXT,
               active_fast_mode INTEGER NOT NULL DEFAULT 0,
               next_seq INTEGER NOT NULL DEFAULT 1,
               revision INTEGER NOT NULL DEFAULT 1,
               archived INTEGER NOT NULL DEFAULT 0,
               created_at INTEGER NOT NULL,
               updated_at INTEGER NOT NULL
             );
             DELETE FROM schema_migrations WHERE version >= 23;
             PRAGMA user_version = 22;",
        )
        .unwrap();
        conn.execute(
            "INSERT INTO agent_hub_projects (id, name, canonical_root, git_root, linked_project_id, default_roles_json, created_at, updated_at) VALUES ('p-legacy', '老项目', ?1, NULL, NULL, '{}', 1, 1)",
            rusqlite::params![ws1_str],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO agent_hub_conversations (id, project_id, workspace_path, title, created_at, updated_at) VALUES ('c-legacy', 'p-legacy', ?1, '保留会话', 1, 1)",
            rusqlite::params![ws1_str],
        )
        .unwrap();
        conn.execute_batch("PRAGMA foreign_keys=ON;").unwrap();
    }
    drop(store);

    // 重新打开触发 Schema 22 -> 23 迁移
    let upgraded = Store::open_at(dir.path().to_path_buf()).unwrap();
    let legacy = store::get_project(&upgraded, "p-legacy").unwrap();
    assert_eq!(legacy.name, "老项目");
    assert_eq!(legacy.workspace_roots, vec![ws1_str.clone()]);
    assert_eq!(
        store::get_conversation(&upgraded, "c-legacy").unwrap().title,
        "保留会话"
    );

    // 创建共享同一主目录的独立多文件夹项目，不应触发 UNIQUE 冲突
    let p_multi = store::save_project(
        &upgraded,
        None,
        &[ws1_str.clone(), ws2_str.clone(), ws1_str.clone()],
        Some("全栈协作"),
        None,
    )
    .unwrap();
    assert_ne!(p_multi.id, "p-legacy");
    assert_eq!(p_multi.name, "全栈协作");
    assert_eq!(p_multi.workspace_roots.len(), 2);

    // 编辑改名并调整源文件夹顺序/成员
    let p_edited = store::save_project(
        &upgraded,
        Some(&p_multi.id),
        &[ws3_str.clone(), ws2_str.clone()],
        Some("全栈协作 v2"),
        None,
    )
    .unwrap();
    assert_eq!(p_edited.name, "全栈协作 v2");
    assert_eq!(p_edited.canonical_root, std::fs::canonicalize(&ws3).unwrap().to_string_lossy());
    assert_eq!(p_edited.workspace_roots.len(), 2);
}

#[test]
fn pin_archive_move_and_delete_projects_and_conversations() {
    let dir = tempfile::tempdir().unwrap();
    let ws1 = tempfile::tempdir().unwrap();
    let ws2 = tempfile::tempdir().unwrap();
    let store = Store::open_at(dir.path().to_path_buf()).unwrap();

    let p1 = store::save_project(&store, None, &[ws1.path().to_string_lossy().to_string()], Some("项目一"), None).unwrap();
    std::thread::sleep(std::time::Duration::from_millis(5));
    let p2 = store::save_project(&store, None, &[ws2.path().to_string_lossy().to_string()], Some("项目二"), None).unwrap();

    // 默认按 updated_at DESC 排列：p2 在前
    let initial_projs = store::list_projects(&store).unwrap();
    assert_eq!(initial_projs[0].id, p2.id);

    // 置顶 p1 后应排到最前
    let p1_pinned = store::pin_project(&store, &p1.id, true).unwrap();
    assert!(p1_pinned.pinned);
    assert!(p1_pinned.pinned_at.is_some());
    assert_eq!(store::list_projects(&store).unwrap()[0].id, p1.id);

    // 取消置顶 p1 回到原时间顺序
    store::pin_project(&store, &p1.id, false).unwrap();
    assert_eq!(store::list_projects(&store).unwrap()[0].id, p2.id);

    // 会话置顶、移动、归档与级联删除
    let c1 = store::create_conversation(&store, &p1.id, "会话一", None, None, None, None, None, None, None, None, None, None, None).unwrap();
    std::thread::sleep(std::time::Duration::from_millis(5));
    let c2 = store::create_conversation(&store, &p1.id, "会话二", None, None, None, None, None, None, None, None, None, None, None).unwrap();
    assert_eq!(store::list_conversations(&store, Some(&p1.id), false).unwrap()[0].id, c2.id);

    store::pin_conversation(&store, &c1.id, true).unwrap();
    assert_eq!(store::list_conversations(&store, Some(&p1.id), false).unwrap()[0].id, c1.id);

    // 归档项目后默认列表不再包含
    store::archive_project(&store, &p2.id, true).unwrap();
    assert_eq!(store::list_projects(&store).unwrap().len(), 1);
    assert_eq!(store::list_projects_with_archived(&store, true).unwrap().len(), 2);
    store::archive_project(&store, &p2.id, false).unwrap();

    // 移动 c1 到 p2，workspace_path 同步切换
    let moved = store::move_conversation_to_project(&store, &c1.id, &p2.id).unwrap();
    assert_eq!(moved.project_id, p2.id);
    assert_eq!(moved.workspace_path, p2.canonical_root);
    assert_eq!(store::list_conversations(&store, Some(&p2.id), false).unwrap().len(), 1);

    // 删除 p2 应级联清理 c1
    store::delete_project(&store, &p2.id).unwrap();
    assert!(store::get_conversation(&store, &c1.id).is_err());
    assert!(store::get_project(&store, &p2.id).is_err());

    // 删除单个会话 c2
    store::delete_conversation(&store, &c2.id).unwrap();
    assert!(store::get_conversation(&store, &c2.id).is_err());
}

#[test]
fn models_cache_roundtrip_in_settings_store() {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open_at(dir.path().to_path_buf()).unwrap();
    assert!(store::read_models_cache(&store).is_empty());

    let sample = vec![AgentHubModel {
        id: "gpt-6.3-astra".into(),
        display_name: "GPT-6.3-Astra".into(),
        description: Some("test".into()),
        connection_id: "codex".into(),
        agent_type: "codex".into(),
        provider_label: "Codex".into(),
        effort_levels: vec!["low".into(), "medium".into(), "high".into()],
        supports_fast: true,
        is_default: true,
        source: "cache-test".into(),
    }];
    store::save_models_cache(&store, &sample).unwrap();
    let loaded = store::read_models_cache(&store);
    assert_eq!(loaded.len(), 1);
    assert_eq!(loaded[0].id, "gpt-6.3-astra");
    assert!(loaded[0].supports_fast);
}

#[test]
fn tool_label_and_reasoning_headline_helpers_format_cleanly() {
    use super::engines::{extract_reasoning_headline, extract_tool_call_id, format_tool_label};

    assert_eq!(
        format_tool_label(
            "command_execution",
            &json!({"id": "c1", "command": "/bin/zsh -lc 'git status --short'"})
        ),
        "执行命令: git status --short"
    );
    assert_eq!(
        format_tool_label(
            "file_change",
            &json!({"changes": [{"path": "/repo/src/a.ts"}, {"path": "/repo/src/b.ts"}]})
        ),
        "修改 2 个文件: a.ts, b.ts"
    );
    assert_eq!(
        format_tool_label("Read", &json!({"input": {"file_path": "/repo/README.md"}})),
        "读取文件: README.md"
    );
    assert_eq!(
        format_tool_label(
            "mcp_tool_call",
            &json!({"server": "perch", "tool": "zentao_get_bug"})
        ),
        "MCP: perch/zentao_get_bug"
    );
    assert_eq!(
        format_tool_label(
            "todo_list",
            &json!({"items": [{"completed": true}, {"completed": false}]})
        ),
        "更新任务清单 (1/2)"
    );
    assert_eq!(
        extract_tool_call_id(&json!({"tool_use_id": "tu-1"})).as_deref(),
        Some("tu-1")
    );
    assert_eq!(
        extract_reasoning_headline("First paragraph\n\n**Checking git status**\nMore detail")
            .as_deref(),
        Some("Checking git status")
    );
    assert_eq!(
        extract_reasoning_headline("正在核对后端引擎事件流").as_deref(),
        Some("正在核对后端引擎事件流")
    );
}

#[test]
fn runtime_live_progress_snapshot_tracks_and_clears_thinking_and_activity() {
    use super::runtime::{ActiveRunHandle, AgentHubManager};
    use std::sync::atomic::{AtomicBool, AtomicU32};
    use std::sync::Arc;

    let mgr = AgentHubManager::default();
    let handle = ActiveRunHandle {
        run_id: "r-prog".into(),
        conversation_id: "c-prog".into(),
        workspace_lock_key: None,
        cancelled: Arc::new(AtomicBool::new(false)),
        pid: Arc::new(AtomicU32::new(0)),
    };
    mgr.try_register_run(handle).unwrap();
    assert_eq!(mgr.append_thinking("r-prog", "第一步"), 1);
    assert_eq!(mgr.append_thinking("r-prog", "，检查代码"), 2);
    mgr.set_activity("r-prog", "执行命令: cargo test");

    let (seq, thinking, activity) = mgr.live_progress_snapshot("c-prog");
    assert_eq!(seq, 2);
    assert_eq!(thinking, "第一步，检查代码");
    assert_eq!(activity.as_deref(), Some("执行命令: cargo test"));

    mgr.release_run("r-prog");
    let (seq2, thinking2, activity2) = mgr.live_progress_snapshot("c-prog");
    assert_eq!(seq2, 0);
    assert!(thinking2.is_empty());
    assert!(activity2.is_none());
}

#[test]
fn compaction_rules_checkpoint_handoff_and_supersede_bindings() {
    use super::context::CompactionRule;
    use super::runtime::{ActiveRunHandle, AgentHubManager};
    use std::sync::atomic::{AtomicBool, AtomicU32};
    use std::sync::Arc;

    // 1) 不同 Agent 拥有差异化的压缩规则与预算
    let codex_rule = CompactionRule::for_agent("codex", Some("gpt-6.3-astra"));
    let agy_rule = CompactionRule::for_agent("antigravity", Some("gemini-4-pro"));
    let dsh_rule = CompactionRule::for_agent("dsh", Some("deepseek-v4-pro"));
    let claude_rule = CompactionRule::for_agent("claude", Some("claude-sonnet-4-6"));
    assert_eq!(codex_rule.auto_threshold_percent, 90);
    assert_eq!(agy_rule.auto_threshold_percent, 50);
    assert!(dsh_rule.handoff_budget_chars < codex_rule.handoff_budget_chars);
    assert!(claude_rule.native_slash_compact);

    // 2) 非 resume 交接路径优先注入最新 compaction 摘要，仅带其后对话
    let git = AgentHubGitSnapshot {
        is_git: false,
        branch: None,
        head: None,
        status_short: String::new(),
        diff_stat: String::new(),
        files: Vec::new(),
        total_additions: 0,
        total_deletions: 0,
    };
    let history = vec![
        AgentHubMessage {
            id: "m1".into(),
            conversation_id: "c1".into(),
            seq: 1,
            role: "user".into(),
            connection_id: None,
            agent_type: None,
            run_id: None,
            content: "很久以前的旧消息".into(),
            message_kind: "text".into(),
            metadata: json!({}),
            created_at: 1,
        },
        AgentHubMessage {
            id: "m2".into(),
            conversation_id: "c1".into(),
            seq: 2,
            role: "system".into(),
            connection_id: Some("codex".into()),
            agent_type: Some("codex".into()),
            run_id: None,
            content: "摘要：已完成数据库表与接口".into(),
            message_kind: "compaction".into(),
            metadata: json!({ "preTokens": 120000, "postTokens": 1200 }),
            created_at: 2,
        },
        AgentHubMessage {
            id: "m3".into(),
            conversation_id: "c1".into(),
            seq: 3,
            role: "user".into(),
            connection_id: None,
            agent_type: None,
            run_id: None,
            content: "继续补齐前端UI".into(),
            message_kind: "text".into(),
            metadata: json!({}),
            created_at: 3,
        },
    ];
    let env = build_dispatch_prompt(
        "c1",
        "完善压缩能力",
        &[],
        None,
        0,
        &git,
        &[],
        &history,
        "开始验证",
        "dsh",
        "dsh",
        Some("deepseek-v4-pro"),
        0,
        false,
        "implementing",
    );
    assert!(env.prompt.contains("上下文压缩摘要（seq 2）"));
    assert!(env.prompt.contains("继续补齐前端UI"));
    assert!(!env.prompt.contains("很久以前的旧消息"));
    assert_eq!(env.handoff_json["hasCompactionSummary"], json!(true));
    assert_eq!(env.handoff_json["compactionRule"], json!("DeepSeek 紧凑压缩"));

    // 3) live_compacting 快照写入与释放清理
    let mgr = AgentHubManager::default();
    mgr.try_register_run(ActiveRunHandle {
        run_id: "r-cmp".into(),
        conversation_id: "c-cmp".into(),
        workspace_lock_key: None,
        cancelled: Arc::new(AtomicBool::new(false)),
        pid: Arc::new(AtomicU32::new(0)),
    })
    .unwrap();
    mgr.set_compacting("r-cmp", Some(json!({ "ruleLabel": "Codex 自动压缩" })));
    assert_eq!(
        mgr.live_compacting_snapshot("c-cmp")
            .and_then(|v| v.get("ruleLabel").and_then(|x| x.as_str()).map(str::to_string))
            .as_deref(),
        Some("Codex 自动压缩")
    );
    mgr.release_run("r-cmp");
    assert!(mgr.live_compacting_snapshot("c-cmp").is_none());

    // 4) supersede_active_bindings 将旧绑定置为 superseded
    let dir = tempfile::tempdir().unwrap();
    let ws = tempfile::tempdir().unwrap();
    let store = Store::open_at(dir.path().to_path_buf()).unwrap();
    let proj = store::upsert_project(&store, &ws.path().to_string_lossy(), Some("test"), None).unwrap();
    let conv = store::create_conversation(&store, &proj.id, "c", None, None, None, None, None, None, None, None, None, None, None).unwrap();
    store::upsert_native_binding(&store, &conv.id, "codex", &conv.workspace_path, "sid-old", None, 1, 1).unwrap();
    assert!(store::get_active_binding(&store, &conv.id, "codex", &conv.workspace_path).unwrap().is_some());
    assert_eq!(store::supersede_active_bindings(&store, &conv.id).unwrap(), 1);
    assert!(store::get_active_binding(&store, &conv.id, "codex", &conv.workspace_path).unwrap().is_none());
}

#[test]
fn local_image_mime_and_path_helpers_enforce_raster_safety() {
    use super::{detect_raster_image_mime, normalize_local_image_ref};

    assert_eq!(
        detect_raster_image_mime(&[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A, 0]),
        Some("image/png")
    );
    assert_eq!(detect_raster_image_mime(&[0xFF, 0xD8, 0xFF, 0xE0]), Some("image/jpeg"));
    assert_eq!(detect_raster_image_mime(b"GIF89a\x01\x00"), Some("image/gif"));
    assert_eq!(detect_raster_image_mime(b"RIFF\x10\x00\x00\x00WEBP"), Some("image/webp"));
    assert_eq!(detect_raster_image_mime(b"<svg xmlns='http://www.w3.org/2000/svg'></svg>"), None);
    assert_eq!(detect_raster_image_mime(b"plain text"), None);

    assert_eq!(
        normalize_local_image_ref("file:///tmp/my%20shot.png").as_deref(),
        Some("/tmp/my shot.png")
    );
    assert_eq!(
        normalize_local_image_ref("./docs/preview.png?v=1").as_deref(),
        Some("./docs/preview.png")
    );
    assert!(normalize_local_image_ref("https://example.com/a.png").is_none());
    assert!(normalize_local_image_ref("javascript:alert(1)").is_none());
    assert!(normalize_local_image_ref("data:image/svg+xml;base64,abc").is_none());
}

#[test]
fn compaction_token_estimation_and_dynamic_prompt_budget_behave_consistently() {
    use super::context::{build_compaction_prompt, estimate_text_tokens};
    use super::extract_run_context_tokens_from_usage;

    // 1) 与前端一致的 CJK / ASCII 估算
    assert_eq!(estimate_text_tokens(""), 0);
    assert_eq!(estimate_text_tokens("你好世界"), 3); // ceil(4 * 0.7)
    assert_eq!(estimate_text_tokens("hello"), 2); // ceil(5 * 0.28)

    // 2) Codex 去重 vs Claude 累加
    assert_eq!(
        extract_run_context_tokens_from_usage(
            &json!({"input_tokens": 200_000, "cached_input_tokens": 80_000, "output_tokens": 18_400}),
            "codex"
        ),
        Some(218_400)
    );
    assert_eq!(
        extract_run_context_tokens_from_usage(
            &json!({"input_tokens": 1_200, "cache_read_input_tokens": 80_000, "output_tokens": 500}),
            "claude"
        ),
        Some(81_700)
    );

    // 3) 短对话压缩提示词带动态字数上限与禁止套模板要求
    let prompt = build_compaction_prompt("", &[], None, &[], None);
    assert!(prompt.contains("目标不超过 200 字"));
    assert!(prompt.contains("禁止套空洞模板"));
}

#[test]
fn session_token_parsers_and_multi_agent_aggregation_avoid_double_counting() {
    use super::session_tokens::{
        compute_conversation_token_stats, parse_claude_session_jsonl, parse_codex_session_jsonl,
        parse_grok_session_usage_json, parse_opencode_session_export_json,
    };

    // Codex JSONL
    let codex_jsonl = r#"{"type":"event_msg","payload":{"type":"token_count","info":{"total_token_usage":{"input_tokens":12000,"cached_input_tokens":8000,"output_tokens":500,"total_tokens":12500},"last_token_usage":{"input_tokens":6000,"cached_input_tokens":4000,"output_tokens":200,"total_tokens":6200}}}}
{"type":"event_msg","payload":{"type":"token_count","info":{"total_token_usage":{"input_tokens":30000,"cached_input_tokens":22000,"output_tokens":1200,"total_tokens":31200},"last_token_usage":{"input_tokens":18000,"cached_input_tokens":14000,"output_tokens":700,"total_tokens":18700}}}}"#;
    let codex = parse_codex_session_jsonl(codex_jsonl).unwrap();
    assert_eq!(codex.total_tokens, 31_200);
    assert_eq!(codex.input_tokens, 30_000);
    assert_eq!(codex.cached_input_tokens, Some(22_000));
    assert_eq!(codex.latest_context_tokens, 18_700);

    // Claude JSONL: 同 message.id 流式分片应去重取最大
    let claude_jsonl = r#"{"type":"assistant","message":{"id":"msg_1","usage":{"input_tokens":100,"cache_read_input_tokens":1000,"output_tokens":10}}}
{"type":"assistant","message":{"id":"msg_1","usage":{"input_tokens":100,"cache_read_input_tokens":1000,"output_tokens":200}}}
{"type":"assistant","message":{"id":"msg_2","usage":{"input_tokens":50,"cache_read_input_tokens":2000,"cache_creation_input_tokens":300,"output_tokens":150}}}"#;
    let claude = parse_claude_session_jsonl(claude_jsonl).unwrap();
    assert_eq!(claude.input_tokens, 3_450); // (100+1000) + (50+2000+300)
    assert_eq!(claude.cached_input_tokens, Some(3_000));
    assert_eq!(claude.output_tokens, 350);
    assert_eq!(claude.total_tokens, 3_800);

    // OpenCode export JSON
    let oc = parse_opencode_session_export_json(&json!({
        "messages": [
            {"info": {"tokens": {"input": 500, "output": 100, "reasoning": 50, "cache": {"read": 2000, "write": 100}}, "cost": 0.02}},
            {"info": {"tokens": {"input": 300, "output": 80, "reasoning": 0, "cache": {"read": 2500, "write": 0}}, "cost": 0.01}}
        ]
    }))
    .unwrap();
    assert_eq!(oc.input_tokens, 5_400);
    assert_eq!(oc.cached_input_tokens, Some(4_500));
    assert_eq!(oc.output_tokens, 180);
    assert_eq!(oc.thought_tokens, 50);
    assert_eq!(oc.total_tokens, 5_630);

    // Grok usage JSON
    let grok = parse_grok_session_usage_json(&json!({
        "totals": {"input_tokens": 10000, "cached_input_tokens": 7000, "output_tokens": 400, "cost_usd": 0.05}
    }))
    .unwrap();
    assert_eq!(grok.total_tokens, 10_400);
    assert_eq!(grok.cached_input_tokens, Some(7_000));

    // 多 Agent 切换：已拉取 native_session 的 binding 不重复叠加所属 runs，未覆盖 agent 使用 run.usage
    let bindings = vec![AgentHubNativeBinding {
        id: "b-codex".into(),
        conversation_id: "c1".into(),
        connection_id: "codex".into(),
        workspace_path: "/ws".into(),
        generation: 1,
        native_session_id: "sid-codex".into(),
        status: "active".into(),
        accepted_seq: 1,
        acknowledged_seq: 2,
        model_id: None,
        last_seen_at: 200,
    }];
    let runs = vec![
        AgentHubRun {
            id: "r1".into(),
            conversation_id: "c1".into(),
            binding_id: Some("b-codex".into()),
            connection_id: "codex".into(),
            agent_type: "codex".into(),
            native_turn_id: None,
            dispatch_key: "d1".into(),
            stage: "planning".into(),
            status: "succeeded".into(),
            requested_model: None,
            actual_model: None,
            effort: None,
            fast_mode: false,
            handoff: None,
            git_head: None,
            diff_stat: None,
            usage: Some(json!({"input_tokens": 30000, "output_tokens": 1200})),
            error_code: None,
            error_message: None,
            started_at: 100,
            ended_at: Some(200),
        },
        AgentHubRun {
            id: "r2".into(),
            conversation_id: "c1".into(),
            binding_id: None,
            connection_id: "claude".into(),
            agent_type: "claude".into(),
            native_turn_id: None,
            dispatch_key: "d2".into(),
            stage: "implementing".into(),
            status: "succeeded".into(),
            requested_model: None,
            actual_model: None,
            effort: None,
            fast_mode: false,
            handoff: Some(json!({"mode": "handoff", "estimatedTokens": 3200})),
            git_head: None,
            diff_stat: None,
            usage: Some(json!({"input_tokens": 1000, "cache_read_input_tokens": 4000, "output_tokens": 500})),
            error_code: None,
            error_message: None,
            started_at: 300,
            ended_at: Some(400),
        },
    ];

    let stats = compute_conversation_token_stats(
        "c1",
        &bindings,
        &runs,
        &[],
        &[],
        |b, _| (b.id == "b-codex").then(|| codex.clone()),
    );
    assert_eq!(stats.agent_count, 2);
    assert_eq!(stats.total_tokens, 31_200 + 5_500);
    assert_eq!(stats.handoff_overhead_tokens, 3_200);
    assert_eq!(stats.by_agent[0].source, "native_session");
    assert_eq!(stats.by_agent[1].source, "run_usage");
}

#[test]
fn kimi_minimax_and_pi_parsers_and_rules_work() {
    use super::context::CompactionRule;
    use super::engines::pi;
    use super::path_probe::binary_name_for_agent;
    use super::session_tokens::parse_pi_session_jsonl;

    // 1. CLI 二进制映射
    assert_eq!(binary_name_for_agent("kimi"), Some("kimi"));
    assert_eq!(binary_name_for_agent("pi"), Some("pi"));
    assert_eq!(binary_name_for_agent("minimax"), Some("mmx"));

    // 2. Kimi config.toml 解析
    let toml_sample = r#"
default_model = "kimi-code/k3"

[providers."managed:kimi-code"]
type = "kimi"
base_url = "https://api.kimi.ai/coding/v1"
api_key = "sk-kimi-demo"

[models."kimi-code/k3"]
provider = "managed:kimi-code"
model = "k3"
display_name = "Kimi K3"

[models."kimi-code/kimi-for-coding"]
provider = "managed:kimi-code"
model = "kimi-for-coding"
"#;
    let (kimi_cfg_models, kimi_key, kimi_base) = acp::parse_kimi_config_toml("kimi", toml_sample);
    assert_eq!(kimi_key.as_deref(), Some("sk-kimi-demo"));
    assert_eq!(kimi_base.as_deref(), Some("https://api.kimi.ai/coding/v1"));
    assert_eq!(kimi_cfg_models.len(), 2);
    assert_eq!(kimi_cfg_models[0].id, "kimi-code/k3");
    assert_eq!(kimi_cfg_models[0].display_name, "Kimi K3");
    assert!(kimi_cfg_models[0].is_default);
    assert_eq!(kimi_cfg_models[1].display_name, "kimi-for-coding");

    // 3. Kimi /models 与 /usages JSON 解析
    let kimi_models_json = json!({
        "data": [
            {"id": "kimi-for-coding", "display_name": "Kimi For Coding", "context_length": 262144},
            {"id": "k3", "display_name": "Kimi K3", "context_length": 1048576}
        ]
    });
    let kimi_models = acp::parse_kimi_models_json("kimi", &kimi_models_json);
    assert_eq!(kimi_models.len(), 2);
    assert_eq!(kimi_models[0].description.as_deref(), Some("上下文 262k"));
    assert_eq!(kimi_models[1].description.as_deref(), Some("上下文 1M"));

    let kimi_usage_json = json!({
        "user": {"email": "dev@example.com", "membership": {"level": "Pro"}},
        "usage": {"limit": 1000, "used": 250, "resetTime": "2027-01-03T00:00:00Z"},
        "limits": [
            {
                "window": {"duration": 300, "timeUnit": "TIME_UNIT_MINUTE"},
                "detail": {"limit": 100, "remaining": 80, "resetTime": "2026-12-29T05:00:00Z"}
            }
        ]
    });
    let (kimi_label, kimi_snaps) = acp::parse_kimi_usage_json("kimi", &kimi_usage_json);
    assert_eq!(kimi_label.as_deref(), Some("dev@example.com (Pro)"));
    assert_eq!(kimi_snaps.len(), 2);
    assert_eq!(kimi_snaps[0].window_label, "5h");
    assert_eq!(kimi_snaps[0].value, Some(20.0));
    assert_eq!(kimi_snaps[1].window_label, "每周");
    assert_eq!(kimi_snaps[1].value, Some(25.0));

    // 3b. Moonshot 开放平台 config.toml（support_efforts / max_context_size）与余额 JSON
    let moonshot_toml = r#"
default_model = "moonshot-cn/kimi-k3.1-pro"

[providers.moonshot-cn]
base_url = "https://api.moonshot.cn/v1"
type = "kimi"
api_key = "sk-moonshot-demo"

[models."moonshot-cn/kimi-k3.1-pro"]
provider = "moonshot-cn"
model = "kimi-k3.1-pro"
max_context_size = 1048576
support_efforts = [ "low", "high", "max" ]
"#;
    let (ms_models, ms_key, ms_base) = acp::parse_kimi_config_toml("kimi", moonshot_toml);
    assert_eq!(ms_key.as_deref(), Some("sk-moonshot-demo"));
    assert_eq!(ms_base.as_deref(), Some("https://api.moonshot.cn/v1"));
    assert_eq!(ms_models.len(), 1);
    assert_eq!(ms_models[0].effort_levels, vec!["low", "high", "max"]);
    assert_eq!(ms_models[0].description.as_deref(), Some("上下文 1M"));

    let ms_bal_cny = json!({
        "code": 0,
        "status": true,
        "data": { "available_balance": 49.58, "voucher_balance": 46.58, "cash_balance": 3.0 }
    });
    let bal_snaps = acp::parse_moonshot_balance_json("kimi", &ms_bal_cny, "CNY");
    assert_eq!(bal_snaps.len(), 1);
    assert_eq!(bal_snaps[0].metric_kind, "balance");
    assert_eq!(bal_snaps[0].unit, "¥");
    assert_eq!(bal_snaps[0].value, Some(49.58));

    let bal_usd = acp::parse_moonshot_balance_json("kimi", &ms_bal_cny, "USD");
    assert_eq!(bal_usd[0].unit, "US$");
    assert_eq!(bal_usd[0].window_key, "USD");

    // 4. MiniMax coding_plan/remains 语义：usage_count 为剩余次数
    let mm_remains = json!({
        "base_resp": {"status_code": 0, "status_msg": "success"},
        "model_remains": [
            {
                "model_name": "MiniMax-M2.7",
                "current_interval_total_count": 1500,
                "current_interval_usage_count": 1407,
                "end_time": 1773914400000i64,
                "current_weekly_total_count": 10000,
                "current_weekly_usage_count": 7500,
                "weekly_remains_time": 86400000
            },
            {
                "model_name": "MiniMax-M2.5",
                "current_interval_total_count": 1500,
                "current_interval_usage_count": 1500
            }
        ]
    });
    let mm_snaps = acp::parse_minimax_quota_json("minimax", &mm_remains);
    assert_eq!(mm_snaps.len(), 2);
    assert_eq!(mm_snaps[0].window_label, "5h");
    assert_eq!(mm_snaps[0].value, Some(6.0));
    assert_eq!(mm_snaps[1].window_label, "每周");
    assert_eq!(mm_snaps[1].value, Some(25.0));

    // mmx 显式百分比兼容
    let mmx_json = json!({
        "windows": [
            {"label": "5h Rolling", "used_percent": 32},
            {"label": "Weekly", "remaining_percent": 60}
        ]
    });
    let mmx_snaps = acp::parse_minimax_quota_json("minimax", &mmx_json);
    assert_eq!(mmx_snaps.len(), 2);
    assert_eq!(mmx_snaps[0].window_label, "5h");
    assert_eq!(mmx_snaps[0].value, Some(32.0));
    assert_eq!(mmx_snaps[1].window_label, "每周");
    assert_eq!(mmx_snaps[1].value, Some(40.0));

    // 5. Pi RPC 模型/思考档位/用量/JSONL 解析
    assert_eq!(pi::map_effort_to_pi_level(Some("none")), Some("off"));
    assert_eq!(pi::map_effort_to_pi_level(Some("xhigh")), Some("xhigh"));
    assert_eq!(pi::map_effort_to_pi_level(None), None);
    assert_eq!(
        pi::split_pi_model_id("anthropic/claude-sonnet-4"),
        (Some("anthropic"), "claude-sonnet-4")
    );
    assert_eq!(pi::split_pi_model_id("plain-model"), (None, "plain-model"));

    let pi_models_resp = json!({
        "type": "response",
        "command": "get_available_models",
        "success": true,
        "data": {
            "models": [
                {
                    "provider": "anthropic",
                    "id": "claude-sonnet-4-5",
                    "name": "Claude Sonnet 4.5",
                    "reasoning": true,
                    "contextWindow": 200000
                },
                {
                    "provider": "openai",
                    "id": "gpt-4.1-mini",
                    "name": "GPT-4.1 Mini",
                    "reasoning": false
                }
            ]
        }
    });
    let pi_models = pi::parse_pi_models_response("pi", &pi_models_resp);
    assert_eq!(pi_models.len(), 2);
    assert_eq!(pi_models[0].id, "anthropic/claude-sonnet-4-5");
    assert!(pi_models[0].is_default);
    assert_eq!(pi_models[0].effort_levels.len(), 6);
    assert!(pi_models[1].effort_levels.is_empty());

    let pi_list_out = "provider   model              context  thinking\nanthropic  claude-sonnet-4-5  200k     yes\nopenai     gpt-4.1            128k     no\n";
    let pi_list_models = pi::parse_pi_list_models_output("pi", pi_list_out);
    assert_eq!(pi_list_models.len(), 2);
    assert_eq!(pi_list_models[0].id, "anthropic/claude-sonnet-4-5");
    assert_eq!(pi_list_models[0].effort_levels.len(), 6);
    assert!(pi_list_models[1].effort_levels.is_empty());

    let pi_usage = json!({
        "input": 1000,
        "output": 250,
        "cacheRead": 4000,
        "cacheWrite": 500,
        "totalTokens": 5750,
        "cost": {"total": 0.0125}
    });
    let norm = pi::normalize_pi_usage(&pi_usage).unwrap();
    assert_eq!(norm["inputTokens"], 1000);
    assert_eq!(norm["outputTokens"], 250);
    assert_eq!(norm["cacheReadInputTokens"], 4000);
    assert_eq!(norm["cacheCreationInputTokens"], 500);
    assert_eq!(norm["totalTokens"], 5750);
    assert_eq!(norm["totalCostUsd"], 0.0125);

    let pi_jsonl = r#"{"type":"session","id":"s1"}
{"type":"message","message":{"role":"assistant","usage":{"input":1000,"output":200,"cacheRead":3000,"totalTokens":4200,"cost":{"total":0.01}}}}
{"type":"message","message":{"role":"assistant","usage":{"input":500,"output":100,"cacheRead":1000,"totalTokens":1600,"cost":{"total":0.005}}}}
"#;
    let parsed_pi = parse_pi_session_jsonl(pi_jsonl).unwrap();
    assert_eq!(parsed_pi.total_tokens, 5800);
    assert_eq!(parsed_pi.cached_input_tokens, Some(4000));
    assert_eq!(parsed_pi.output_tokens, 300);

    // 6. 上下文压缩规则
    assert_eq!(CompactionRule::for_agent("kimi", None).rule_label, "Kimi Code 自动压缩");
    assert_eq!(CompactionRule::for_agent("minimax", None).native_slash_compact, true);
    assert_eq!(CompactionRule::for_agent("pi", None).rule_label, "Pi 原生压缩");
    assert_eq!(CompactionRule::for_agent("pi", None).native_slash_compact, true);
}

#[test]
fn codex_app_server_permissions_and_approval_responses_work() {
    let ws = std::path::Path::new("/tmp/perch-ws");
    let extra = vec![std::path::PathBuf::from("/tmp/perch-extra")];

    // 1. 四种权限模式映射
    let plan_cfg = codex::codex_permission_config("planning", "default", ws, &extra);
    assert_eq!(plan_cfg.sandbox, "read-only");
    assert_eq!(plan_cfg.approval_policy, "on-request");
    assert_eq!(plan_cfg.approvals_reviewer, "user");
    assert_eq!(plan_cfg.sandbox_policy["type"], "readOnly");

    let full_cfg = codex::codex_permission_config("implementing", "bypassPermissions", ws, &extra);
    assert_eq!(full_cfg.sandbox, "danger-full-access");
    assert_eq!(full_cfg.approval_policy, "never");
    assert_eq!(full_cfg.sandbox_policy["type"], "dangerFullAccess");

    let auto_cfg = codex::codex_permission_config("implementing", "acceptEdits", ws, &extra);
    assert_eq!(auto_cfg.sandbox, "workspace-write");
    assert_eq!(auto_cfg.approvals_reviewer, "auto_review");
    assert_eq!(auto_cfg.sandbox_policy["networkAccess"], true);
    assert_eq!(
        auto_cfg.sandbox_policy["writableRoots"],
        json!(["/tmp/perch-ws", "/tmp/perch-extra"])
    );

    let default_cfg = codex::codex_permission_config("implementing", "default", ws, &[]);
    assert_eq!(default_cfg.sandbox, "workspace-write");
    assert_eq!(default_cfg.approval_policy, "on-request");
    assert_eq!(default_cfg.approvals_reviewer, "user");

    // 2. 审批标题格式化
    assert!(codex::format_codex_approval_title(
        "item/commandExecution/requestApproval",
        &json!({ "command": "xcrun devicectl list devices" })
    )
    .contains("xcrun devicectl list devices"));
    assert!(codex::format_codex_approval_title(
        "item/fileChange/requestApproval",
        &json!({ "grantRoot": "/tmp/out" })
    )
    .contains("/tmp/out"));
    assert!(codex::format_codex_approval_title(
        "item/permissions/requestApproval",
        &json!({ "reason": "访问 USB 设备" })
    )
    .contains("访问 USB 设备"));
    assert!(codex::format_codex_approval_title(
        "mcpServer/elicitation/request",
        &json!({ "serverName": "iphone", "message": "允许读取设备列表" })
    )
    .contains("插件授权 (iphone)"));

    // 3. 5 类 ServerRequest 的 allow_once / allow_session / deny 响应
    assert_eq!(
        codex::build_codex_approval_response(
            "item/commandExecution/requestApproval",
            &json!({}),
            "allow_once"
        ),
        Some(json!({ "decision": "accept" }))
    );
    assert_eq!(
        codex::build_codex_approval_response(
            "item/commandExecution/requestApproval",
            &json!({}),
            "allow_session"
        ),
        Some(json!({ "decision": "acceptForSession" }))
    );
    assert_eq!(
        codex::build_codex_approval_response(
            "item/commandExecution/requestApproval",
            &json!({}),
            "deny"
        ),
        Some(json!({ "decision": "decline" }))
    );

    assert_eq!(
        codex::build_codex_approval_response(
            "item/fileChange/requestApproval",
            &json!({}),
            "allow_session"
        ),
        Some(json!({ "decision": "acceptForSession" }))
    );
    assert_eq!(
        codex::build_codex_approval_response(
            "item/fileChange/requestApproval",
            &json!({}),
            "deny"
        ),
        Some(json!({ "decision": "decline" }))
    );

    let req_perms = json!({ "permissions": { "network": { "enabled": true } } });
    assert_eq!(
        codex::build_codex_approval_response(
            "item/permissions/requestApproval",
            &req_perms,
            "allow_once"
        ),
        Some(json!({ "permissions": { "network": { "enabled": true } }, "scope": "turn" }))
    );
    assert_eq!(
        codex::build_codex_approval_response(
            "item/permissions/requestApproval",
            &req_perms,
            "allow_session"
        ),
        Some(json!({ "permissions": { "network": { "enabled": true } }, "scope": "session" }))
    );
    assert_eq!(
        codex::build_codex_approval_response(
            "item/permissions/requestApproval",
            &req_perms,
            "deny"
        ),
        Some(json!({ "permissions": {} }))
    );

    assert_eq!(
        codex::build_codex_approval_response(
            "mcpServer/elicitation/request",
            &json!({}),
            "allow_once"
        ),
        Some(json!({ "action": "accept", "content": {} }))
    );
    assert_eq!(
        codex::build_codex_approval_response(
            "mcpServer/elicitation/request",
            &json!({}),
            "deny"
        ),
        Some(json!({ "action": "decline" }))
    );

    assert_eq!(
        codex::build_codex_approval_response("execCommandApproval", &json!({}), "allow_once"),
        Some(json!({ "decision": "approved" }))
    );
    assert_eq!(
        codex::build_codex_approval_response("applyPatchApproval", &json!({}), "allow_session"),
        Some(json!({ "decision": "approved_for_session" }))
    );
    assert_eq!(
        codex::build_codex_approval_response("execCommandApproval", &json!({}), "deny"),
        Some(json!({ "decision": "denied" }))
    );
    assert_eq!(
        codex::build_codex_approval_response("unknown/method", &json!({}), "allow_once"),
        None
    );
}

#[test]
fn all_engines_forward_permissions_and_native_capabilities() {
    use super::engines::pi;

    // 1. Claude & Grok 权限参数映射
    assert_eq!(
        stream_json::claude_permission_args("planning", "default"),
        vec!["--permission-mode", "plan"]
    );
    assert_eq!(
        stream_json::claude_permission_args("implementing", "default"),
        vec!["--permission-mode", "manual"]
    );
    assert_eq!(
        stream_json::claude_permission_args("implementing", "acceptEdits"),
        vec!["--permission-mode", "acceptEdits"]
    );
    assert_eq!(
        stream_json::claude_permission_args("implementing", "bypassPermissions"),
        vec![
            "--permission-mode",
            "bypassPermissions",
            "--dangerously-skip-permissions"
        ]
    );
    assert_eq!(
        stream_json::grok_permission_args("implementing", "acceptEdits"),
        vec!["--permission-mode", "auto"]
    );
    assert_eq!(
        stream_json::grok_permission_args("implementing", "bypassPermissions"),
        vec!["--permission-mode", "bypassPermissions", "--always-approve"]
    );

    // 2. Claude control_request 格式化与 control_response 回包
    let claude_req = json!({
        "subtype": "can_use_tool",
        "tool_name": "Bash",
        "input": { "command": "xcrun devicectl list devices" },
        "decision_reason": "需要访问本机连接设备",
        "permission_suggestions": [{ "type": "addRules", "behavior": "allow" }]
    });
    let (c_title, c_detail) = stream_json::format_claude_permission_request(&claude_req);
    assert!(c_title.contains("xcrun devicectl list devices"));
    assert_eq!(c_detail["toolName"], "Bash");
    assert_eq!(c_detail["command"], "xcrun devicectl list devices");
    assert_eq!(c_detail["reason"], "需要访问本机连接设备");

    let c_allow_once =
        stream_json::build_claude_control_response("req-1", &claude_req, "allow_once");
    assert_eq!(c_allow_once["type"], "control_response");
    assert_eq!(c_allow_once["response"]["subtype"], "success");
    assert_eq!(c_allow_once["response"]["request_id"], "req-1");
    assert_eq!(c_allow_once["response"]["response"]["behavior"], "allow");
    assert_eq!(
        c_allow_once["response"]["response"]["updatedInput"],
        json!({ "command": "xcrun devicectl list devices" })
    );
    assert!(c_allow_once["response"]["response"]
        .get("updatedPermissions")
        .is_none());

    let c_allow_session =
        stream_json::build_claude_control_response("req-2", &claude_req, "allow_session");
    assert_eq!(
        c_allow_session["response"]["response"]["updatedPermissions"],
        json!([{ "type": "addRules", "behavior": "allow" }])
    );

    let c_deny = stream_json::build_claude_control_response("req-3", &claude_req, "deny");
    assert_eq!(c_deny["response"]["response"]["behavior"], "deny");

    let c_unknown = stream_json::build_claude_control_response(
        "req-4",
        &json!({ "subtype": "other" }),
        "allow_once",
    );
    assert_eq!(c_unknown["response"]["subtype"], "error");

    // 3. ACP 命令参数与权限格式化
    let extra_dirs = vec![std::path::PathBuf::from("/tmp/shared")];
    assert_eq!(
        acp::acp_command_args("dsh", "implementing", "bypassPermissions", &extra_dirs),
        vec!["--profile", "acp"]
    );
    assert_eq!(
        acp::acp_command_args("antigravity", "implementing", "bypassPermissions", &extra_dirs),
        vec!["acp", "--add-dir", "/tmp/shared", "--dangerously-skip-permissions"]
    );
    assert_eq!(
        acp::acp_command_args("antigravity", "planning", "bypassPermissions", &extra_dirs),
        vec!["acp", "--add-dir", "/tmp/shared"]
    );
    assert_eq!(
        acp::acp_command_args("kimi", "implementing", "default", &extra_dirs),
        vec!["acp"]
    );

    let (acp_title, acp_detail) = acp::format_acp_permission_request(&json!({
        "toolCall": {
            "kind": "execute",
            "title": "运行设备检查",
            "rawInput": { "command": "idevice_id -l" }
        },
        "reason": "读取已连接 iPhone"
    }));
    assert_eq!(acp_title, "运行设备检查");
    assert_eq!(acp_detail["kind"], "execute");
    assert_eq!(acp_detail["command"], "idevice_id -l");
    assert_eq!(acp_detail["reason"], "读取已连接 iPhone");

    // 4. Pi extension_ui_request 回复
    let pi_confirm = json!({ "type": "extension_ui_request", "id": "ui-1", "method": "confirm" });
    assert_eq!(
        pi::build_pi_extension_ui_response(&pi_confirm, Some("allow_once")),
        Some(json!({ "type": "extension_ui_response", "id": "ui-1", "confirmed": true }))
    );
    assert_eq!(
        pi::build_pi_extension_ui_response(&pi_confirm, Some("deny")),
        Some(json!({ "type": "extension_ui_response", "id": "ui-1", "confirmed": false }))
    );
    let pi_select = json!({ "type": "extension_ui_request", "id": "ui-2", "method": "select" });
    assert_eq!(
        pi::build_pi_extension_ui_response(&pi_select, None),
        Some(json!({ "type": "extension_ui_response", "id": "ui-2", "cancelled": true }))
    );
    let pi_notify = json!({ "type": "extension_ui_request", "id": "ui-3", "method": "notify" });
    assert_eq!(pi::build_pi_extension_ui_response(&pi_notify, None), None);
}

#[test]
fn git_snapshot_and_file_diff_capture_stats_and_reject_traversal() {
    use super::context::{capture_git_snapshot, read_git_file_diff};
    use std::process::Command;

    let dir = tempfile::tempdir().expect("tempdir");
    let run = |args: &[&str]| {
        let out = Command::new("git")
            .arg("-C")
            .arg(dir.path())
            .args(args)
            .output()
            .expect("run git");
        assert!(out.status.success(), "git {:?} failed: {}", args, String::from_utf8_lossy(&out.stderr));
    };

    run(&["init", "-b", "main"]);
    run(&["config", "user.email", "test@perch.local"]);
    run(&["config", "user.name", "Perch Test"]);
    let tracked = dir.path().join("src").join("demo.ts");
    std::fs::create_dir_all(tracked.parent().unwrap()).unwrap();
    std::fs::write(&tracked, "const a = 1;\nconst b = 2;\n").unwrap();
    run(&["add", "."]);
    run(&["commit", "-m", "init"]);

    // 修改已跟踪文件 + 新增未跟踪文件
    std::fs::write(&tracked, "const a = 10;\nconst b = 2;\nconst c = 3;\n").unwrap();
    let untracked = dir.path().join("notes.md");
    std::fs::write(&untracked, "# hello\nworld\n").unwrap();

    let snap = capture_git_snapshot(dir.path());
    assert!(snap.is_git);
    assert_eq!(snap.branch.as_deref(), Some("main"));
    assert_eq!(snap.files.len(), 2);

    let demo = snap.files.iter().find(|f| f.path == "src/demo.ts").expect("demo.ts");
    assert_eq!(demo.status, "modified");
    assert_eq!(demo.additions, 2);
    assert_eq!(demo.deletions, 1);

    let notes = snap.files.iter().find(|f| f.path == "notes.md").expect("notes.md");
    assert_eq!(notes.status, "untracked");
    assert_eq!(notes.additions, 2);
    assert_eq!(notes.deletions, 0);

    assert_eq!(snap.total_additions, 4);
    assert_eq!(snap.total_deletions, 1);

    let demo_diff = read_git_file_diff(dir.path(), "src/demo.ts").expect("demo diff");
    assert_eq!(demo_diff.additions, 2);
    assert_eq!(demo_diff.deletions, 1);
    assert!(demo_diff.diff.contains("-const a = 1;"));
    assert!(demo_diff.diff.contains("+const a = 10;"));
    assert!(demo_diff.diff.contains("+const c = 3;"));

    let notes_diff = read_git_file_diff(dir.path(), "notes.md").expect("notes diff");
    assert_eq!(notes_diff.status, "untracked");
    assert_eq!(notes_diff.additions, 2);
    assert!(notes_diff.diff.contains("+# hello"));

    assert!(read_git_file_diff(dir.path(), "../etc/passwd").is_err());
    assert!(read_git_file_diff(dir.path(), "/etc/passwd").is_err());
}

#[test]
fn fresh_direct_prompt_passthrough_and_plugin_elicitation_responses() {
    let empty_git = AgentHubGitSnapshot {
        is_git: true,
        branch: Some("main".into()),
        head: Some("abc123".into()),
        status_short: "M a.rs".into(),
        diff_stat: "1 file changed".into(),
        files: Vec::new(),
        total_additions: 0,
        total_deletions: 0,
    };
    let direct = build_dispatch_prompt(
        "conv-direct",
        "安装 app",
        &[],
        None,
        0,
        &empty_git,
        &[],
        &[],
        "打包安装最新版的 app 到我手机",
        "codex",
        "codex",
        Some("gpt-6.3-astra"),
        0,
        false,
        "direct",
    );
    assert!(!direct.is_resume);
    assert_eq!(direct.prompt, "打包安装最新版的 app 到我手机");
    assert_eq!(direct.handoff_json["mode"], "direct");

    let resume_clean = build_dispatch_prompt(
        "conv-direct",
        "安装 app",
        &[],
        None,
        0,
        &empty_git,
        &[],
        &[],
        "继续验证启动",
        "codex",
        "codex",
        Some("gpt-6.3-astra"),
        2,
        true,
        "direct",
    );
    assert!(resume_clean.is_resume);
    assert_eq!(resume_clean.prompt, "继续验证启动");

    // Codex URL mode elicitation 不带 content
    assert_eq!(
        codex::build_codex_approval_response(
            "mcpServer/elicitation/request",
            &json!({ "mode": "url", "url": "https://example.com/auth" }),
            "allow_once"
        ),
        Some(json!({ "action": "accept" }))
    );
    // Codex form mode 带默认值及 session 持久化
    assert_eq!(
        codex::build_codex_approval_response(
            "mcpServer/elicitation/request",
            &json!({
                "mode": "form",
                "requestedSchema": {
                    "properties": { "confirm": { "default": true } }
                },
                "_meta": {
                    "codex_approval_kind": "mcp_tool_call",
                    "persist": ["session"]
                }
            }),
            "allow_session"
        ),
        Some(json!({
            "action": "accept",
            "content": { "confirm": true },
            "_meta": { "persist": "session" }
        }))
    );
    // Codex item/tool/requestUserInput
    let ui_params = json!({
        "questions": [
            {
                "id": "q1",
                "question": "选择安装方式",
                "options": [{ "label": "覆盖安装" }, { "label": "取消" }]
            }
        ]
    });
    assert!(codex::format_codex_approval_title("item/tool/requestUserInput", &ui_params)
        .contains("选择安装方式"));
    assert_eq!(
        codex::build_codex_approval_response("item/tool/requestUserInput", &ui_params, "allow_once"),
        Some(json!({ "answers": { "q1": { "answers": ["覆盖安装"] } } }))
    );
    assert_eq!(
        codex::build_codex_approval_response("item/tool/requestUserInput", &ui_params, "deny"),
        Some(json!({ "answers": {} }))
    );

    // Claude hook_callback & elicitation
    let hook_resp = stream_json::build_claude_control_response(
        "h1",
        &json!({ "subtype": "hook_callback" }),
        "allow_once",
    );
    assert_eq!(hook_resp["response"]["subtype"], "success");
    assert_eq!(hook_resp["response"]["response"]["continue"], true);

    let elicit_resp = stream_json::build_claude_control_response(
        "e1",
        &json!({
            "subtype": "elicitation",
            "requested_schema": {
                "properties": { "region": { "default": "cn" } }
            }
        }),
        "allow_once",
    );
    assert_eq!(elicit_resp["response"]["response"]["action"], "accept");
    assert_eq!(elicit_resp["response"]["response"]["content"]["region"], "cn");
}

#[test]
fn sidebar_permission_snapshot_only_contains_live_requests() {
    use std::time::Duration;
    let manager = super::AgentHubManager::default();
    for id in ["a", "b"] {
        manager.try_register_run(super::ActiveRunHandle {
            run_id: format!("run-{id}"),
            conversation_id: id.into(),
            workspace_lock_key: None,
            cancelled: Arc::new(AtomicBool::new(false)),
            pid: Arc::new(std::sync::atomic::AtomicU32::new(0)),
        }).unwrap();
    }
    let request = |id: &str| PendingPermission {
        run_id: format!("run-{id}"),
        request_id: format!("run-{id}:1"),
        title: "请求权限".into(),
        detail: json!({"toolName":"demo"}),
    };
    let timeout = Duration::from_secs(1);
    let decision = manager.wait_permission(request("a"), timeout, || {
        let cancelled = manager.wait_permission(request("b"), timeout, || {
            let snapshot = manager.pending_permissions();
            assert_eq!(snapshot["a"].request_id, "run-a:1");
            assert_eq!(snapshot["b"].detail["toolName"], "demo");
            assert!(manager.cancel_run("run-b").unwrap());
        });
        assert_eq!(cancelled, "deny");
        assert_eq!(manager.pending_permissions().len(), 1);
        assert!(manager.respond_permission("run-a:1", "allow_once").unwrap());
    });
    assert_eq!(decision, "allow_once");
    assert!(!manager.respond_permission("run-a:1", "deny").unwrap());
    assert!(manager.pending_permissions().is_empty());
    assert_eq!(manager.wait_permission(request("a"), Duration::ZERO, || {}), "deny");
    assert!(manager.pending_permissions().is_empty());
}

#[test]
fn sidebar_prompt_tracks_only_the_last_assistant_turn() {
    let dir = tempfile::tempdir().unwrap();
    let ws = tempfile::tempdir().unwrap();
    let store = Store::open_at(dir.path().to_path_buf()).unwrap();
    let project = store::upsert_project(&store, ws.path().to_str().unwrap(), None, None).unwrap();
    let conv = store::create_conversation(
        &store, &project.id, "选项", None, None, None, None, None, None, None, None, None, None, None,
    ).unwrap();
    let latest = || store::latest_prompt_source(&store, &conv.id).unwrap();
    assert!(latest().is_none());
    let append = |role, run, content| {
        store::append_message(&store, &conv.id, role, None, None, run, content, "text", json!({})).unwrap()
    };
    append("user", None, "开始");
    let question = json!({"name":"question","detail":{"questions":[{"title":"选哪个"}]}});
    store::append_event(&store, &conv.id, Some("run"), None, "tool.started", question.clone()).unwrap();
    store::append_event(&store, &conv.id, Some("run"), None, "tool.updated", json!({"name":"bash"})).unwrap();
    let msg = append("assistant", Some("run"), "请选择");
    let source = latest().unwrap();
    assert_eq!(source.id, msg.id);
    assert_eq!(source.tool_payloads, vec![question]);
    append("user", None, "第二个");
    assert!(latest().is_none());
    append("assistant", Some("next"), "完成");
    assert!(latest().unwrap().tool_payloads.is_empty());
}

#[test]
fn codex_subagent_thread_isolation_and_labels_work_properly() {
    use super::engines::format_tool_label;
    use std::collections::HashMap;

    assert!(codex::codex_notification_matches_thread(
        &json!({ "threadId": "main-thread" }),
        Some("main-thread")
    ));
    assert!(!codex::codex_notification_matches_thread(
        &json!({ "threadId": "sub-sagan" }),
        Some("main-thread")
    ));
    assert!(codex::codex_notification_matches_thread(
        &json!({}),
        Some("main-thread")
    ));

    let mut map: HashMap<String, codex::CodexSubagentMeta> = HashMap::new();
    codex::record_codex_thread_started(
        &mut map,
        &json!({
            "thread": {
                "id": "th-sagan",
                "agentNickname": "Sagan",
                "agentRole": "researcher",
                "model": "gpt-6.3-astra",
                "source": {
                    "subAgent": {
                        "thread_spawn": {
                            "agent_nickname": "Sagan",
                            "agent_path": "/root/sagan"
                        }
                    }
                }
            }
        }),
    );

    let enriched_collab = codex::enrich_codex_subagent_item(
        &json!({
            "id": "col-1",
            "type": "collabAgentToolCall",
            "tool": "spawnAgent",
            "receiverThreadIds": ["th-sagan"],
            "agentsStates": {
                "th-sagan": { "status": "running", "message": "检查附件接口" }
            }
        }),
        &mut map,
    );
    assert_eq!(enriched_collab["_perchSubagents"][0]["nickname"], "Sagan");
    assert_eq!(
        format_tool_label("collab_agent_tool_call", &enriched_collab),
        "启动子代理: Sagan"
    );

    let enriched_act = codex::enrich_codex_subagent_item(
        &json!({
            "id": "act-1",
            "type": "subAgentActivity",
            "agentThreadId": "th-sagan",
            "agentPath": "/root/sagan",
            "kind": "completed"
        }),
        &mut map,
    );
    assert_eq!(
        format_tool_label("sub_agent_activity", &enriched_act),
        "Sagan 已完成"
    );

    assert_eq!(
        format_tool_label(
            "Agent",
            &json!({ "input": { "subagent_type": "Explore", "description": "查找登录代码" } })
        ),
        "子代理: Explore"
    );
    assert_eq!(
        format_tool_label(
            "invoke_subagent",
            &json!({ "input": { "Role": "Codebase Researcher" } })
        ),
        "子代理: Codebase Researcher"
    );
}
