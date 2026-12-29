use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
#[cfg(not(target_os = "windows"))]
use std::sync::OnceLock;
use std::time::{Duration, Instant};

#[cfg(unix)]
use std::os::unix::fs::PermissionsExt;

#[cfg(unix)]
fn is_executable(path: &Path) -> bool {
    path.is_file() && std::fs::metadata(path)
        .map(|meta| meta.permissions().mode() & 0o111 != 0)
        .unwrap_or(false)
}

#[cfg(not(unix))]
fn is_executable(path: &Path) -> bool {
    path.is_file()
}

fn push_unique(out: &mut Vec<PathBuf>, seen: &mut HashSet<PathBuf>, path: PathBuf) {
    if path.as_os_str().is_empty() || !path.is_dir() {
        return;
    }
    if seen.insert(path.clone()) {
        out.push(path);
    }
}

#[cfg(not(target_os = "windows"))]
fn read_login_shell_path() -> Option<String> {
    static CACHED_LOGIN_PATH: OnceLock<Option<String>> = OnceLock::new();
    CACHED_LOGIN_PATH
        .get_or_init(|| {
            let shell = std::env::var("SHELL").unwrap_or_else(|_| "/bin/zsh".to_string());
            if !Path::new(&shell).is_file() {
                return None;
            }
            let mut child = Command::new(&shell)
                .args(["-lc", "printf '%s' \"$PATH\""])
                .stdin(Stdio::null())
                .stdout(Stdio::piped())
                .stderr(Stdio::null())
                .spawn()
                .ok()?;
            let deadline = Instant::now() + Duration::from_secs(3);
            loop {
                if let Ok(Some(status)) = child.try_wait() {
                    if !status.success() {
                        return None;
                    }
                    let out = child.wait_with_output().ok()?;
                    let text = String::from_utf8_lossy(&out.stdout).trim().to_string();
                    return (!text.is_empty()).then_some(text);
                }
                if Instant::now() >= deadline {
                    let _ = child.kill();
                    let _ = child.wait();
                    return None;
                }
                std::thread::sleep(Duration::from_millis(20));
            }
        })
        .clone()
}

/// 探测 macOS GUI / nvm / Homebrew 等目录，解决双击启动 `.app` 缺少用户 PATH 的问题。
pub fn discover_search_paths() -> Vec<PathBuf> {
    let mut out = Vec::new();
    let mut seen = HashSet::new();

    if let Ok(current) = std::env::var("PATH") {
        for p in std::env::split_paths(&current) {
            push_unique(&mut out, &mut seen, p);
        }
    }

    #[cfg(not(target_os = "windows"))]
    {
        if let Some(login_path) = read_login_shell_path() {
            for p in std::env::split_paths(&login_path) {
                push_unique(&mut out, &mut seen, p);
            }
        }
        push_unique(&mut out, &mut seen, PathBuf::from("/opt/homebrew/bin"));
        push_unique(&mut out, &mut seen, PathBuf::from("/usr/local/bin"));
        if let Some(home) = dirs::home_dir() {
            push_unique(&mut out, &mut seen, home.join(".local/bin"));
            push_unique(&mut out, &mut seen, home.join(".opencode/bin"));
            push_unique(&mut out, &mut seen, home.join(".grok/bin"));
            push_unique(&mut out, &mut seen, home.join(".kimi/bin"));
            push_unique(&mut out, &mut seen, home.join(".kimi-code/bin"));
            push_unique(&mut out, &mut seen, home.join(".npm-global/bin"));
            push_unique(&mut out, &mut seen, home.join(".volta/bin"));
            push_unique(&mut out, &mut seen, home.join(".fnm/aliases/default/bin"));
            push_unique(&mut out, &mut seen, home.join(".cargo/bin"));
            // 按版本号字典序倒序扫描 nvm Node 目录，优先新版本。
            let nvm_dir = home.join(".nvm/versions/node");
            if let Ok(entries) = std::fs::read_dir(nvm_dir) {
                let mut versions: Vec<PathBuf> = entries
                    .filter_map(|e| e.ok().map(|x| x.path().join("bin")))
                    .filter(|p| p.is_dir())
                    .collect();
                versions.sort_by(|a, b| b.cmp(a));
                for p in versions {
                    push_unique(&mut out, &mut seen, p);
                }
            }
        }
    }

    #[cfg(target_os = "windows")]
    {
        if let Some(home) = dirs::home_dir() {
            push_unique(&mut out, &mut seen, home.join(".local").join("bin"));
            push_unique(&mut out, &mut seen, home.join(".opencode").join("bin"));
            push_unique(&mut out, &mut seen, home.join(".kimi").join("bin"));
            push_unique(&mut out, &mut seen, home.join(".cargo").join("bin"));
        }
        if let Ok(appdata) = std::env::var("APPDATA") {
            push_unique(&mut out, &mut seen, PathBuf::from(appdata).join("npm"));
        }
    }

    out
}

