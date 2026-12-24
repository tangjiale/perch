use crate::{storage::Store, AppState};
use chrono::{SecondsFormat, Utc};
use rusqlite::ffi::{SQLITE_CONSTRAINT_FOREIGNKEY, SQLITE_CONSTRAINT_UNIQUE};
use rusqlite::{params, Connection, OptionalExtension, Row};
use serde::{Deserialize, Deserializer, Serialize};
use std::collections::HashSet;
use std::fs;
use std::io::Write;
use std::path::Path;
use std::sync::MutexGuard;
use tauri::State;
use url::Url;

const CONFLICT: &str = "此开源工具记录已被修改或删除，请刷新后重试。";
const CATEGORY_CONFLICT: &str = "此分类已被修改或删除，请刷新后重试。";
const CATEGORY_MISSING: &str = "所选分类已不存在，请刷新后重新选择。";
const CATEGORY_DUPLICATE: &str = "已有同名分类，请使用其他名称。";
const MAX_LOGO_LEN: usize = 3 * 1024 * 1024;
const MAX_EXPORT_LEN: usize = 8 * 1024 * 1024;
const VALID_KINDS: [&str; 6] = ["opensource", "plugin", "software", "tool", "mcp", "skill"];

#[derive(Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OpenSourceTool {
    id: String,
    name: String,
    kind: String,
    category_id: Option<String>,
    url: String,
    description: String,
    tags: Vec<String>,
    logo: String,
    favorite: bool,
    created_at: String,
    updated_at: String,
    revision: i64,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct OpenSourceToolInput {
    name: String,
    kind: String,
    category_id: Option<String>,
    url: String,
    #[serde(default)]
    description: String,
    #[serde(default)]
    tags: Vec<String>,
    #[serde(default)]
    logo: String,
    #[serde(default)]
    favorite: bool,
    #[serde(default, deserialize_with = "present")]
    id: Option<String>,
    #[serde(default, deserialize_with = "present")]
    revision: Option<i64>,
}

#[derive(Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OpenSourceToolCategory {
    id: String,
    name: String,
    created_at: String,
    updated_at: String,
    revision: i64,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct OpenSourceToolCategoryInput {
    name: String,
    #[serde(default, deserialize_with = "present")]
    id: Option<String>,
    #[serde(default, deserialize_with = "present")]
    revision: Option<i64>,
}

// 新建时字段必须缺省，显式 null 不能被误当作新建请求。
fn present<'de, D: Deserializer<'de>, T: Deserialize<'de>>(
    deserializer: D,
) -> Result<Option<T>, D::Error> {
    T::deserialize(deserializer).map(Some)
}

fn workspace_connection<'a>(
    store: &'a Store,
    workspace_id: &str,
) -> Result<MutexGuard<'a, Connection>, String> {
    if store.workspace_id != workspace_id {
        return Err("工作空间已切换，请重新打开开源工具。".into());
    }
    store.conn.lock().map_err(|e| e.to_string())
}

fn constraint_message(error: rusqlite::Error, code: i32, message: &str) -> String {
    if error
        .sqlite_error()
        .is_some_and(|cause| cause.extended_code == code)
    {
        return message.into();
    }
    error.to_string()
}

fn validate_url(url: &str) -> Result<(), String> {
    let invalid = "请输入完整的 HTTP(S) 链接地址。";
    let (scheme, rest) = url.split_once("://").ok_or(invalid)?;
    let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
    if !(scheme.eq_ignore_ascii_case("http") || scheme.eq_ignore_ascii_case("https"))
        || authority.is_empty()
        || authority.contains('@')
        || url.contains('\\')
        || url.chars().any(|c| c.is_whitespace() || c.is_control())
        || !Url::parse(url).is_ok_and(|parsed| parsed.has_host())
    {
        return Err(invalid.into());
    }
    Ok(())
}

fn validate_logo(logo: &str) -> Result<String, String> {
    let trimmed = logo.trim();
    if trimmed.is_empty() {
        return Ok(String::new());
    }
    if trimmed.len() > MAX_LOGO_LEN {
        return Err("图标数据超过 3 MB 限制。".into());
    }
    if let Some(encoded) = trimmed.strip_prefix("data:image/svg+xml;base64,") {
        use base64::{engine::general_purpose::STANDARD, Engine};
        let bytes = STANDARD
            .decode(encoded)
            .map_err(|_| "SVG 图标编码无效。".to_string())?;
        if !crate::website_icon::is_safe_svg(&bytes) {
            return Err("SVG 图标包含不安全内容或格式无效。".into());
        }
        return Ok(trimmed.to_string());
    }
    let valid_prefix = [
        "data:image/png;base64,",
        "data:image/jpeg;base64,",
        "data:image/webp;base64,",
        "data:image/gif;base64,",
        "data:image/x-icon;base64,",
    ]
    .iter()
    .any(|prefix| trimmed.starts_with(prefix));
    if !valid_prefix {
        return Err("图标仅支持 PNG、JPEG、WebP、GIF、ICO 或 SVG 的本地图片数据。".into());
    }
    Ok(trimmed.to_string())
}

