//! 仅解析配置文本。读取和校验都不能执行用户的启动脚本。
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    io::{Read, Write},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::Mutex,
};

// 只允许清理本次应用运行期间由本工具实际删除的变量，前端不能传入命令或待清理名称。
static EDIT: Mutex<BTreeSet<String>> = Mutex::new(BTreeSet::new());
const CONFLICT: &str = "~/.zshrc 已发生变化，请刷新后重试";
const LIMIT: u64 = 2 * 1024 * 1024;

#[derive(Serialize)]
pub struct Snapshot {
    revision: String,
    entries: Vec<Entry>,
    writable: bool,
}

#[derive(Serialize)]
struct Entry {
    name: String,
    source: &'static str,
}

struct Assignment {
    offset: usize,
    len: usize,
    value: String,
    comment: String,
    editable: bool,
}

fn valid_name(name: &str) -> bool {
    !name.is_empty()
        && !name.starts_with(|c: char| c.is_ascii_digit())
        && name.bytes().all(|c| c == b'_' || c.is_ascii_alphanumeric())
}

// 只允许简单字面值，带变量展开、命令替换、多条语句的行保留原样。
fn literal(rhs: &str) -> Option<(String, String)> {
    let mut chars = rhs.char_indices();
    let mut value = String::new();
    let mut quote = None;
    while let Some((i, c)) = chars.next() {
        match (quote, c) {
            (None, ' ' | '\t') => {
                let rest = &rhs[i..];
                if rest.trim().is_empty() || rest.trim_start().starts_with('#') {
                    return Some((value, rest.to_string()));
                }
                return None;
            }
            (None, '\'' | '"') => quote = Some(c),
            (Some(q), _) if q == c => quote = None,
            (Some('\''), _) => value.push(c),
            (None, '\\') if chars.next()?.1 == '\'' => value.push('\''),
            (_, '$' | '`' | '\\' | '!') => return None,
            (None, _) if !c.is_alphanumeric() && !"_./:@%+,-=".contains(c) => return None,
            _ => value.push(c),
        }
    }
    quote.is_none().then_some((value, String::new()))
}

fn assignments(text: &str) -> BTreeMap<&str, Assignment> {
    let mut result = BTreeMap::new();
    let mut offset = 0;
    for raw in text.split_inclusive('\n') {
        let start = offset;
        offset += raw.len();
        let line = raw.trim_end_matches(['\r', '\n']);
        let trimmed = line.trim_start_matches([' ', '\t']);
        let Some(rest) = trimmed
            .strip_prefix("export")
            .filter(|s| s.starts_with([' ', '\t']))
        else {
            continue;
        };
        let Some((name, rhs)) = rest.trim_start().split_once('=') else {
            continue;
        };
        if !valid_name(name) {
            continue;
        }
        let parsed = literal(rhs);
        let editable = parsed.is_some() && !result.contains_key(name);
        let (value, comment) = parsed.unwrap_or_else(|| (rhs.to_string(), String::new()));
        result.insert(
            name,
            Assignment {
                offset: start,
                len: raw.len(),
                value,
                comment,
                editable,
            },
        );
    }
    result
}

fn revision(text: &str) -> String {
    hex::encode(Sha256::digest(text.as_bytes()))
}

fn snapshot(text: &str) -> Snapshot {
    let mut names: BTreeMap<_, _> = std::env::vars_os()
        .filter_map(|(k, _)| k.into_string().ok())
        .filter(|k| valid_name(k))
        .map(|k| (k, "process"))
        .collect();
    for (name, item) in assignments(text) {
        names.insert(
            name.to_owned(),
            if item.editable { "zshrc" } else { "complex" },
        );
    }
    Snapshot {
        revision: revision(text),
        entries: names
            .into_iter()
            .map(|(name, source)| Entry { name, source })
            .collect(),
        writable: cfg!(target_os = "macos"),
    }
}

fn path() -> Result<PathBuf, String> {
    dirs::home_dir()
        .map(|p| p.join(".zshrc"))
        .ok_or_else(|| "无法定位用户主目录".into())
}

