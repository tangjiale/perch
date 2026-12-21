use serde_json::{json, Map, Value};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

pub(crate) fn client_info(home: &Path, client: &str) -> Result<(&'static str, PathBuf), String> {
    match client {
        "claude_code" => Ok(("Claude Code", home.join(".claude.json"))),
        "codex" => Ok(("Codex CLI", home.join(".codex").join("config.toml"))),
        "cursor" => Ok(("Cursor", home.join(".cursor").join("mcp.json"))),
        "antigravity" => Ok((
            "Antigravity",
            home.join(".gemini").join("config").join("mcp_config.json"),
        )),
        _ => Err(format!("不支持的客户端标识：{client}")),
    }
}

fn toml_basic_string(value: &str) -> String {
    let mut out = String::with_capacity(value.len() + 2);
    out.push('"');
    for ch in value.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

fn write_atomic(path: &Path, content: &str) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)
            .map_err(|e| format!("无法创建配置目录 {}：{e}", parent.display()))?;
    }
    let file_name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("mcp-config");
    let tmp_path = path.with_file_name(format!(".{file_name}.perch-tmp-{}", uuid::Uuid::now_v7()));
    let write_res = (|| -> Result<(), String> {
        let mut file = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&tmp_path)
            .map_err(|e| format!("无法创建临时配置文件：{e}"))?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = file.set_permissions(fs::Permissions::from_mode(0o600));
        }
        file.write_all(content.as_bytes())
            .map_err(|e| format!("写入临时配置文件失败：{e}"))?;
        file.sync_all()
            .map_err(|e| format!("刷新临时配置文件失败：{e}"))?;
        Ok(())
    })();
    if let Err(err) = write_res {
        let _ = fs::remove_file(&tmp_path);
        return Err(err);
    }
    if let Err(err) = fs::rename(&tmp_path, path) {
        let _ = fs::remove_file(&tmp_path);
        return Err(format!("替换配置文件 {} 失败：{err}", path.display()));
    }
    Ok(())
}

fn read_json_object(path: &Path) -> Result<Map<String, Value>, String> {
    if !path.exists() {
        return Ok(Map::new());
    }
    let raw = fs::read_to_string(path)
        .map_err(|e| format!("读取配置文件 {} 失败：{e}", path.display()))?;
    if raw.trim().is_empty() {
        return Ok(Map::new());
    }
    let value: Value = serde_json::from_str(&raw)
        .map_err(|e| format!("配置文件 {} 不是合法 JSON：{e}", path.display()))?;
    match value {
        Value::Object(map) => Ok(map),
        _ => Err(format!("配置文件 {} 根节点必须是 JSON 对象", path.display())),
    }
}

fn build_json_entry(client: &str, endpoint: &str, token: Option<&str>) -> Value {
    let mut entry = Map::new();
    if client == "claude_code" || client == "generic_json" {
        entry.insert("type".into(), json!("http"));
    }
    entry.insert("url".into(), json!(endpoint));
    if let Some(tok) = token.filter(|t| !t.is_empty()) {
        entry.insert(
            "headers".into(),
            json!({ "Authorization": format!("Bearer {tok}") }),
        );
    }
    Value::Object(entry)
}

fn is_perch_toml_header(line: &str) -> bool {
    let trimmed = line.trim();
    if !trimmed.starts_with('[') || trimmed.starts_with("[[") {
        return false;
    }
    let Some(end) = trimmed.find(']') else {
        return false;
    };
    let section = trimmed[1..end].trim();
    let rest = trimmed[end + 1..].trim();
    if !rest.is_empty() && !rest.starts_with('#') {
        return false;
    }
    section == "mcp_servers.perch" || section.starts_with("mcp_servers.perch.")
}

fn is_any_toml_header(line: &str) -> bool {
    let trimmed = line.trim();
    trimmed.starts_with('[') && trimmed.contains(']')
}