fn normalize_tags(tags: &[String]) -> Result<Vec<String>, String> {
    let mut seen = HashSet::new();
    let mut result = Vec::new();
    for raw in tags {
        let tag = raw.trim();
        if tag.is_empty() {
            continue;
        }
        if tag.chars().count() > 32 {
            return Err("单个标签不能超过 32 个字符。".into());
        }
        if seen.insert(tag.to_lowercase()) {
            result.push(tag.to_string());
        }
        if result.len() > 20 {
            return Err("最多支持 20 个标签。".into());
        }
    }
    Ok(result)
}

fn read_tool(row: &Row<'_>) -> rusqlite::Result<OpenSourceTool> {
    let tags_raw: String = row.get("tags")?;
    let tags: Vec<String> = serde_json::from_str(&tags_raw).unwrap_or_default();
    let favorite_int: i64 = row.get("favorite")?;
    Ok(OpenSourceTool {
        id: row.get("id")?,
        name: row.get("name")?,
        kind: row.get("kind")?,
        category_id: row.get("category_id")?,
        url: row.get("url")?,
        description: row.get("description")?,
        tags,
        logo: row.get("logo")?,
        favorite: favorite_int != 0,
        created_at: row.get("created_at")?,
        updated_at: row.get("updated_at")?,
        revision: row.get("revision")?,
    })
}

fn read_category(row: &Row<'_>) -> rusqlite::Result<OpenSourceToolCategory> {
    Ok(OpenSourceToolCategory {
        id: row.get("id")?,
        name: row.get("name")?,
        created_at: row.get("created_at")?,
        updated_at: row.get("updated_at")?,
        revision: row.get("revision")?,
    })
}

fn list_tools(conn: &Connection) -> Result<Vec<OpenSourceTool>, String> {
    let mut stmt = conn
        .prepare("SELECT * FROM open_source_tools ORDER BY favorite DESC, updated_at DESC, id DESC")
        .map_err(|e| e.to_string())?;
    let rows = stmt.query_map([], read_tool).map_err(|e| e.to_string())?;
    rows.map(|row| row.map_err(|e| e.to_string())).collect()
}

fn list_categories(conn: &Connection) -> Result<Vec<OpenSourceToolCategory>, String> {
    let mut stmt = conn
        .prepare("SELECT * FROM open_source_tool_categories ORDER BY name COLLATE NOCASE, id")
        .map_err(|e| e.to_string())?;
    let rows = stmt
        .query_map([], read_category)
        .map_err(|e| e.to_string())?;
    rows.map(|row| row.map_err(|e| e.to_string())).collect()
}