fn read(path: &Path) -> Result<String, String> {
    match fs::symlink_metadata(path) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(String::new()),
        Ok(meta) if meta.is_file() && meta.len() <= LIMIT => {}
        _ => return Err("仅支持 2 MB 以内的普通 ~/.zshrc 文件，不支持符号链接".into()),
    }
    let mut options = fs::OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    }
    let mut text = String::new();
    options
        .open(path)
        .and_then(|f| f.take(LIMIT + 1).read_to_string(&mut text))
        .map_err(|_| "无法读取 ~/.zshrc，请检查权限和 UTF-8 编码")?;
    if text.len() as u64 > LIMIT || text.contains('\0') {
        return Err("配置文件过大或格式异常".into());
    }
    Ok(text)
}

fn current(expected: Option<&str>) -> Result<String, String> {
    let text = if cfg!(target_os = "macos") {
        read(&path()?)?
    } else {
        String::new()
    };
    if expected.is_some_and(|v| revision(&text) != v) {
        return Err(CONFLICT.into());
    }
    Ok(text)
}

// -n 只校验语法，-df 跳过用户配置。严禁将脚本内容或诊断输出写入日志。
fn syntax(text: &str) -> bool {
    let Ok(mut child) = Command::new("/bin/zsh")
        .arg("-dfn")
        .env_clear()
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
    else {
        return false;
    };
    let sent = child
        .stdin
        .take()
        .is_some_and(|mut input| input.write_all(text.as_bytes()).is_ok());
    child.wait().is_ok_and(|status| status.success()) && sent
}

fn change(path: &Path, expected: &str, name: &str, value: Option<&str>) -> Result<String, String> {
    let mut removed = EDIT.lock().map_err(|_| "配置文件正忙")?;
    if !valid_name(name) || value.is_some_and(|v| v.contains(['\0', '\n', '\r'])) {
        return Err("请使用合法的变量名和单行值".into());
    }
    let original = read(path)?;
    if revision(&original) != expected {
        return Err(CONFLICT.into());
    }
    let items = assignments(&original);
    let item = items.get(name);
    if item.is_some_and(|i| !i.editable) || (item.is_none() && value.is_none()) {
        return Err("仅能修改或删除唯一的简单 export 配置".into());
    }
    let at = item.map_or(original.len(), |i| i.offset);
    let prefix = &original[..at];
    // 未闭合的引号、函数、条件、续行和 here-document 中不能插入或替换命令。
    if prefix.trim_end_matches(['\n', '\r']).ends_with('\\')
        || !syntax(prefix)
        || syntax(&format!("{prefix}\n)\n"))
    {
        return Err("配置位置可能位于多行脚本内，请在编辑器中处理".into());
    }
    let mut next = prefix.to_string();
    if let Some(value) = value {
        let newline = if original.contains("\r\n") {
            "\r\n"
        } else {
            "\n"
        };
        if !next.is_empty() && !next.ends_with('\n') {
            next.push_str(newline);
        }
        let comment = item.map_or("", |i| i.comment.as_str());
        let escaped = value.replace('\'', "'\\''");
        next.push_str(&format!("export {name}='{escaped}'{comment}{newline}"));
    }
    next.push_str(&original[at + item.map_or(0, |i| i.len)..]);
    if next.len() as u64 > LIMIT || !syntax(&next) {
        return Err("配置过大或未通过 zsh 语法检查，未写入".into());
    }
    let mut temp = tempfile::NamedTempFile::new_in(path.parent().ok_or("配置路径无效")?)
        .map_err(|_| "无法创建临时配置")?;
    if let Ok(meta) = fs::symlink_metadata(path) {
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            if meta.nlink() != 1
                || meta.uid() != unsafe { libc::geteuid() }
                || meta.mode() & 0o022 != 0
            {
                return Err("配置文件所有权、链接数或写权限异常，未保存".into());
            }
        }
        temp.as_file()
            .set_permissions(meta.permissions())
            .map_err(|_| "无法保留配置权限")?;
    }
    temp.write_all(next.as_bytes())
        .and_then(|_| temp.as_file().sync_all())
        .map_err(|_| "写入配置失败")?;
    if read(path)? != original {
        return Err(CONFLICT.into());
    }
    temp.persist(path).map_err(|_| "替换配置文件失败")?;
    if value.is_some() {
        removed.remove(name);
    } else {
        removed.insert(name.to_owned());
    }
    Ok(next)
}