pub fn resolve_binary(name: &str, override_path: Option<&str>) -> Option<PathBuf> {
    if let Some(custom) = override_path.map(str::trim).filter(|s| !s.is_empty()) {
        let p = PathBuf::from(custom);
        if is_executable(&p) {
            return Some(p);
        }
        return None;
    }
    let candidates: Vec<String> = {
        #[cfg(target_os = "windows")]
        {
            vec![
                format!("{name}.cmd"),
                format!("{name}.exe"),
                name.to_string(),
            ]
        }
        #[cfg(not(target_os = "windows"))]
        {
            vec![name.to_string()]
        }
    };
    for dir in discover_search_paths() {
        for candidate in &candidates {
            let full = dir.join(candidate);
            if is_executable(&full) {
                return Some(full);
            }
        }
    }
    None
}

/// 构造注入给子进程的 PATH，确保 Node/nvm 脚本能找到同目录的 `node` 运行时。
pub fn build_child_path(binary: &Path) -> String {
    let mut dirs_list = Vec::new();
    let mut seen = HashSet::new();
    if let Some(parent) = binary.parent() {
        if seen.insert(parent.to_path_buf()) {
            dirs_list.push(parent.to_path_buf());
        }
    }
    for d in discover_search_paths() {
        if seen.insert(d.clone()) {
            dirs_list.push(d);
        }
    }
    std::env::join_paths(dirs_list)
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|_| std::env::var("PATH").unwrap_or_default())
}

/// 仅执行 `--version` 只读命令，绝不触发模型推理请求。
pub fn probe_version(binary: &Path) -> Option<String> {
    let mut cmd = Command::new(binary);
    cmd.arg("--version")
        .env("PATH", build_child_path(binary))
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = cmd.spawn().ok()?;
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        if let Ok(Some(_)) = child.try_wait() {
            let out = child.wait_with_output().ok()?;
            let stdout = String::from_utf8_lossy(&out.stdout);
            let stderr = String::from_utf8_lossy(&out.stderr);
            let line = stdout
                .lines()
                .chain(stderr.lines())
                .map(str::trim)
                .find(|l| !l.is_empty())?;
            return Some(line.chars().take(120).collect());
        }
        if Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            return None;
        }
        std::thread::sleep(Duration::from_millis(25));
    }
}

pub fn binary_name_for_agent(agent_type: &str) -> Option<&'static str> {
    match agent_type {
        "codex" => Some("codex"),
        "claude" => Some("claude"),
        "opencode" => Some("opencode"),
        "dsh" => Some("dsh"),
        "antigravity" => Some("agy"),
        "grok" => Some("grok"),
        "kimi" => Some("kimi"),
        "pi" => Some("pi"),
        "minimax" => Some("mmx"),
        "zcode" => Some("zcode"),
        _ => None,
    }
}