fn save_tool(conn: &mut Connection, input: OpenSourceToolInput) -> Result<OpenSourceTool, String> {
    let name = input.name.trim();
    if name.is_empty() || name.chars().count() > 128 {
        return Err("请输入 1–128 个字符的名称。".into());
    }
    let kind = input.kind.trim();
    if !VALID_KINDS.contains(&kind) {
        return Err("请选择有效的类型（开源项目 / 插件 / 软件 / 工具）。".into());
    }
    let url = input.url.trim();
    validate_url(url)?;
    let description = input.description.trim();
    if description.chars().count() > 2000 {
        return Err("功能简介不能超过 2000 个字符。".into());
    }
    let tags = normalize_tags(&input.tags)?;
    let tags_json = serde_json::to_string(&tags).map_err(|e| e.to_string())?;
    let logo = validate_logo(&input.logo)?;
    let category_id = input
        .category_id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned);
    let favorite = if input.favorite { 1i64 } else { 0i64 };

    let now = Utc::now().to_rfc3339_opts(SecondsFormat::Millis, true);
    let tx = conn.transaction().map_err(|e| e.to_string())?;
    let result = match (input.id, input.revision) {
        (None, None) => tx.query_row(
            "INSERT INTO open_source_tools(id, name, kind, category_id, url, description, tags, logo, favorite, created_at, updated_at, revision)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?10, 1) RETURNING *",
            params![
                uuid::Uuid::now_v7().to_string(),
                name,
                kind,
                category_id,
                url,
                description,
                tags_json,
                logo,
                favorite,
                now
            ],
            read_tool,
        ),
        (Some(id), Some(revision)) if !id.trim().is_empty() && revision > 0 => tx
            .query_row(
                "UPDATE open_source_tools
                 SET name = ?1, kind = ?2, category_id = ?3, url = ?4, description = ?5,
                     tags = ?6, logo = ?7, favorite = ?8, updated_at = ?9, revision = revision + 1
                 WHERE id = ?10 AND revision = ?11 RETURNING *",
                params![
                    name,
                    kind,
                    category_id,
                    url,
                    description,
                    tags_json,
                    logo,
                    favorite,
                    now,
                    id.trim(),
                    revision
                ],
                read_tool,
            )
            .optional()
            .and_then(|row| row.ok_or(rusqlite::Error::QueryReturnedNoRows)),
        _ => return Err("开源工具记录 ID 或版本号无效。".into()),
    };

    let saved = match result {
        Ok(saved) => saved,
        Err(rusqlite::Error::QueryReturnedNoRows) => return Err(CONFLICT.into()),
        Err(err) => return Err(constraint_message(err, SQLITE_CONSTRAINT_FOREIGNKEY, CATEGORY_MISSING)),
    };
    tx.commit().map_err(|e| e.to_string())?;
    Ok(saved)
}

fn delete_tool(conn: &mut Connection, id: &str, revision: i64) -> Result<(), String> {
    if id.trim().is_empty() || revision <= 0 {
        return Err("开源工具记录 ID 或版本号无效。".into());
    }
    let tx = conn.transaction().map_err(|e| e.to_string())?;
    let changed = tx
        .execute(
            "DELETE FROM open_source_tools WHERE id = ?1 AND revision = ?2",
            params![id.trim(), revision],
        )
        .map_err(|e| e.to_string())?;
    if changed == 0 {
        return Err(CONFLICT.into());
    }
    tx.commit().map_err(|e| e.to_string())
}

fn save_category(
    conn: &mut Connection,
    input: OpenSourceToolCategoryInput,
) -> Result<OpenSourceToolCategory, String> {
    let name = input.name.trim();
    if name.is_empty() || name.chars().count() > 48 {
        return Err("分类名称需为 1–48 个字符。".into());
    }
    let now = Utc::now().to_rfc3339_opts(SecondsFormat::Millis, true);
    let tx = conn.transaction().map_err(|e| e.to_string())?;
    let result = match (input.id, input.revision) {
        (None, None) => tx.query_row(
            "INSERT INTO open_source_tool_categories(id, name, created_at, updated_at, revision)
             VALUES (?1, ?2, ?3, ?3, 1) RETURNING *",
            params![uuid::Uuid::now_v7().to_string(), name, now],
            read_category,
        ),
        (Some(id), Some(revision)) if !id.trim().is_empty() && revision > 0 => tx
            .query_row(
                "UPDATE open_source_tool_categories
                 SET name = ?1, updated_at = ?2, revision = revision + 1
                 WHERE id = ?3 AND revision = ?4 RETURNING *",
                params![name, now, id.trim(), revision],
                read_category,
            )
            .optional()
            .and_then(|row| row.ok_or(rusqlite::Error::QueryReturnedNoRows)),
        _ => return Err("分类 ID 或版本号无效。".into()),
    };
    let saved = match result {
        Ok(saved) => saved,
        Err(rusqlite::Error::QueryReturnedNoRows) => return Err(CATEGORY_CONFLICT.into()),
        Err(err) => {
            return Err(constraint_message(
                err,
                SQLITE_CONSTRAINT_UNIQUE,
                CATEGORY_DUPLICATE,
            ))
        }
    };
    tx.commit().map_err(|e| e.to_string())?;
    Ok(saved)
}

fn delete_category(conn: &mut Connection, id: &str, revision: i64) -> Result<(), String> {
    if id.trim().is_empty() || revision <= 0 {
        return Err("分类 ID 或版本号无效。".into());
    }
    let tx = conn.transaction().map_err(|e| e.to_string())?;
    let changed = tx
        .execute(
            "DELETE FROM open_source_tool_categories WHERE id = ?1 AND revision = ?2",
            params![id.trim(), revision],
        )
        .map_err(|e| e.to_string())?;
    if changed == 0 {
        return Err(CATEGORY_CONFLICT.into());
    }
    tx.commit().map_err(|e| e.to_string())
}