fn main_only(webview: &tauri::Webview) -> Result<(), String> {
    if webview.label() != "main" {
        return Err("仅主窗口可以使用环境变量工具".into());
    }
    Ok(())
}

#[tauri::command]
pub fn environment_list(webview: tauri::Webview) -> Result<Snapshot, String> {
    main_only(&webview)?;
    Ok(snapshot(&current(None)?))
}

#[tauri::command]
pub fn environment_reveal(
    webview: tauri::Webview,
    revision: String,
    names: Vec<String>,
) -> Result<Vec<(String, Option<String>)>, String> {
    main_only(&webview)?;
    let text = current(Some(&revision))?;
    reveal_values(&text, names)
}

// 只解析一次配置，按请求的名称返回，隐藏项不随列表传给前端。
fn reveal_values(text: &str, names: Vec<String>) -> Result<Vec<(String, Option<String>)>, String> {
    let mut items = assignments(text);
    let mut values = BTreeMap::new();
    for name in names {
        if !valid_name(&name) {
            return Err("变量名无效".into());
        }
        values.entry(name).or_insert_with_key(|name| {
            items
                .remove(name.as_str())
                .map(|item| item.value)
                .or_else(|| std::env::var(name).ok())
        });
    }
    Ok(values.into_iter().collect())
}

#[tauri::command]
pub async fn environment_change(
    webview: tauri::Webview,
    revision: String,
    name: String,
    value: serde_json::Value,
) -> Result<Snapshot, String> {
    main_only(&webview)?;
    if !cfg!(target_os = "macos") {
        return Err("仅 macOS 支持修改 ~/.zshrc".into());
    }
    tauri::async_runtime::spawn_blocking(move || {
        let v = match &value {
            serde_json::Value::Null => None,
            serde_json::Value::String(v) => Some(v.as_str()),
            _ => return Err("变量值无效".to_string()),
        };
        change(&path()?, &revision, &name, v).map(|s| snapshot(&s))
    })
    .await
    .map_err(|_| "保存配置失败".to_string())?
}

#[tauri::command]
pub async fn environment_apply(webview: tauri::Webview, revision: String) -> Result<(), String> {
    main_only(&webview)?;
    #[cfg(target_os = "macos")]
    return terminal::apply(&revision).await;
    #[cfg(not(target_os = "macos"))]
    {
        let _ = revision;
        Err("仅 macOS 系统终端支持立即生效".into())
    }
}

#[cfg(target_os = "macos")]
mod terminal {
    use super::*;
    use tokio::time::{sleep, timeout, Duration};

    static APPLY: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
    const UNKNOWN: &str = "未能确认终端加载结果，请查看终端。栖点不会自动重试。";

    fn quoted(path: &Path) -> Result<String, String> {
        let text = path.to_str().ok_or("终端路径无效")?;
        if text.chars().any(char::is_control) {
            return Err("终端路径无效".into());
        }
        Ok(format!("'{}'", text.replace('\'', "'\\''")))
    }

    // 命令中不含任何环境变量值。只在本次请求的私有临时目录存在时执行。
    fn reload_line(rc: &Path, ack: &Path, removed: &[&str]) -> Result<String, String> {
        if removed.iter().any(|key| !valid_name(key)) {
            return Err("变量名无效".into());
        }
        let unset = if removed.is_empty() {
            String::new()
        } else {
            format!("builtin unset -- {} && ", removed.join(" "))
        };
        let file = quoted(rc)?;
        let result = quoted(ack)?;
        let line = format!("if [[ -f {result} ]]; then if {unset}builtin source {file}; then builtin print -r -- ok >| {result}; else builtin print -r -- failed >| {result}; fi; fi");
        if line.len() > 1000 {
            return Err("终端命令过长，请打开新的 zsh 标签页".into());
        }
        Ok(line)
    }

