use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{mpsc, Arc, Mutex};

use super::engines::kill_process_group;

#[derive(Clone)]
pub struct ActiveRunHandle {
    pub run_id: String,
    pub conversation_id: String,
    pub workspace_lock_key: Option<PathBuf>,
    pub cancelled: Arc<AtomicBool>,
    pub pid: Arc<AtomicU32>,
}

#[derive(Default)]
struct InnerState {
    /// 以 conversation_id 为键的活跃运行
    by_conversation: HashMap<String, ActiveRunHandle>,
    /// 以 run_id 为键的活跃运行
    by_run: HashMap<String, ActiveRunHandle>,
    // 仅保留正在生成的正文，用于切换会话及移动端重连。完成后以消息表为准。
    live_text: HashMap<String, (i64, String)>,
    /// 内存单写者工作树锁：canonical_root -> run_id
    workspace_writers: HashMap<PathBuf, String>,
    /// 一次性权限审批等待通道：request_id -> Sender<decision>
    pending_permissions: HashMap<String, mpsc::Sender<String>>,
}

#[derive(Clone, Default)]
pub struct AgentHubManager {
    inner: Arc<Mutex<InnerState>>,
}

impl AgentHubManager {
    // 序号只在一次运行中递增。客户端按序号拼接，保留连续相同的文字。
    pub fn append_delta(&self, run: &str, delta: &str) -> i64 {
        let Ok(mut guard) = self.inner.lock() else { return 0 };
        if !guard.by_run.contains_key(run) { return 0; }
        let (seq, text) = guard.live_text.entry(run.to_owned()).or_default();
        *seq += 1;
        if text.len() + delta.len() <= 1024 * 1024 {
            text.push_str(delta);
        }
        *seq
    }

    pub fn live_snapshot(&self, conversation: &str) -> (Option<String>, i64, String) {
        let Ok(guard) = self.inner.lock() else { return Default::default() };
        let Some(handle) = guard.by_conversation.get(conversation) else { return Default::default() };
        let (seq, text) = guard.live_text.get(&handle.run_id).cloned().unwrap_or_default();
        (Some(handle.run_id.clone()), seq, text)
    }

    pub fn try_register_run(
        &self,
        handle: ActiveRunHandle,
    ) -> Result<(), String> {
        let mut guard = self.inner.lock().map_err(|e| e.to_string())?;
        if guard.by_conversation.contains_key(&handle.conversation_id) {
            return Err("当前会话已有任务正在执行，请先停止或等待完成".into());
        }
        if let Some(ref key) = handle.workspace_lock_key {
            if let Some(owner) = guard.workspace_writers.get(key) {
                return Err(format!(
                    "同一工作树已有写入任务执行中（run: {owner}），请等待完成或切换至只读规划模式"
                ));
            }
            guard
                .workspace_writers
                .insert(key.clone(), handle.run_id.clone());
        }
        guard
            .by_conversation
            .insert(handle.conversation_id.clone(), handle.clone());
        guard.by_run.insert(handle.run_id.clone(), handle);
        Ok(())
    }

    pub fn release_run(&self, run_id: &str) {
        if let Ok(mut guard) = self.inner.lock() {
            if let Some(handle) = guard.by_run.remove(run_id) {
                guard.live_text.remove(run_id);
                guard.by_conversation.remove(&handle.conversation_id);
                if let Some(ref key) = handle.workspace_lock_key {
                    if guard.workspace_writers.get(key).map(String::as_str) == Some(run_id) {
                        guard.workspace_writers.remove(key);
                    }
                }
            }
        }
    }

    pub fn active_run_id_for_conversation(&self, conversation_id: &str) -> Option<String> {
        self.inner
            .lock()
            .ok()?
            .by_conversation
            .get(conversation_id)
            .map(|h| h.run_id.clone())
    }

    pub fn active_run_count(&self) -> usize {
        self.inner
            .lock()
            .map(|g| g.by_run.len())
            .unwrap_or(0)
    }

    pub fn cancel_run(&self, run_id: &str) -> Result<bool, String> {
        let handle = {
            let guard = self.inner.lock().map_err(|e| e.to_string())?;
            guard.by_run.get(run_id).cloned()
        };
        let Some(handle) = handle else {
            return Ok(false);
        };
        handle.cancelled.store(true, Ordering::SeqCst);
        let pid = handle.pid.load(Ordering::SeqCst);
        if pid > 0 {
            kill_process_group(pid);
        }
        Ok(true)
    }

    pub fn wait_permission(&self, request_id: &str, timeout: std::time::Duration) -> String {
        let (tx, rx) = mpsc::channel::<String>();
        if let Ok(mut guard) = self.inner.lock() {
            guard.pending_permissions.insert(request_id.to_string(), tx);
        }
        let result = rx
            .recv_timeout(timeout)
            .unwrap_or_else(|_| "deny".to_string());
        if let Ok(mut guard) = self.inner.lock() {
            guard.pending_permissions.remove(request_id);
        }
        result
    }

    pub fn respond_permission(&self, request_id: &str, decision: &str) -> Result<bool, String> {
        let sender = {
            let mut guard = self.inner.lock().map_err(|e| e.to_string())?;
            guard.pending_permissions.remove(request_id)
        };
        if let Some(tx) = sender {
            let _ = tx.send(decision.to_string());
            Ok(true)
        } else {
            Ok(false)
        }
    }

    /// 应用退出时终止全部由 Agent Hub 启动的原生 CLI 子进程组。
    pub fn shutdown_all(&self) {
        let handles: Vec<ActiveRunHandle> = match self.inner.lock() {
            Ok(mut guard) => {
                for (_, tx) in guard.pending_permissions.drain() {
                    let _ = tx.send("deny".to_string());
                }
                guard.by_run.values().cloned().collect()
            }
            Err(_) => return,
        };
        for h in handles {
            h.cancelled.store(true, Ordering::SeqCst);
            let pid = h.pid.load(Ordering::SeqCst);
            if pid > 0 {
                kill_process_group(pid);
            }
        }
    }
}