fn write_export_atomic(destination: &Path, content: &str) -> Result<(), String> {
    if content.len() > MAX_EXPORT_LEN {
        return Err("导出内容超过 8 MB 限制。".into());
    }
    let extension = destination.extension().and_then(|v| v.to_str()).unwrap_or_default();
    if !extension.eq_ignore_ascii_case("md") && !extension.eq_ignore_ascii_case("html") {
        return Err("请选择 .md 或 .html 文件。".into());
    }
    if let Some(parent) = destination.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent)
                .map_err(|e| format!("无法创建导出目录 {}：{e}", parent.display()))?;
        }
    }
    let name = destination
        .file_name()
        .and_then(|v| v.to_str())
        .unwrap_or("open-source-tools.md");
    let tmp = destination.with_file_name(format!(".{name}.perch-tmp-{}", uuid::Uuid::now_v7()));
    let write_res = (|| -> Result<(), String> {
        let mut file = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&tmp)
            .map_err(|e| format!("创建临时导出文件失败：{e}"))?;
        file.write_all(content.as_bytes())
            .map_err(|e| format!("写入导出文件失败：{e}"))?;
        file.sync_all()
            .map_err(|e| format!("刷新导出文件失败：{e}"))?;
        Ok(())
    })();
    if let Err(err) = write_res {
        let _ = fs::remove_file(&tmp);
        return Err(err);
    }
    if let Err(err) = fs::rename(&tmp, destination) {
        let _ = fs::remove_file(&tmp);
        return Err(format!("保存导出文件失败：{err}"));
    }
    Ok(())
}

#[tauri::command]
pub fn list_open_source_tools(
    state: State<AppState>,
    workspace_id: String,
) -> Result<Vec<OpenSourceTool>, String> {
    let store = state.store.lock().map_err(|e| e.to_string())?;
    let conn = workspace_connection(&store, &workspace_id)?;
    list_tools(&conn)
}

#[tauri::command]
pub fn save_open_source_tool(
    state: State<AppState>,
    workspace_id: String,
    value: OpenSourceToolInput,
) -> Result<OpenSourceTool, String> {
    let store = state.store.lock().map_err(|e| e.to_string())?;
    let mut conn = workspace_connection(&store, &workspace_id)?;
    save_tool(&mut conn, value)
}

#[tauri::command]
pub fn delete_open_source_tool(
    state: State<AppState>,
    workspace_id: String,
    id: String,
    revision: i64,
) -> Result<(), String> {
    let store = state.store.lock().map_err(|e| e.to_string())?;
    let mut conn = workspace_connection(&store, &workspace_id)?;
    delete_tool(&mut conn, &id, revision)
}

#[tauri::command]
pub fn list_open_source_tool_categories(
    state: State<AppState>,
    workspace_id: String,
) -> Result<Vec<OpenSourceToolCategory>, String> {
    let store = state.store.lock().map_err(|e| e.to_string())?;
    let conn = workspace_connection(&store, &workspace_id)?;
    list_categories(&conn)
}

#[tauri::command]
pub fn save_open_source_tool_category(
    state: State<AppState>,
    workspace_id: String,
    value: OpenSourceToolCategoryInput,
) -> Result<OpenSourceToolCategory, String> {
    let store = state.store.lock().map_err(|e| e.to_string())?;
    let mut conn = workspace_connection(&store, &workspace_id)?;
    save_category(&mut conn, value)
}

#[tauri::command]
pub fn delete_open_source_tool_category(
    state: State<AppState>,
    workspace_id: String,
    id: String,
    revision: i64,
) -> Result<(), String> {
    let store = state.store.lock().map_err(|e| e.to_string())?;
    let mut conn = workspace_connection(&store, &workspace_id)?;
    delete_category(&mut conn, &id, revision)
}