    pub(super) async fn apply(revision: &str) -> Result<(), String> {
        let _guard = APPLY.try_lock().map_err(|_| "正在等待终端生效")?;
        let path = path()?;
        let text = current(Some(revision))?;
        if !path.is_file() || !syntax(&text) {
            return Err("请检查 ~/.zshrc 是否存在且语法正确".into());
        }
        let dir = tempfile::tempdir().map_err(|_| "无法创建终端回执目录")?;
        let ack = dir.path().join("result");
        fs::File::create_new(&ack).map_err(|_| "无法创建终端回执")?;
        let line = {
            let removed = EDIT.lock().map_err(|_| "配置文件正忙")?;
            let items = assignments(&text);
            let keys = removed
                .iter()
                .map(String::as_str)
                .filter(|key| !items.contains_key(key))
                .collect::<Vec<_>>();
            reload_line(&path, &ack, &keys)?
        };
        // 通过 argv 传入固定格式的命令，避免把文件路径拼接为 AppleScript 源码。
        let mut script = tokio::process::Command::new("/usr/bin/osascript");
        script
            .args([
                "-e",
                include_str!("environment-terminal.applescript"),
                &line,
            ])
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .kill_on_drop(true);
        let output = timeout(Duration::from_secs(60), script.output())
            .await
            .map_err(|_| UNKNOWN)?
            .map_err(|_| "无法调用 macOS 自动化服务")?;
        match String::from_utf8_lossy(&output.stdout).trim() {
            "sent" if output.status.success() => {}
            "closed" => return Err("未找到已打开的系统终端。新开的 zsh 会自动加载配置。".into()),
            "busy" => return Err("当前终端正在运行任务或已切换标签页，未发送命令。".into()),
            "unsupported" => return Err("请选择系统终端中空闲的本地 zsh 标签页。".into()),
            "denied" => {
                return Err("请在「系统设置 → 隐私与安全性 → 自动化」允许栖点控制「终端」。".into())
            }
            _ => return Err(UNKNOWN.into()),
        }
        for _ in 0..100 {
            sleep(Duration::from_millis(100)).await;
            match fs::read_to_string(&ack).as_deref() {
                Ok("ok\n") => {
                    current(Some(revision)).map_err(|_| "加载期间配置已变化，请刷新核对。")?;
                    return Ok(());
                }
                Ok("failed\n") => return Err("终端加载配置返回错误，请查看终端输出。".into()),
                _ => {}
            }
        }
        Err(UNKNOWN.into())
    }

    #[cfg(test)]
    #[test]
    fn reload_reports_actual_shell_status() {
        let dir = tempfile::tempdir().unwrap();
        let rc = dir.path().join("test ' rc");
        let ack = dir.path().join("result");
        assert!(reload_line(&rc, &ack, &["X;exit"]).is_err());
        for (content, expected) in [("export NEW_VAR=loaded", "ok\n"), ("return 1", "failed\n")] {
            fs::write(&rc, content).unwrap();
            fs::write(&ack, "").unwrap();
            let line = reload_line(&rc, &ack, &["OLD_VAR"]).unwrap();
            let output = Command::new("/bin/zsh")
                .env_clear()
                .env("HOME", dir.path())
                .env("OLD_VAR", "before")
                .args([
                    "-dfc",
                    &format!("{line}; print -rn -- \"$OLD_VAR$NEW_VAR\""),
                ])
                .output()
                .unwrap();
            assert_eq!(fs::read_to_string(&ack).unwrap(), expected);
            if expected == "ok\n" {
                assert_eq!(output.stdout, b"loaded");
            }
        }
    }
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
    use super::*;
    use std::os::unix::fs::{symlink, PermissionsExt};

    fn shell_value(root: &Path) -> Vec<u8> {
        let result = Command::new("/bin/zsh")
            .env_clear()
            .env("HOME", root)
            .env("ZDOTDIR", root)
            .args(["-di", "-c", "print -rn -- \"${PERCH_TEST-missing}\""])
            .output()
            .unwrap();
        assert!(result.status.success());
        result.stdout
    }

    #[test]
    fn reveal_only_requested_values_including_empty_strings() {
        let text = "export VISIBLE=on\nexport EMPTY=''\nexport HIDDEN=private\n";
        let values = reveal_values(
            text,
            vec!["VISIBLE".into(), "EMPTY".into(), "VISIBLE".into()],
        )
        .unwrap();
        assert_eq!(
            values,
            vec![
                ("EMPTY".into(), Some(String::new())),
                ("VISIBLE".into(), Some("on".into()))
            ]
        );
        assert!(reveal_values(text, vec!["A=B".into()]).is_err());
    }

