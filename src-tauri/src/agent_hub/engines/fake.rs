use std::sync::atomic::Ordering;

use serde_json::json;

use super::{EngineCallbacks, EngineTurnRequest, EngineTurnResult};

/// 零模型费用确定性模拟器，专供单测、集成与状态机验证。
#[allow(dead_code)]
pub fn run_fake_turn(req: &EngineTurnRequest, cb: &dyn EngineCallbacks) -> EngineTurnResult {
    let mut res = EngineTurnResult::default();
    let sid = req
        .resume_session_id
        .clone()
        .unwrap_or_else(|| format!("fake-{}-{}", req.agent_type, uuid::Uuid::now_v7()));
    res.native_session_id = Some(sid.clone());
    cb.on_native_session(&sid);
    cb.on_activity("正在思考…");
    cb.on_thinking("先检查工作区与输入上下文。");
    cb.on_tool(
        "started",
        "fake_inspect",
        &json!({"workspace": req.workspace_path.to_string_lossy()}),
        Some("fake:tool:1"),
    );
    if req.cancelled.load(Ordering::SeqCst) {
        res.cancelled = true;
        return res;
    }
    let reply = format!(
        "[fake:{}|resume={}] 已收到 {} 字符输入。",
        req.agent_type,
        req.resume_session_id.is_some(),
        req.prompt.chars().count()
    );
    cb.on_delta(&reply);
    cb.on_tool(
        "completed",
        "fake_inspect",
        &json!({"ok": true}),
        Some("fake:tool:done:1"),
    );
    res.final_text = reply;
    res.thinking_text = "先检查工作区与输入上下文。".into();
    res.actual_model = req.model_id.clone().or_else(|| Some("fake-model".into()));
    res.usage_json = Some(json!({"inputTokens": 120, "outputTokens": 48}));
    res
}