#[tauri::command]
pub fn export_open_source_tools(
    destination: String,
    content: String,
) -> Result<(), String> {
    let dest = Path::new(destination.trim());
    if destination.trim().is_empty() {
        return Err("请选择有效的导出文件路径。".into());
    }
    write_export_atomic(dest, &content)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn open_store() -> (tempfile::TempDir, Store) {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open_at(dir.path().join("data")).unwrap();
        (dir, store)
    }

    #[test]
    fn crud_categories_tags_revision_and_trigger_work() {
        let (_dir, store) = open_store();
        let mut conn = store.conn.lock().unwrap();

        let cat = save_category(
            &mut conn,
            OpenSourceToolCategoryInput {
                name: "效率工具".into(),
                id: None,
                revision: None,
            },
        )
        .unwrap();
        assert_eq!(cat.revision, 1);

        // 重名（忽略大小写）被拦截
        let dup_cat = save_category(
            &mut conn,
            OpenSourceToolCategoryInput {
                name: "效率工具".into(),
                id: None,
                revision: None,
            },
        );
        assert_eq!(dup_cat.unwrap_err(), CATEGORY_DUPLICATE);

        let tool = save_tool(
            &mut conn,
            OpenSourceToolInput {
                name: "Raycast".into(),
                kind: "software".into(),
                category_id: Some(cat.id.clone()),
                url: "https://www.raycast.com/".into(),
                description: "macOS 效率启动器".into(),
                tags: vec!["macOS".into(), "macos".into(), "  效率 ".into(), "".into()],
                logo: "data:image/png;base64,iVBORw0KGgo=".into(),
                favorite: true,
                id: None,
                revision: None,
            },
        )
        .unwrap();
        assert_eq!(tool.tags, vec!["macOS", "效率"]);
        assert!(tool.favorite);
        assert_eq!(tool.revision, 1);

        // 过期 revision 冲突
        let stale = save_tool(
            &mut conn,
            OpenSourceToolInput {
                name: "Raycast 2".into(),
                kind: "software".into(),
                category_id: Some(cat.id.clone()),
                url: "https://www.raycast.com/".into(),
                description: "".into(),
                tags: vec![],
                logo: "".into(),
                favorite: false,
                id: Some(tool.id.clone()),
                revision: Some(99),
            },
        );
        assert_eq!(stale.unwrap_err(), CONFLICT);

        // 删除分类后关联工具 category_id 置空，触发器自动递增 revision
        delete_category(&mut conn, &cat.id, cat.revision).unwrap();
        let tools = list_tools(&conn).unwrap();
        assert_eq!(tools.len(), 1);
        assert_eq!(tools[0].category_id, None);
        assert_eq!(tools[0].revision, 2);

        // 删除工具需匹配最新 revision
        assert_eq!(delete_tool(&mut conn, &tool.id, 1).unwrap_err(), CONFLICT);
        delete_tool(&mut conn, &tool.id, 2).unwrap();
        assert!(list_tools(&conn).unwrap().is_empty());
    }

    #[test]
    fn validation_rejects_bad_urls_logos_and_kinds() {
        assert!(validate_url("https://github.com/tauri-apps/tauri").is_ok());
        assert!(validate_url("javascript:alert(1)").is_err());
        assert!(validate_url("https://user:pass@example.com").is_err());
        use base64::{engine::general_purpose::STANDARD, Engine};
        let safe_svg = format!(
            "data:image/svg+xml;base64,{}",
            STANDARD.encode(b"<svg xmlns='http://www.w3.org/2000/svg'></svg>")
        );
        let unsafe_svg = format!(
            "data:image/svg+xml;base64,{}",
            STANDARD.encode(b"<svg><script>alert(1)</script></svg>")
        );
        assert!(validate_logo(&safe_svg).is_ok());
        assert!(validate_logo(&unsafe_svg).is_err());
        assert!(validate_logo("https://evil.example/a.png").is_err());
        assert!(validate_logo("").is_ok());
        assert!(validate_logo("data:image/webp;base64,UklGR").is_ok());
        assert!(validate_logo("data:image/gif;base64,R0lGOD").is_ok());
        assert!(validate_logo("data:image/x-icon;base64,AAABAA").is_ok());

        let (_dir, store) = open_store();
        let mut conn = store.conn.lock().unwrap();
        let err = save_tool(
            &mut conn,
            OpenSourceToolInput {
                name: "Bad".into(),
                kind: "invalid".into(),
                category_id: None,
                url: "https://example.com".into(),
                description: "".into(),
                tags: vec![],
                logo: "".into(),
                favorite: false,
                id: None,
                revision: None,
            },
        )
        .unwrap_err();
        assert!(err.contains("类型"));
    }

    #[test]
    fn export_writes_markdown_and_html_atomically() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("exports").join("tools.md");
        write_export_atomic(&path, "# 开源工具\n\n- [Tauri](https://tauri.app)\n").unwrap();
        let saved = fs::read_to_string(&path).unwrap();
        assert!(saved.contains("# 开源工具"));
        assert!(saved.contains("Tauri"));
        let html = path.with_extension("html");
        write_export_atomic(&html, "<h1>清单</h1>").unwrap();
        assert_eq!(fs::read_to_string(html).unwrap(), "<h1>清单</h1>");
        assert!(write_export_atomic(&path.with_extension("js"), "invalid").is_err());
    }
}