fn strip_codex_perch_sections(raw: &str) -> String {
    let mut kept: Vec<&str> = Vec::new();
    let mut skipping = false;
    for line in raw.lines() {
        if is_any_toml_header(line) {
            if is_perch_toml_header(line) {
                skipping = true;
                continue;
            }
            skipping = false;
        }
        if !skipping {
            kept.push(line);
        }
    }
    while kept.last().is_some_and(|line| line.trim().is_empty()) {
        kept.pop();
    }
    if kept.is_empty() {
        String::new()
    } else {
        let mut out = kept.join("\n");
        out.push('\n');
        out
    }
}

fn format_codex_block(endpoint: &str, token: Option<&str>) -> String {
    let mut block = format!("[mcp_servers.perch]\nurl = {}\n", toml_basic_string(endpoint));
    if let Some(tok) = token.filter(|t| !t.is_empty()) {
        let bearer = format!("Bearer {tok}");
        block.push_str(&format!(
            "http_headers = {{ Authorization = {} }}\n",
            toml_basic_string(&bearer)
        ));
    }
    block
}

fn parse_toml_value(raw: &str) -> Option<String> {
    let v = raw.trim();
    if let Some(inner) = v.strip_prefix('"').and_then(|s| s.strip_suffix('"')) {
        let mut out = String::new();
        let mut chars = inner.chars();
        while let Some(ch) = chars.next() {
            if ch == '\\' {
                match chars.next()? {
                    '\\' => out.push('\\'),
                    '"' => out.push('"'),
                    'n' => out.push('\n'),
                    'r' => out.push('\r'),
                    't' => out.push('\t'),
                    other => out.push(other),
                }
            } else {
                out.push(ch);
            }
        }
        return Some(out);
    }
    if let Some(inner) = v.strip_prefix('\'').and_then(|s| s.strip_suffix('\'')) {
        return Some(inner.to_string());
    }
    None
}

fn inspect_codex_toml(raw: &str, endpoint: &str, token: Option<&str>) -> &'static str {
    let mut section: Option<&str> = None;
    let mut found = false;
    let mut found_url: Option<String> = None;
    let mut found_auth: Option<String> = None;

    for line in raw.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        if is_any_toml_header(trimmed) {
            if let Some(end) = trimmed.find(']') {
                let name = trimmed[1..end].trim();
                if name == "mcp_servers.perch" {
                    found = true;
                    section = Some("main");
                } else if name == "mcp_servers.perch.http_headers" {
                    found = true;
                    section = Some("headers");
                } else if name.starts_with("mcp_servers.perch.") {
                    section = Some("other");
                } else {
                    section = None;
                }
            }
            continue;
        }
        let Some((key, val)) = trimmed.split_once('=') else {
            continue;
        };
        let key = key.trim().trim_matches('"').trim_matches('\'');
        match section {
            Some("main") => {
                if key == "url" {
                    found_url = parse_toml_value(val);
                } else if key == "http_headers" {
                    let inner = val
                        .trim()
                        .strip_prefix('{')
                        .and_then(|s| s.strip_suffix('}'));
                    if let Some(inner) = inner {
                        for pair in inner.split(',') {
                            if let Some((hk, hv)) = pair.split_once('=') {
                                let hk = hk.trim().trim_matches('"').trim_matches('\'');
                                if hk.eq_ignore_ascii_case("authorization") {
                                    found_auth = parse_toml_value(hv);
                                }
                            }
                        }
                    }
                }
            }
            Some("headers") if key.eq_ignore_ascii_case("authorization") => {
                found_auth = parse_toml_value(val);
            }
            _ => {}
        }
    }

    if !found {
        return "not_installed";
    }
    let expected_auth = token.filter(|t| !t.is_empty()).map(|t| format!("Bearer {t}"));
    if found_url.as_deref() == Some(endpoint) && found_auth == expected_auth {
        "installed"
    } else {
        "outdated"
    }
}