    #[test]
    fn real_interactive_zsh_round_trip() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(".zshrc");
        let value = "中文 ' \" `echo bad` $(echo bad) ! $PATH \\";
        let added = change(&path, &revision(""), "PERCH_TEST", Some(value)).unwrap();
        assert_eq!(assignments(&added)["PERCH_TEST"].value, value);
        assert_eq!(shell_value(dir.path()), value.as_bytes());
        assert_eq!(path.metadata().unwrap().permissions().mode() & 0o777, 0o600);
        let updated = change(&path, &revision(&added), "PERCH_TEST", Some("")).unwrap();
        assert_eq!(shell_value(dir.path()), b"");
        change(&path, &revision(&updated), "PERCH_TEST", None).unwrap();
        assert_eq!(shell_value(dir.path()), b"missing");
    }

    #[test]
    fn live_interactive_session_picks_up_edits_before_next_command() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let path = root.join(".zshrc");
        fs::write(&path, "export PERCH_TEST=before\n").unwrap();
        let value = "更新 ' $(echo bad) $HOME";
        change(
            &root.join("updated"),
            &revision(""),
            "PERCH_TEST",
            Some(value),
        )
        .unwrap();
        fs::write(root.join("empty"), "# empty\n").unwrap();
        let hook = include_str!("../../src/features/environment-sync.zsh");
        let mut child = Command::new("/bin/zsh")
            .env_clear()
            .env("HOME", root)
            .env("ZDOTDIR", root)
            .arg("-di")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let script = format!(
            r#"{{
source ~/.zshrc
{}
}}
/bin/mv ~/updated ~/.zshrc
print -r -- "$PERCH_TEST"
/bin/mv ~/empty ~/.zshrc
print -r -- "${{PERCH_TEST-missing}}"
exit
"#,
            hook.lines()
                .filter(|line| !line.starts_with('#'))
                .collect::<Vec<_>>()
                .join("\n")
        );
        child
            .stdin
            .take()
            .unwrap()
            .write_all(script.as_bytes())
            .unwrap();
        let output = child.wait_with_output().unwrap();
        assert!(output.status.success());
        assert_eq!(output.stdout, format!("{value}\nmissing\n").as_bytes());
    }

    #[test]
    fn keeps_scripts_comments_and_rejects_stale_writes() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(".zshrc");
        let marker = dir.path().join("executed");
        let script = format!(
            "touch '{}'\nexport PERCH_TEST=\"a b\" # note\nexport OTHER=ok\n",
            marker.display()
        );
        fs::write(&path, &script).unwrap();
        let next = change(&path, &revision(&script), "PERCH_TEST", Some("two")).unwrap();
        assert_eq!(next, script.replace("\"a b\"", "'two'"));
        assert!(!marker.exists());
        assert!(change(&path, &revision(&script), "PERCH_TEST", None).is_err());
        assert_eq!(read(&path).unwrap(), next);
        assert!(!serde_json::to_string(&snapshot(&next))
            .unwrap()
            .contains("'two'"));
    }

    #[test]
    fn unsafe_or_ambiguous_changes_do_not_touch_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(".zshrc");
        for text in [
            "export X=$HOME\n",
            "export X=1\nexport X=2\n",
            "if true; then\nexport X=foo\nfi\n",
            "cat <<EOF\nexport X=foo\nEOF\n",
            "export X=foo; echo bad\n",
            "export X=foo\nif true; then\n",
            "export X=foo\n",
        ] {
            fs::write(&path, text).unwrap();
            if text != "export X=foo\n" {
                assert!(
                    change(&path, &revision(text), "X", Some("new")).is_err(),
                    "{text}"
                );
            }
            assert!(change(&path, &revision(text), "X;bad", Some("v")).is_err());
            assert!(change(&path, &revision(text), "X", Some("x\ny")).is_err());
            assert_eq!(read(&path).unwrap(), text);
        }
        let link = dir.path().join("link");
        symlink(&path, &link).unwrap();
        assert!(read(&link).is_err());
    }
}
