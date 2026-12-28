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
    assert!(conns
        .iter()
        .any(|c| c.id == "glm_coding_plan" && c.kind == "usage_only"));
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
        },
    )
    .unwrap();
    assert!(saved_prefs.show_in_global_statusbar);
    assert_eq!(saved_prefs.auto_refresh_minutes, 15);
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
        },
    )
    .unwrap();
    assert_eq!(saved_prefs2.auto_refresh_minutes, 30);
    assert_eq!(saved_prefs2.default_connection_id.as_deref(), Some("codex"));
    assert_eq!(saved_prefs2.default_model_id.as_deref(), Some("gpt-6.3-astra"));
    assert!(saved_prefs2.default_fast_mode);
    assert_eq!(saved_prefs2.default_exec_connection_id.as_deref(), Some("claude"));
    assert_eq!(saved_prefs2.default_exec_model_id.as_deref(), Some("claude-sonnet-4"));
    assert!(saved_prefs2.default_auto_handoff);
    assert_eq!(store::read_usage_preferences(&store), saved_prefs2);

    let proj = store::upsert_project(&store, ws.path().to_str().unwrap(), Some("demo"), None).unwrap();
    let conv = store::create_conversation(&store, &proj.id, "功能开发", Some("实现收藏"), Some("direct"), Some("codex"), None, Some("high"), Some(true), Some("claude"), Some("claude-sonnet-4"), Some("medium"), Some(false), Some(true)).unwrap();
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
