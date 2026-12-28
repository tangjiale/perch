pub mod acp;
pub mod codex;
pub mod fake;
pub mod stream_json;

use std::sync::atomic::AtomicBool;
use std::sync::Arc;

use serde_json::Value;

#[derive(Debug, Clone, Default)]
pub struct EngineTurnResult {
    pub native_session_id: Option<String>,
    pub native_turn_id: Option<String>,
    pub final_text: String,
    pub actual_model: Option<String>,
    pub usage_json: Option<Value>,
    pub error_code: Option<String>,
    pub error_message: Option<String>,
    pub cancelled: bool,
}

#[derive(Clone)]
pub struct EngineTurnRequest {
    #[allow(dead_code)]
    pub run_id: String,
    #[allow(dead_code)]
    pub conversation_id: String,
    pub connection_id: String,
    pub agent_type: String,
    pub binary_path: std::path::PathBuf,
    pub workspace_path: std::path::PathBuf,
    pub additional_dirs: Vec<std::path::PathBuf>,
    pub prompt: String,
    pub resume_session_id: Option<String>,
    pub model_id: Option<String>,
    pub effort: Option<String>,
    #[allow(dead_code)]
    pub fast_mode: bool,
    pub permission_mode: String,
    pub stage: String,
    pub cancelled: Arc<AtomicBool>,
}

pub trait EngineCallbacks: Send + Sync {
    fn on_process_started(&self, pid: u32);
    fn on_delta(&self, text: &str);
    fn on_tool(&self, phase: &str, name: &str, detail: &Value, dedup_key: Option<&str>);
    fn on_status(&self, status: &str);
    fn on_permission(&self, request_id: &str, title: &str, detail: &Value) -> String;
    fn on_native_session(&self, session_id: &str);
}

#[cfg(unix)]
pub fn kill_process_group(pid: u32) {
    // 使用负数 PID 终止由 process_group(0) 创建的整个进程组，防止子孙进程残留。
    if pid > 0 {
        unsafe {
            libc::killpg(pid as libc::pid_t, libc::SIGTERM);
        }
    }
}

#[cfg(not(unix))]
pub fn kill_process_group(_pid: u32) {}

#[cfg(unix)]
pub fn configure_process_group(cmd: &mut std::process::Command) {
    use std::os::unix::process::CommandExt;
    cmd.process_group(0);
}

#[cfg(not(unix))]
pub fn configure_process_group(_cmd: &mut std::process::Command) {}