fn inspect_json_client(path: &Path, client: &str, endpoint: &str, token: Option<&str>) -> &'static str {
    let Ok(root) = read_json_object(path) else {
        return "outdated";
    };
    let Some(entry) = root
        .get("mcpServers")
        .and_then(Value::as_object)
        .and_then(|m| m.get("perch"))
        .and_then(Value::as_object)
    else {
        return "not_installed";
    };
    let url_ok = entry.get("url").and_then(Value::as_str) == Some(endpoint);
    let type_ok = if client == "claude_code" {
        entry.get("type").and_then(Value::as_str) == Some("http")
    } else {
        true
    };
    let existing_auth = entry
        .get("headers")
        .and_then(Value::as_object)
        .and_then(|h| {
            h.iter()
                .find(|(k, _)| k.eq_ignore_ascii_case("authorization"))
                .and_then(|(_, v)| v.as_str())
        });
    let expected_auth = token.filter(|t| !t.is_empty()).map(|t| format!("Bearer {t}"));
    let auth_ok = existing_auth == expected_auth.as_deref();
    if url_ok && type_ok && auth_ok {
        "installed"
    } else {
        "outdated"
    }
}

pub(crate) fn inspect_clients(home: &Path, endpoint: &str, token: Option<&str>) -> Vec<Value> {
    ["claude_code", "codex", "cursor", "antigravity"]
        .into_iter()
        .map(|id| {
            let (name, path) = client_info(home, id).unwrap();
            let detected = if id == "claude_code" {
                path.exists() || home.join(".claude").exists()
            } else {
                path.parent().is_some_and(|p| p.exists())
            };
            let status = if !path.exists() {
                "not_installed"
            } else if id == "codex" {
                match fs::read_to_string(&path) {
                    Ok(raw) => inspect_codex_toml(&raw, endpoint, token),
                    Err(_) => "outdated",
                }
            } else {
                inspect_json_client(&path, id, endpoint, token)
            };
            json!({
                "id": id,
                "name": name,
                "path": path.to_string_lossy(),
                "detected": detected,
                "status": status,
            })
        })
        .collect()
}

pub(crate) fn install_client(
    home: &Path,
    client: &str,
    endpoint: &str,
    token: Option<&str>,
) -> Result<Value, String> {
    let (name, path) = client_info(home, client)?;
    if client == "codex" {
        let raw = if path.exists() {
            fs::read_to_string(&path)
                .map_err(|e| format!("读取配置文件 {} 失败：{e}", path.display()))?
        } else {
            String::new()
        };
        let mut next = strip_codex_perch_sections(&raw);
        if !next.is_empty() {
            next.push('\n');
        }
        next.push_str(&format_codex_block(endpoint, token));
        write_atomic(&path, &next)?;
    } else {
        let mut root = read_json_object(&path)?;
        let servers = root
            .entry("mcpServers".to_string())
            .or_insert_with(|| json!({}));
        let servers_obj = servers
            .as_object_mut()
            .ok_or_else(|| format!("配置文件 {} 的 mcpServers 字段不是对象", path.display()))?;
        servers_obj.insert("perch".into(), build_json_entry(client, endpoint, token));
        let mut encoded = serde_json::to_string_pretty(&Value::Object(root))
            .map_err(|e| format!("序列化 JSON 失败：{e}"))?;
        encoded.push('\n');
        write_atomic(&path, &encoded)?;
    }
    Ok(json!({
        "status": "installed",
        "message": format!("已写入 {name} MCP 配置"),
        "path": path.to_string_lossy(),
    }))
}

pub(crate) fn uninstall_client(home: &Path, client: &str) -> Result<Value, String> {
    let (name, path) = client_info(home, client)?;
    if !path.exists() {
        return Ok(json!({
            "status": "not_installed",
            "message": format!("{name} 尚未安装栖点 MCP 配置"),
            "path": path.to_string_lossy(),
        }));
    }
    if client == "codex" {
        let raw = fs::read_to_string(&path)
            .map_err(|e| format!("读取配置文件 {} 失败：{e}", path.display()))?;
        let next = strip_codex_perch_sections(&raw);
        write_atomic(&path, &next)?;
    } else {
        let mut root = read_json_object(&path)?;
        if let Some(servers) = root.get_mut("mcpServers").and_then(Value::as_object_mut) {
            servers.remove("perch");
        }
        let mut encoded = serde_json::to_string_pretty(&Value::Object(root))
            .map_err(|e| format!("序列化 JSON 失败：{e}"))?;
        encoded.push('\n');
        write_atomic(&path, &encoded)?;
    }
    Ok(json!({
        "status": "not_installed",
        "message": format!("已从 {name} 移除栖点 MCP 配置"),
        "path": path.to_string_lossy(),
    }))
}

fn shell_quote(value: &str) -> String {
    if value
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || "-_.:/".contains(c))
    {
        value.to_string()
    } else {
        format!("'{}'", value.replace('\'', "'\\''"))
    }
}

pub(crate) fn build_snippet(
    target: &str,
    endpoint: &str,
    require_auth: bool,
    token: Option<&str>,
) -> Result<String, String> {
    let effective_token = if require_auth {
        Some(token.filter(|t| !t.is_empty()).unwrap_or("<PERCH_MCP_TOKEN>"))
    } else {
        None
    };

    match target {
        "endpoint" => Ok(endpoint.to_string()),
        "token" => token
            .filter(|t| !t.is_empty())
            .map(str::to_owned)
            .ok_or_else(|| "尚未生成 MCP 访问令牌".into()),
        "claude_code" => {
            let mut cmd = format!(
                "claude mcp add --transport http perch {}",
                shell_quote(endpoint)
            );
            if let Some(tok) = effective_token {
                cmd.push_str(&format!(
                    " --header {}",
                    shell_quote(&format!("Authorization: Bearer {tok}"))
                ));
            }
            Ok(cmd)
        }
        "codex" => Ok(format_codex_block(endpoint, effective_token).trim_end().to_string()),
        "cursor" | "antigravity" | "generic_json" => {
            let config = json!({
                "mcpServers": {
                    "perch": build_json_entry(target, endpoint, effective_token)
                }
            });
            serde_json::to_string_pretty(&config).map_err(|e| e.to_string())
        }
        "stdio_bridge" => {
            let mut args = vec!["-y", "mcp-remote", endpoint];
            let header_arg;
            if let Some(tok) = effective_token {
                header_arg = format!("Authorization: Bearer {tok}");
                args.push("--header");
                args.push(&header_arg);
            }
            let config = json!({
                "mcpServers": {
                    "perch": {
                        "command": "npx",
                        "args": args
                    }
                }
            });
            serde_json::to_string_pretty(&config).map_err(|e| e.to_string())
        }
        "agent_prompt" => {
            let auth_section = match effective_token {
                Some(tok) => format!(
                    "- 认证方式：Bearer Token\n- 请求头：`Authorization: Bearer {tok}`"
                ),
                None => "- 认证方式：未开启（仅限本机 127.0.0.1 访问）".to_string(),
            };
            let claude_cmd = build_snippet("claude_code", endpoint, require_auth, effective_token)?;
            let codex_cfg = build_snippet("codex", endpoint, require_auth, effective_token)?;
            let json_cfg = build_snippet("generic_json", endpoint, require_auth, effective_token)?;
            Ok(format!(
                "请帮我接入本地运行的「栖点（Perch）MCP 服务」：\n\n\
                 - 传输协议：Streamable HTTP\n\
                 - 服务地址：`{endpoint}`\n\
                 {auth_section}\n\n\
                 ### 快捷接入方式\n\
                 - **Claude Code**：\n```sh\n{claude_cmd}\n```\n\
                 - **Codex CLI（`~/.codex/config.toml`）**：\n```toml\n{codex_cfg}\n```\n\
                 - **Cursor / Antigravity / 其他 MCP 客户端**：\n```json\n{json_cfg}\n```\n\n\
                 ### 可用工具\n\
                 1. `zentao_list_bugs`：查询本地同步的禅道 BUG 列表（支持状态/关键词筛选）\n\
                 2. `zentao_get_bug`：读取 BUG 详情与历史记录（含创建人和指派人）\n\
                 3. `zentao_list_bug_assignees`：获取可指派的禅道人员列表\n\
                 4. `zentao_resolve_bug`：解决禅道 BUG（未传 `assigned_to` 时默认指派给创建人）\n\
                 5. `zentao_assign_bug`：指派禅道 BUG（未传 `assigned_to` 时默认指派给将此 BUG 指派给我的人）\n\n\
                 请先配置好连接并调用 `zentao_list_bugs` 验证连通性。"
            ))
        }
        _ => Err(format!("不支持的复制目标：{target}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn json_client_install_inspect_and_uninstall_preserve_other_servers() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path();
        let path = home.join(".cursor").join("mcp.json");
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(
            &path,
            r#"{"mcpServers":{"other":{"url":"http://127.0.0.1:9000/mcp"}},"custom":true}"#,
        )
        .unwrap();

        let endpoint = "http://127.0.0.1:19480/mcp";
        install_client(home, "cursor", endpoint, Some("tok123")).unwrap();

        let clients = inspect_clients(home, endpoint, Some("tok123"));
        let cursor = clients.iter().find(|c| c["id"] == "cursor").unwrap();
        assert_eq!(cursor["status"], "installed");

        let outdated = inspect_clients(home, endpoint, Some("tok456"));
        let cursor_outdated = outdated.iter().find(|c| c["id"] == "cursor").unwrap();
        assert_eq!(cursor_outdated["status"], "outdated");

        let raw: Value = serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(raw["custom"], true);
        assert_eq!(raw["mcpServers"]["other"]["url"], "http://127.0.0.1:9000/mcp");
        assert_eq!(
            raw["mcpServers"]["perch"]["headers"]["Authorization"],
            "Bearer tok123"
        );

        uninstall_client(home, "cursor").unwrap();
        let after: Value = serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
        assert!(after["mcpServers"].get("perch").is_none());
        assert_eq!(after["mcpServers"]["other"]["url"], "http://127.0.0.1:9000/mcp");
    }

    #[test]
    fn codex_toml_upsert_inspect_and_remove_preserve_existing_sections() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path();
        let path = home.join(".codex").join("config.toml");
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(
            &path,
            "# user comment\nmodel = \"gpt-5\"\n\n[mcp_servers.other]\ncommand = \"echo\"\n\n[mcp_servers.perch]\nurl = \"http://127.0.0.1:1000/mcp\"\n\n[mcp_servers.perch.http_headers]\nAuthorization = \"Bearer old\"\n\n[features]\nfast = true\n",
        )
        .unwrap();

        let endpoint = "http://127.0.0.1:19480/mcp";
        let before = inspect_clients(home, endpoint, Some("newtok"));
        assert_eq!(
            before.iter().find(|c| c["id"] == "codex").unwrap()["status"],
            "outdated"
        );

        install_client(home, "codex", endpoint, Some("newtok")).unwrap();
        let after = inspect_clients(home, endpoint, Some("newtok"));
        assert_eq!(
            after.iter().find(|c| c["id"] == "codex").unwrap()["status"],
            "installed"
        );
        let content = fs::read_to_string(&path).unwrap();
        assert!(content.contains("# user comment"));
        assert!(content.contains("[mcp_servers.other]"));
        assert!(content.contains("[features]"));
        assert!(!content.contains("Bearer old"));
        assert!(content.contains("Bearer newtok"));

        uninstall_client(home, "codex").unwrap();
        let removed = fs::read_to_string(&path).unwrap();
        assert!(removed.contains("[mcp_servers.other]"));
        assert!(removed.contains("[features]"));
        assert!(!removed.contains("mcp_servers.perch"));
    }

    #[test]
    fn snippets_reflect_auth_mode() {
        let with_auth =
            build_snippet("claude_code", "http://127.0.0.1:19480/mcp", true, Some("abc")).unwrap();
        assert!(with_auth.contains("Authorization: Bearer abc"));
        let without_auth =
            build_snippet("claude_code", "http://127.0.0.1:19480/mcp", false, Some("abc")).unwrap();
        assert!(!without_auth.contains("Authorization"));
        let prompt =
            build_snippet("agent_prompt", "http://127.0.0.1:19480/mcp", true, Some("abc")).unwrap();
        assert!(prompt.contains("zentao_resolve_bug"));
        assert!(prompt.contains("zentao_assign_bug"));
    }
}
