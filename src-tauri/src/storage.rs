use crate::data::{optional, text, validate};
use fs2::FileExt;
use rusqlite::{params, Connection, OptionalExtension};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File, OpenOptions},
    io::{Read, Write},
    path::{Path, PathBuf},
    sync::Mutex,
};

const DEFAULT_DATA_DIR: &str = ".perch";
pub(crate) const SCHEMA_VERSION: i64 = 26;
const LEGACY_DATA_DIR: &str = ".self-workbanch";
const ENCRYPTION_CHECK_KEY: &str = "credential-encryption-check";
const ENCRYPTION_CHECK_PURPOSE: &str = "settings:credential-encryption-check";
const ENCRYPTION_CLEANUP_KEY: &str = "credential-encryption-cleanup-pending";

pub(crate) fn default_data_root() -> Result<PathBuf, String> {
    dirs::home_dir()
        .map(|home| home.join(DEFAULT_DATA_DIR))
        .ok_or_else(|| "无法确定用户目录".into())
}

pub struct Store {
    pub root: PathBuf,
    pub generation: PathBuf,
    pub workspace_id: String,
    pub conn: Mutex<Connection>,
    _lock: File,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum SaveMode {
    Local,
    TrustedRemote,
    ZentaoSnapshot,
}

impl SaveMode {
    fn ordinary(trusted_remote: bool) -> Self {
        if trusted_remote {
            Self::TrustedRemote
        } else {
            Self::Local
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct BackupProgress {
    pub phase: &'static str,
    pub completed: u64,
    pub total: u64,
}

pub(crate) struct BackupSource {
    generation: PathBuf,
    workspace_id: String,
}

struct TemporaryFile(PathBuf);

impl Drop for TemporaryFile {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

fn atomic_json(path: &Path, value: &Value) -> Result<(), String> {
    let temporary = path.with_extension(format!("{}.tmp", uuid::Uuid::now_v7()));
    let mut file = File::create(&temporary).map_err(|e| e.to_string())?;
    file.write_all(
        serde_json::to_string_pretty(value)
            .map_err(|e| e.to_string())?
            .as_bytes(),
    )
    .map_err(|e| e.to_string())?;
    file.sync_all().map_err(|e| e.to_string())?;
    fs::rename(temporary, path).map_err(|e| e.to_string())
}

fn verify_encryption_key(conn: &Connection, workspace: &str) -> Result<(), String> {
    let raw: String = conn
        .query_row(
            "SELECT value FROM settings WHERE key=?1",
            [ENCRYPTION_CHECK_KEY],
            |row| row.get(0),
        )
        .map_err(|_| "工作空间缺少加密校验信息，未修改数据")?;
    let check = crate::credential_vault::decrypt_json(workspace, ENCRYPTION_CHECK_PURPOSE, &raw)
        .map_err(|_| "本机加密密钥缺失、损坏或与工作空间不匹配，无法打开或恢复该工作空间")?;
    if check != json!({"version":1,"workspaceId":workspace}) {
        return Err("工作空间加密校验失败，未修改数据".into());
    }
    Ok(())
}

fn migrate_encrypted_credentials(conn: &mut Connection, workspace: &str) -> Result<(), String> {
    let sql = include_str!("../migrations/006_encrypted_credentials.sql");
    let tx = conn.transaction().map_err(|e| e.to_string())?;
    tx.execute_batch(sql).map_err(|e| e.to_string())?;
    let providers = {
        let mut statement = tx
            .prepare("SELECT provider_id,secret FROM provider_credentials")
            .map_err(|e| e.to_string())?;
        let rows = statement
            .query_map([], |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
            })
            .map_err(|e| e.to_string())?;
        rows.collect::<Result<Vec<_>, _>>()
            .map_err(|e| e.to_string())?
    };
    for (id, secret) in providers {
        let encrypted =
            crate::credential_vault::encrypt(workspace, &format!("provider:{id}"), &secret)?;
        tx.execute(
            "UPDATE provider_credentials SET secret=?1 WHERE provider_id=?2",
            params![encrypted, id],
        )
        .map_err(|e| e.to_string())?;
    }
    for (table, id_column, purpose, filter) in [
        ("connections", "id", "connections", ""),
        ("mail_accounts", "id", "mail_accounts", ""),
        (
            "entity_history",
            "entity_id",
            "connections",
            " WHERE entity_type='connections'",
        ),
    ] {
        let rows = {
            let mut statement = tx
                .prepare(&format!(
                    "SELECT rowid,{id_column},data FROM {table}{filter}"
                ))
                .map_err(|e| e.to_string())?;
            let rows = statement
                .query_map([], |row| {
                    Ok((
                        row.get::<_, i64>(0)?,
                        row.get::<_, String>(1)?,
                        row.get::<_, String>(2)?,
                    ))
                })
                .map_err(|e| e.to_string())?;
            rows.collect::<Result<Vec<_>, _>>()
                .map_err(|e| e.to_string())?
        };
        for (rowid, id, raw) in rows {
            let value =
                serde_json::from_str(&raw).map_err(|_| "旧版凭据配置格式无效，未执行迁移")?;
            let encrypted = crate::credential_vault::encrypt_json(
                workspace,
                &format!("{purpose}:{id}"),
                &value,
            )?;
            tx.execute(
                &format!("UPDATE {table} SET data=?1 WHERE rowid=?2"),
                params![encrypted, rowid],
            )
            .map_err(|e| e.to_string())?;
        }
    }
    let calendar: Option<String> = tx
        .query_row(
            "SELECT value FROM settings WHERE key='dingtalk-caldav'",
            [],
            |row| row.get(0),
        )
        .optional()
        .map_err(|e| e.to_string())?;
    if let Some(raw) = calendar {
        let value = serde_json::from_str(&raw).map_err(|_| "旧版日历配置格式无效，未执行迁移")?;
        let encrypted =
            crate::credential_vault::encrypt_json(workspace, "settings:dingtalk-caldav", &value)?;
        tx.execute(
            "UPDATE settings SET value=?1 WHERE key='dingtalk-caldav'",
            [encrypted],
        )
        .map_err(|e| e.to_string())?;
    }
    let check = crate::credential_vault::encrypt_json(
        workspace,
        ENCRYPTION_CHECK_PURPOSE,
        &json!({"version":1,"workspaceId":workspace}),
    )?;
    tx.execute(
        "INSERT INTO settings(key,value) VALUES(?1,?2)",
        params![ENCRYPTION_CHECK_KEY, check],
    )
    .map_err(|e| e.to_string())?;
    tx.execute(
        "INSERT INTO schema_migrations VALUES(6,?1,?2)",
        params![
            format!("{:x}", Sha256::digest(sql.as_bytes())),
            chrono::Utc::now().timestamp_millis()
        ],
    )
    .map_err(|e| e.to_string())?;
    tx.execute_batch("PRAGMA user_version=6")
        .map_err(|e| e.to_string())?;
    tx.commit().map_err(|e| e.to_string())
}

fn checkpoint(conn: &Connection) -> Result<(), String> {
    let busy: i64 = conn
        .query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |row| row.get(0))
        .map_err(|_| "无法清理旧版凭据日志，请关闭其他数据库连接后重试")?;
    if busy != 0 {
        return Err("旧版凭据日志仍被占用，请关闭其他数据库连接后重试".into());
    }
    Ok(())
}

fn finish_encryption_cleanup(conn: &Connection) -> Result<(), String> {
    let pending: bool = conn
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM settings WHERE key=?1)",
            [ENCRYPTION_CLEANUP_KEY],
            |row| row.get(0),
        )
        .map_err(|e| e.to_string())?;
    if pending {
        // 事务提交之后清理旧页及 WAL；保留标记，以便中断后继续完成物理清理。
        checkpoint(conn)?;
        conn.execute_batch("VACUUM")
            .map_err(|_| "无法清理旧版凭据页面，请重启应用后重试")?;
        checkpoint(conn)?;
        conn.execute(
            "DELETE FROM settings WHERE key=?1",
            [ENCRYPTION_CLEANUP_KEY],
        )
        .map_err(|e| e.to_string())?;
        checkpoint(conn)?;
    }
    Ok(())
}

fn like_pattern(term: &str) -> String {
    let mut pattern = String::with_capacity(term.len() + 2);
    pattern.push('%');
    for ch in term.chars() {
        if matches!(ch, '\\' | '%' | '_') {
            pattern.push('\\');
        }
        pattern.push(ch);
    }
    pattern.push('%');
    pattern
}

fn decode_entity(workspace: &str, table: &str, id: &str, raw: &str) -> Result<Value, String> {
    if table == "connections" {
        crate::credential_vault::decrypt_json(workspace, &format!("connections:{id}"), raw)
    } else {
        serde_json::from_str(raw).map_err(|e| e.to_string())
    }
}

impl Store {
    pub fn restore_to(archive: &Path, target: &Path) -> Result<Self, String> {
        if target.exists()
            && fs::read_dir(target)
                .map_err(|e| e.to_string())?
                .next()
                .is_some()
        {
            return Err("恢复目标必须是空目录".into());
        }
        let file = File::open(archive).map_err(|e| e.to_string())?;
        let mut zip = zip::ZipArchive::new(file).map_err(|e| e.to_string())?;
        let manifest: Value = {
            let mut entry = zip.by_name("manifest.json").map_err(|e| e.to_string())?;
            serde_json::from_reader(&mut entry).map_err(|e| e.to_string())?
        };
        if manifest["formatVersion"] != json!(1)
            || !matches!(manifest["schemaVersion"].as_i64(), Some(1..=SCHEMA_VERSION))
        {
            return Err("不支持的备份版本".into());
        }
        let workspace = manifest["workspaceId"]
            .as_str()
            .ok_or("备份缺少工作空间 ID")?;
        uuid::Uuid::parse_str(workspace).map_err(|_| "工作空间 ID 无效")?;
        let generation_id = uuid::Uuid::now_v7().to_string();
        let generation = target
            .join("workspaces")
            .join(workspace)
            .join("generations")
            .join(&generation_id);
        let files = manifest["files"].as_array().ok_or("备份清单无效")?;
        let mut verified = Vec::new();
        let mut total = 0u64;
        let mut names = std::collections::HashSet::new();
        for item in files {
            let name = item["path"].as_str().ok_or("备份路径无效")?;
            let path = Path::new(name);
            if !names.insert(name.to_string())
                || path.is_absolute()
                || path
                    .components()
                    .any(|c| !matches!(c, std::path::Component::Normal(_)))
                || (name != "workbench.sqlite3" && !name.starts_with("objects/"))
            {
                return Err("备份包含不允许的路径".into());
            }
            let mut entry = zip.by_name(name).map_err(|e| e.to_string())?;
            total = total.checked_add(entry.size()).ok_or("备份过大")?;
            if total > 2 * 1024 * 1024 * 1024 || entry.size() > 512 * 1024 * 1024 {
                return Err("备份超过恢复大小限制".into());
            }
            let mut bytes = Vec::new();
            std::io::Read::read_to_end(&mut entry, &mut bytes).map_err(|e| e.to_string())?;
            if item["size"].as_u64() != Some(bytes.len() as u64)
                || item["sha256"].as_str() != Some(&format!("{:x}", Sha256::digest(&bytes)))
            {
                return Err("备份文件校验失败".into());
            }
            verified.push((name.to_string(), bytes));
        }
        if !names.contains("workbench.sqlite3") {
            return Err("备份缺少数据库".into());
        }
        for (name, bytes) in verified {
            let output = generation.join(name);
            fs::create_dir_all(output.parent().ok_or("无效恢复路径")?)
                .map_err(|e| e.to_string())?;
            let mut file = OpenOptions::new()
                .create_new(true)
                .write(true)
                .open(output)
                .map_err(|e| e.to_string())?;
            file.write_all(&bytes).map_err(|e| e.to_string())?;
            file.sync_all().map_err(|e| e.to_string())?;
        }
        let db =
            Connection::open(generation.join("workbench.sqlite3")).map_err(|e| e.to_string())?;
        let integrity: String = db
            .query_row("PRAGMA integrity_check", [], |r| r.get(0))
            .map_err(|e| e.to_string())?;
        if integrity != "ok" {
            return Err("备份数据库完整性校验失败".into());
        }
        if db
            .prepare("PRAGMA foreign_key_check")
            .map_err(|e| e.to_string())?
            .query([])
            .map_err(|e| e.to_string())?
            .next()
            .map_err(|e| e.to_string())?
            .is_some()
        {
            return Err("备份数据库关联校验失败".into());
        }
        let version: i64 = db
            .query_row("PRAGMA user_version", [], |row| row.get(0))
            .map_err(|e| e.to_string())?;
        if version > SCHEMA_VERSION {
            return Err("该数据库由更新版本创建，请升级应用".into());
        }
        if version >= 6 {
            // 先确认本机仍有匹配的密钥，失败时不发布新的工作空间定位。
            verify_encryption_key(&db, workspace)?;
        }
        drop(db);
        atomic_json(
            &target.join("current.json"),
            &json!({"workspaceId":workspace,"generationId":generation_id}),
        )?;
        Self::open_at(target.to_path_buf())
    }

    pub fn migrate_copy(&self, target: &Path) -> Result<Self, String> {
        fs::create_dir_all(target).map_err(|e| e.to_string())?;
        let target = target.canonicalize().map_err(|e| e.to_string())?;
        if target.starts_with(&self.root) || self.root.starts_with(&target) {
            return Err("目标与当前目录不能相同或互相包含".into());
        }
        if fs::read_dir(&target)
            .map_err(|e| e.to_string())?
            .next()
            .is_some()
        {
            return Err("迁移目标必须为空目录".into());
        }
        let archive = self
            .generation
            .join("staging")
            .join(format!("migration-{}.zip", uuid::Uuid::now_v7()));
        self.backup(&archive)?;
        let restored = Self::restore_to(&archive, &target)?;
        let mut backups = Vec::new();
        collect_files(&self.root.join("backups"), &self.root, &mut backups)?;
        for (source, relative) in backups {
            let destination = target.join(relative);
            fs::create_dir_all(destination.parent().ok_or("备份路径无效")?)
                .map_err(|e| e.to_string())?;
            fs::copy(&source, &destination).map_err(|e| e.to_string())?;
            if Sha256::digest(fs::read(source).map_err(|e| e.to_string())?)
                != Sha256::digest(fs::read(destination).map_err(|e| e.to_string())?)
            {
                return Err("备份目录复制校验失败".into());
            }
        }
        copy_natapp_data(&self.root, &target)?;
        fs::remove_file(archive).map_err(|e| e.to_string())?;
        Ok(restored)
    }

    pub fn activate_default_bootstrap(&self) -> Result<(), String> {
        let default = default_data_root()?;
        fs::create_dir_all(&default).map_err(|e| e.to_string())?;
        atomic_json(
            &default.join("bootstrap.json"),
            &json!({"configVersion":1,"dataRoot":self.root,"workspaceId":self.workspace_id}),
        )
    }
    pub fn info(&self) -> Value {
        json!({"dataRoot":self.root,"defaultRoot":dirs::home_dir().map(|p|p.join(DEFAULT_DATA_DIR)),"workspaceId":self.workspace_id,"generationId":self.generation.file_name().and_then(|id| id.to_str()),"version":env!("CARGO_PKG_VERSION")})
    }

    pub fn prompt_list(&self) -> Result<Vec<Value>, String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        let mut stmt = conn
            .prepare(
                "SELECT data FROM prompts ORDER BY json_extract(data,'$.updatedAt') DESC,id ASC",
            )
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map([], |row| row.get::<_, String>(0))
            .map_err(|e| e.to_string())?;
        rows.map(|raw| {
            serde_json::from_str(&raw.map_err(|e| e.to_string())?).map_err(|e| e.to_string())
        })
        .collect()
    }

    pub fn save(&self, kind: &str, value: Value) -> Result<Value, String> {
        self.save_table(entity_table(kind)?, value)
    }

    /// 模型供应商密钥经认证加密后保存，不混入前端快照。
    pub fn provider_secret(&self, provider_id: &str) -> Result<String, String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        let encrypted: Option<String> = conn
            .query_row(
                "SELECT secret FROM provider_credentials WHERE provider_id=?1",
                [provider_id],
                |row| row.get(0),
            )
            .optional()
            .map_err(|e| e.to_string())?;
        encrypted
            .map(|secret| {
                crate::credential_vault::decrypt(
                    &self.workspace_id,
                    &format!("provider:{provider_id}"),
                    &secret,
                )
            })
            .transpose()
            .map(Option::unwrap_or_default)
    }

    /// 供应商配置与新密钥在同一 SQLite 事务内提交；None 表示保留已有密钥。
    pub fn save_provider_with_secret(
        &self,
        value: Value,
        secret: Option<&str>,
    ) -> Result<Value, String> {
        if secret.is_some_and(|value| value.len() > 64 * 1024) {
            return Err("API Key 过长".into());
        }
        let mut conn = self.conn.lock().map_err(|e| e.to_string())?;
        let tx = conn.transaction().map_err(|e| e.to_string())?;
        let output = Self::save_in_transaction(&tx, &self.workspace_id, "providers", value, false)?;
        if let Some(secret) = secret {
            let provider_id = text(&output, "id");
            if secret.is_empty() {
                tx.execute(
                    "DELETE FROM provider_credentials WHERE provider_id=?1",
                    [provider_id],
                )
                .map_err(|e| e.to_string())?;
            } else {
                tx.execute(
                    "INSERT INTO provider_credentials(provider_id,secret,updated_at_ms) VALUES(?1,?2,?3) \
                     ON CONFLICT(provider_id) DO UPDATE SET secret=excluded.secret,updated_at_ms=excluded.updated_at_ms",
                    params![provider_id, crate::credential_vault::encrypt(
                        &self.workspace_id,
                        &format!("provider:{provider_id}"),
                        secret,
                    )?, chrono::Utc::now().timestamp_millis()],
                )
                .map_err(|e| e.to_string())?;
            }
        }
        tx.commit().map_err(|e| e.to_string())?;
        Ok(output)
    }

    /// 远端写入前使用同一落库规则校验，事务回滚，不发布草稿。
    pub fn validate_save(&self, kind: &str, value: Value) -> Result<(), String> {
        let mut conn = self.conn.lock().map_err(|e| e.to_string())?;
        let tx = conn.transaction().map_err(|e| e.to_string())?;
        Self::save_in_transaction(&tx, &self.workspace_id, entity_table(kind)?, value, false)?;
        tx.rollback().map_err(|e| e.to_string())
    }

    /// 在同一事务中校验输入快照并发布结果，避免同步或索引仅保存部分数据。
    pub fn save_batch(
        &self,
        changes: Vec<(&str, Value)>,
        expected: Vec<(&str, String, i64)>,
        trusted_remote: bool,
    ) -> Result<Vec<Value>, String> {
        self.save_batch_with_scope(changes, expected, trusted_remote, None)
    }

    pub fn save_zentao_snapshot(
        &self,
        changes: Vec<(&str, Value)>,
        expected: Vec<(&str, String, i64)>,
        connection: &str,
    ) -> Result<Vec<Value>, String> {
        self.save_batch_with_scope(changes, expected, true, Some(connection))
    }

    /// 已核验远端转派成功后，在版本保护下移除个人 BUG 缓存。
    pub fn remove_transferred_bug(&self, bug: &Value, connection: &Value) -> Result<(), String> {
        let mut conn = self.conn.lock().map_err(|e| e.to_string())?;
        let tx = conn.transaction().map_err(|e| e.to_string())?;
        for (table, value) in [("bugs", bug), ("connections", connection)] {
            let revision: i64 = tx
                .query_row(
                    &format!("SELECT revision FROM {table} WHERE id=?1"),
                    [text(value, "id")],
                    |row| row.get(0),
                )
                .map_err(|_| "BUG 或连接已删除，请重新同步")?;
            if value["revision"].as_i64() != Some(revision) {
                return Err("BUG 或连接已变化，请重新同步".into());
            }
        }
        tx.execute("DELETE FROM bugs WHERE id=?1", [text(bug, "id")])
            .map_err(|e| e.to_string())?;
        tx.execute(
            "DELETE FROM entity_history WHERE entity_type='bugs' AND entity_id=?1",
            [text(bug, "id")],
        )
        .map_err(|e| e.to_string())?;
        tx.commit().map_err(|e| e.to_string())
    }

    /// 完整读取后一次发布当前连接 BUG；同步失败不清除既有缓存。
    pub fn save_bug_snapshot(
        &self,
        changes: Vec<Value>,
        connection: &Value,
    ) -> Result<Vec<Value>, String> {
        self.save_bug_snapshot_for_account(changes, connection, text(connection, "syncAccount"))
    }

    pub fn save_bug_snapshot_for_account(
        &self,
        changes: Vec<Value>,
        connection: &Value,
        account: &str,
    ) -> Result<Vec<Value>, String> {
        let mut conn = self.conn.lock().map_err(|e| e.to_string())?;
        let tx = conn.transaction().map_err(|e| e.to_string())?;
        let id = text(connection, "id");
        let revision: i64 = tx
            .query_row("SELECT revision FROM connections WHERE id=?1", [id], |r| {
                r.get(0)
            })
            .map_err(|_| "禅道连接已删除")?;
        if connection["revision"].as_i64() != Some(revision) {
            return Err("禅道连接已变化，请重新同步".into());
        }
        crate::assignment_inbox::reconcile(&tx, id, account, "bug", &changes)?;
        let keep: std::collections::HashSet<_> = changes.iter().map(|v| text(v, "id")).collect();
        let ids = {
            let mut stmt = tx
                .prepare("SELECT id FROM bugs WHERE connection_id=?1")
                .map_err(|e| e.to_string())?;
            let rows = stmt
                .query_map([id], |r| r.get::<_, String>(0))
                .map_err(|e| e.to_string())?;
            rows.collect::<Result<Vec<_>, _>>()
                .map_err(|e| e.to_string())?
        };
        for removed in ids.iter().filter(|v| !keep.contains(v.as_str())) {
            tx.execute("DELETE FROM bugs WHERE id=?1", [removed])
                .map_err(|e| e.to_string())?;
            tx.execute(
                "DELETE FROM entity_history WHERE entity_type='bugs' AND entity_id=?1",
                [removed],
            )
            .map_err(|e| e.to_string())?;
        }
        let mut output = vec![];
        for mut value in changes {
            if text(&value, "connectionId") != id {
                return Err("BUG 连接范围不一致".into());
            }
            let previous: Option<(i64, String)> = tx
                .query_row(
                    "SELECT revision,data FROM bugs WHERE id=?1",
                    [text(&value, "id")],
                    |row| Ok((row.get(0)?, row.get(1)?)),
                )
                .optional()
                .map_err(|e| e.to_string())?;
            if let Some((revision, raw)) = previous {
                if value["revision"].as_i64() != Some(revision) {
                    return Err("数据已被修改，请刷新后重试".into());
                }
                let old = decode_entity(&self.workspace_id, "bugs", text(&value, "id"), &raw)?;
                // 无变化同步保留版本与本地时间，避免已打开的操作表单误报冲突。
                // 仅忽略存储生成的时间；远端版本及全部业务字段仍参与比较。
                for key in ["createdAt", "updatedAt"] {
                    value[key] = old[key].clone();
                }
                if value == old {
                    output.push(old);
                    continue;
                }
            }
            output.push(Self::save_in_transaction(
                &tx,
                &self.workspace_id,
                "bugs",
                value,
                true,
            )?);
        }
        let mut latest = connection.clone();
        if !account.is_empty() {
            latest["syncAccount"] = json!(account);
        }
        latest["lastBugSync"] = json!(chrono::Utc::now().timestamp_millis());
        Self::save_in_transaction(&tx, &self.workspace_id, "connections", latest, true)?;
        tx.commit().map_err(|e| e.to_string())?;
        Ok(output)
    }

    fn save_batch_with_scope(
        &self,
        changes: Vec<(&str, Value)>,
        expected: Vec<(&str, String, i64)>,
        trusted_remote: bool,
        connection: Option<&str>,
    ) -> Result<Vec<Value>, String> {
        let mut conn = self.conn.lock().map_err(|e| e.to_string())?;
        let tx = conn.transaction().map_err(|e| e.to_string())?;
        for (kind, id, revision) in expected {
            let table = entity_table(kind)?;
            let actual: Option<i64> = tx
                .query_row(
                    &format!("SELECT revision FROM {table} WHERE id=?1"),
                    [&id],
                    |row| row.get(0),
                )
                .optional()
                .map_err(|e| e.to_string())?;
            if actual != Some(revision) {
                return Err("输入数据已修改或删除，请重新执行操作".into());
            }
        }
        let keep_projects: Option<std::collections::HashSet<String>> = connection.map(|connection| {
            changes
                .iter()
                .filter(|(kind, value)| {
                    *kind == "project"
                        && text(value, "source") == "zentao"
                        && text(value, "connectionId") == connection
                })
                .map(|(_, value)| text(value, "id").to_owned())
                .collect()
        });
        if let Some(connection) = connection {
            let account = changes
                .iter()
                .find(|(kind, value)| *kind == "connection" && text(value, "id") == connection)
                .map(|(_, value)| text(value, "syncAccount"))
                .unwrap_or("");
            let tasks = changes
                .iter()
                .filter(|(kind, value)| {
                    *kind == "task" && text(value, "connectionId") == connection
                })
                .map(|(_, value)| value.clone())
                .collect::<Vec<_>>();
            crate::assignment_inbox::reconcile(&tx, connection, account, "task", &tasks)?;
            // 仅在整轮远端读取成功后，对当前连接发布的工作项快照做差集清理。
            let keep: std::collections::HashSet<&str> = changes
                .iter()
                .filter(|(kind, value)| {
                    *kind == "task"
                        && text(value, "source") == "zentao"
                        && text(value, "connectionId") == connection
                })
                .map(|(_, value)| text(value, "id"))
                .collect();
            let ids = {
                let mut statement = tx.prepare("SELECT id FROM tasks WHERE source='zentao' AND json_extract(data,'$.connectionId')=?1").map_err(|e| e.to_string())?;
                let rows = statement
                    .query_map([connection], |row| row.get::<_, String>(0))
                    .map_err(|e| e.to_string())?;
                rows.collect::<Result<Vec<_>, _>>()
                    .map_err(|e| e.to_string())?
            };
            for id in ids.into_iter().filter(|id| !keep.contains(id.as_str())) {
                tx.execute("DELETE FROM tasks WHERE id=?1", [&id])
                    .map_err(|e| e.to_string())?;
                tx.execute(
                    "DELETE FROM entity_history WHERE entity_type='tasks' AND entity_id=?1",
                    [&id],
                )
                .map_err(|e| e.to_string())?;
            }
        }
        let mut output = Vec::with_capacity(changes.len());
        for (kind, value) in changes {
            let table = entity_table(kind)?;
            let mode = if connection.is_some() && matches!(table, "tasks" | "projects") {
                SaveMode::ZentaoSnapshot
            } else {
                SaveMode::ordinary(trusted_remote)
            };
            output.push(Self::write_entity(&tx, &self.workspace_id, table, value, mode)?);
        }
        if let (Some(connection), Some(keep_projects)) = (connection, keep_projects.as_ref()) {
            let project_ids = {
                let mut statement = tx
                    .prepare(
                        "SELECT id FROM projects WHERE source='zentao' AND json_extract(data,'$.connectionId')=?1",
                    )
                    .map_err(|e| e.to_string())?;
                let rows = statement
                    .query_map([connection], |row| row.get::<_, String>(0))
                    .map_err(|e| e.to_string())?;
                rows.collect::<Result<Vec<_>, _>>()
                    .map_err(|e| e.to_string())?
            };
            for id in project_ids
                .into_iter()
                .filter(|id| !keep_projects.contains(id.as_str()))
            {
                // 若有自建本地任务曾关联该已删除的禅道项目，先解除项目引用以保留本地任务。
                tx.execute(
                    "UPDATE tasks SET project_id=NULL, revision=revision+1, data=json_set(json_remove(data,'$.projectId'),'$.revision',revision+1) WHERE project_id=?1 AND source='local'",
                    [&id],
                )
                .map_err(|e| e.to_string())?;
                tx.execute("DELETE FROM projects WHERE id=?1", [&id])
                    .map_err(|e| e.to_string())?;
                tx.execute(
                    "DELETE FROM entity_history WHERE entity_type='projects' AND entity_id=?1",
                    [&id],
                )
                .map_err(|e| e.to_string())?;
            }
        }
        tx.commit().map_err(|e| e.to_string())?;
        Ok(output)
    }

    pub fn delete(&self, kind: &str, id: &str, revision: Option<i64>) -> Result<(), String> {
        let table = entity_table(kind)?;
        let mut conn = self.conn.lock().map_err(|e| e.to_string())?;
        let tx = conn.transaction().map_err(|e| e.to_string())?;
        let revision = revision.ok_or("删除需要记录版本，请刷新重试")?;
        if table == "conversations" {
            let current: Option<i64> = tx
                .query_row(
                    "SELECT revision FROM conversations WHERE id=?1",
                    [id],
                    |row| row.get(0),
                )
                .optional()
                .map_err(|e| e.to_string())?;
            if current != Some(revision) {
                return Err("记录已修改或删除，请刷新重试".into());
            }
            let active: i64 = tx
                .query_row(
                    "SELECT COUNT(*) FROM messages WHERE conversation_id=?1 AND status='streaming'",
                    [id],
                    |row| row.get(0),
                )
                .map_err(|e| e.to_string())?;
            if active > 0 {
                return Err("请先停止生成，再删除会话".into());
            }
            tx.execute(
                "DELETE FROM entity_history WHERE entity_type='messages' AND entity_id IN (SELECT id FROM messages WHERE conversation_id=?1)",
                [id],
            )
            .map_err(|e| e.to_string())?;
            tx.execute("DELETE FROM messages WHERE conversation_id=?1", [id])
                .map_err(|e| e.to_string())?;
        }
        let changed = tx
            .execute(
                &format!("DELETE FROM {table} WHERE id=?1 AND revision=?2"),
                params![id, revision],
            )
            .map_err(|_| "该记录仍被引用，请先解除关联或停用".to_string())?;
        if changed == 0 {
            return Err("记录已修改或删除，请刷新重试".into());
        }
        tx.execute(
            "DELETE FROM entity_history WHERE entity_type=?1 AND entity_id=?2",
            params![table, id],
        )
        .map_err(|e| e.to_string())?;
        if matches!(table, "tasks" | "bugs") {
            let kind = if table == "tasks" { "task" } else { "bug" };
            tx.execute("UPDATE assignment_notifications SET read_at=?1 WHERE kind=?2 AND entity_id=?3 AND read_at IS NULL", params![chrono::Utc::now().timestamp_millis(),kind,id]).map_err(|e|e.to_string())?;
        }
        tx.commit().map_err(|e| e.to_string())?;
        Ok(())
    }
    fn install_agent_presets_once(&self) -> Result<(), String> {
        let mut conn = self.conn.lock().map_err(|e| e.to_string())?;
        let tx = conn.transaction().map_err(|e| e.to_string())?;
        let installed: bool = tx
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM settings WHERE key='agent-presets-v1')",
                [],
                |row| row.get(0),
            )
            .map_err(|e| e.to_string())?;
        if installed {
            return Ok(());
        }
        let model: Option<String> = tx.query_row("SELECT m.id FROM models m JOIN providers p ON m.provider_id=p.id WHERE json_extract(m.data,'$.enabled')=1 AND json_extract(p.data,'$.enabled')=1 AND json_extract(m.data,'$.capability') IN ('chat','vision') ORDER BY CASE json_extract(m.data,'$.capability') WHEN 'chat' THEN 0 ELSE 1 END,m.id LIMIT 1", [], |row| row.get(0)).optional().map_err(|e|e.to_string())?;
        for agent in crate::agent_presets::agents(model.as_deref().unwrap_or("")) {
            let exists: bool = tx
                .query_row(
                    "SELECT EXISTS(SELECT 1 FROM agents WHERE id=?1)",
                    [text(&agent, "id")],
                    |row| row.get(0),
                )
                .map_err(|e| e.to_string())?;
            if !exists {
                Self::save_in_transaction(&tx, &self.workspace_id, "agents", agent, false)?;
            }
        }
        tx.execute(
            "INSERT INTO settings(key,value) VALUES('agent-presets-v1','true')",
            [],
        )
        .map_err(|e| e.to_string())?;
        tx.commit().map_err(|e| e.to_string())
    }

    pub fn open_default() -> Result<Self, String> {
        let home = dirs::home_dir().ok_or("无法确定用户目录")?;
        let default = home.join(DEFAULT_DATA_DIR);
        let legacy = home.join(LEGACY_DATA_DIR);
        migrate_legacy_default(&legacy, &default)?;
        let bootstrap = default.join("bootstrap.json");
        if bootstrap.exists() {
            let config: Value =
                serde_json::from_slice(&fs::read(&bootstrap).map_err(|e| e.to_string())?)
                    .map_err(|e| format!("启动配置损坏：{e}"))?;
            let root = PathBuf::from(config["dataRoot"].as_str().ok_or("启动配置缺少路径")?);
            if !root.join("current.json").exists() {
                return Err("配置的数据目录不可用，请重新选择原数据目录".into());
            }
            return Self::open_at(root);
        }
        if default.join("current.json").exists() {
            return Err("发现已有数据但启动配置缺失，请恢复启动配置".into());
        }
        let store = Self::open_at(default.clone())?;
        atomic_json(
            &bootstrap,
            &json!({"configVersion":1,"dataRoot":store.root,"workspaceId":store.workspace_id}),
        )?;
        Ok(store)
    }

    pub fn open_at(root: PathBuf) -> Result<Self, String> {
        fs::create_dir_all(&root).map_err(|e| e.to_string())?;
        let root = root.canonicalize().map_err(|e| e.to_string())?;
        let lock = OpenOptions::new()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(root.join("workspace.lock"))
            .map_err(|e| e.to_string())?;
        lock.try_lock_exclusive()
            .map_err(|_| "该工作空间已由另一个应用进程打开".to_string())?;
        let locator = root.join("current.json");
        let existing = locator.exists();
        let current: Value = if existing {
            serde_json::from_slice(&fs::read(&locator).map_err(|e| e.to_string())?)
                .map_err(|e| e.to_string())?
        } else {
            if root.join("workspaces").exists() {
                return Err("工作空间定位文件丢失，禁止自动创建空库".into());
            }
            json!({"workspaceId":uuid::Uuid::now_v7().to_string(),"generationId":uuid::Uuid::now_v7().to_string()})
        };
        let workspace_id = current["workspaceId"]
            .as_str()
            .ok_or("无效工作空间定位")?
            .to_owned();
        let generation_id = current["generationId"].as_str().ok_or("无效数据代定位")?;
        uuid::Uuid::parse_str(&workspace_id).map_err(|_| "无效工作空间 ID")?;
        uuid::Uuid::parse_str(generation_id).map_err(|_| "无效数据代 ID")?;
        let generation = root
            .join("workspaces")
            .join(&workspace_id)
            .join("generations")
            .join(generation_id);
        if existing && !generation.join("workbench.sqlite3").is_file() {
            return Err("数据库文件缺失，禁止创建空库".into());
        }
        for directory in ["objects/sha256", "derived", "staging"] {
            fs::create_dir_all(generation.join(directory)).map_err(|e| e.to_string())?;
        }
        fs::create_dir_all(root.join("backups")).map_err(|e| e.to_string())?;
        let mut conn =
            Connection::open(generation.join("workbench.sqlite3")).map_err(|e| e.to_string())?;
        conn.execute_batch("PRAGMA foreign_keys=ON; PRAGMA journal_mode=WAL; PRAGMA synchronous=FULL; PRAGMA busy_timeout=5000; PRAGMA secure_delete=ON; PRAGMA temp_store=MEMORY;").map_err(|e|e.to_string())?;
        let version: i64 = conn
            .query_row("PRAGMA user_version", [], |r| r.get(0))
            .map_err(|e| e.to_string())?;
        if version > SCHEMA_VERSION {
            return Err("该数据库由更新版本创建，请升级应用".into());
        }
        if version == 0 {
            let sql = include_str!("../migrations/001_initial.sql");
            let tx = conn.transaction().map_err(|e| e.to_string())?;
            tx.execute_batch(sql).map_err(|e| e.to_string())?;
            tx.execute(
                "INSERT INTO schema_migrations VALUES(1,?1,?2)",
                params![
                    format!("{:x}", Sha256::digest(sql.as_bytes())),
                    chrono::Utc::now().timestamp_millis()
                ],
            )
            .map_err(|e| e.to_string())?;
            tx.execute_batch("PRAGMA user_version=1")
                .map_err(|e| e.to_string())?;
            tx.commit().map_err(|e| e.to_string())?;
        }
        if version < 2 {
            let sql = include_str!("../migrations/002_mail.sql");
            let tx = conn.transaction().map_err(|e| e.to_string())?;
            tx.execute_batch(sql).map_err(|e| e.to_string())?;
            tx.execute(
                "INSERT INTO schema_migrations VALUES(2,?1,?2)",
                params![
                    format!("{:x}", Sha256::digest(sql.as_bytes())),
                    chrono::Utc::now().timestamp_millis()
                ],
            )
            .map_err(|e| e.to_string())?;
            tx.execute_batch("PRAGMA user_version=2")
                .map_err(|e| e.to_string())?;
            tx.commit().map_err(|e| e.to_string())?;
        }
        if version < 3 {
            let sql = include_str!("../migrations/003_task_end.sql");
            let tx = conn.transaction().map_err(|e| e.to_string())?;
            tx.execute_batch(sql).map_err(|e| e.to_string())?;
            let rows = {
                let mut stmt = tx
                    .prepare("SELECT data FROM tasks")
                    .map_err(|e| e.to_string())?;
                let rows = stmt
                    .query_map([], |r| r.get::<_, String>(0))
                    .map_err(|e| e.to_string())?;
                rows.collect::<Result<Vec<_>, _>>()
                    .map_err(|e| e.to_string())?
            };
            for row in rows {
                let mut value: Value = serde_json::from_str(&row).map_err(|e| e.to_string())?;
                if value.get("dueDate").is_some() {
                    crate::data::migrate_task_end(&mut value);
                    if value["status"] == "closed" {
                        value["status"] = json!("done");
                        value["completedAt"] = value
                            .get("completedAt")
                            .filter(|v| v.is_i64())
                            .cloned()
                            .or_else(|| value.get("closedAt").filter(|v| v.is_i64()).cloned())
                            .unwrap_or(Value::Null);
                    }
                    Self::save_in_transaction(&tx, &workspace_id, "tasks", value, true)?;
                }
            }
            tx.execute(
                "INSERT INTO schema_migrations VALUES(3,?1,?2)",
                params![
                    format!("{:x}", Sha256::digest(sql.as_bytes())),
                    chrono::Utc::now().timestamp_millis()
                ],
            )
            .map_err(|e| e.to_string())?;
            tx.execute_batch("PRAGMA user_version=3")
                .map_err(|e| e.to_string())?;
            tx.commit().map_err(|e| e.to_string())?;
        }
        if version < 4 {
            let sql = include_str!("../migrations/004_bugs.sql");
            let tx = conn.transaction().map_err(|e| e.to_string())?;
            tx.execute_batch(sql).map_err(|e| e.to_string())?;
            tx.execute(
                "INSERT INTO schema_migrations VALUES(4,?1,?2)",
                params![
                    format!("{:x}", Sha256::digest(sql.as_bytes())),
                    chrono::Utc::now().timestamp_millis()
                ],
            )
            .map_err(|e| e.to_string())?;
            tx.execute_batch("PRAGMA user_version=4")
                .map_err(|e| e.to_string())?;
            tx.commit().map_err(|e| e.to_string())?;
        }
        if version < 5 {
            let sql = include_str!("../migrations/005_provider_credentials.sql");
            let tx = conn.transaction().map_err(|e| e.to_string())?;
            tx.execute_batch(sql).map_err(|e| e.to_string())?;
            tx.execute(
                "INSERT INTO schema_migrations VALUES(5,?1,?2)",
                params![
                    format!("{:x}", Sha256::digest(sql.as_bytes())),
                    chrono::Utc::now().timestamp_millis()
                ],
            )
            .map_err(|e| e.to_string())?;
            tx.execute_batch("PRAGMA user_version=5")
                .map_err(|e| e.to_string())?;
            tx.commit().map_err(|e| e.to_string())?;
        }
        if version < 6 {
            migrate_encrypted_credentials(&mut conn, &workspace_id)?;
        }
        verify_encryption_key(&conn, &workspace_id)?;
        finish_encryption_cleanup(&conn)?;
        if version < 7 {
            let sql = include_str!("../migrations/007_task_reminders.sql");
            let tx = conn.transaction().map_err(|e| e.to_string())?;
            tx.execute_batch(sql).map_err(|e| e.to_string())?;
            tx.execute(
                "INSERT INTO schema_migrations VALUES(7,?1,?2)",
                params![
                    format!("{:x}", Sha256::digest(sql.as_bytes())),
                    chrono::Utc::now().timestamp_millis()
                ],
            )
            .map_err(|e| e.to_string())?;
            tx.execute_batch("PRAGMA user_version=7")
                .map_err(|e| e.to_string())?;
            tx.commit().map_err(|e| e.to_string())?;
        }
        if version < 8 {
            let sql = include_str!("../migrations/008_task_statuses.sql");
            let tx = conn.transaction().map_err(|e| e.to_string())?;
            tx.execute_batch(sql).map_err(|e| e.to_string())?;
            if tx
                .prepare("PRAGMA foreign_key_check")
                .map_err(|e| e.to_string())?
                .query([])
                .map_err(|e| e.to_string())?
                .next()
                .map_err(|e| e.to_string())?
                .is_some()
            {
                return Err("任务状态升级关联校验失败".into());
            }
            tx.execute(
                "INSERT INTO schema_migrations VALUES(8,?1,?2)",
                params![
                    format!("{:x}", Sha256::digest(sql.as_bytes())),
                    chrono::Utc::now().timestamp_millis()
                ],
            )
            .map_err(|e| e.to_string())?;
            tx.execute_batch("PRAGMA user_version=8")
                .map_err(|e| e.to_string())?;
            tx.commit().map_err(|e| e.to_string())?;
        }
        if version < 9 {
            let sql = include_str!("../migrations/009_prompts.sql");
            let tx = conn.transaction().map_err(|e| e.to_string())?;
            tx.execute_batch(sql).map_err(|e| e.to_string())?;
            tx.execute(
                "INSERT INTO schema_migrations VALUES(9,?1,?2)",
                params![
                    format!("{:x}", Sha256::digest(sql.as_bytes())),
                    chrono::Utc::now().timestamp_millis()
                ],
            )
            .map_err(|e| e.to_string())?;
            tx.execute_batch("PRAGMA user_version=9")
                .map_err(|e| e.to_string())?;
            tx.commit().map_err(|e| e.to_string())?;
        }
        if version < 10 {
            let sql = include_str!("../migrations/010_meetings.sql");
            let tx = conn.transaction().map_err(|e| e.to_string())?;
            tx.execute_batch(sql).map_err(|e| e.to_string())?;
            tx.execute(
                "INSERT INTO schema_migrations VALUES(10,?1,?2)",
                params![
                    format!("{:x}", Sha256::digest(sql.as_bytes())),
                    chrono::Utc::now().timestamp_millis()
                ],
            )
            .map_err(|e| e.to_string())?;
            tx.execute_batch("PRAGMA user_version=10")
                .map_err(|e| e.to_string())?;
            tx.commit().map_err(|e| e.to_string())?;
        }
        if version < 11 {
            let sql = include_str!("../migrations/011_meeting_transcription_state.sql");
            let tx = conn.transaction().map_err(|e| e.to_string())?;
            // schema 10 的开发构建有缺列和已含列两种状态；只给缺列库执行补列。
            let has_column: bool = tx
                .query_row(
                    "SELECT EXISTS(SELECT 1 FROM pragma_table_info('meeting_audio_chunks') WHERE name='full_transcribed')",
                    [],
                    |row| row.get(0),
                )
                .map_err(|e| e.to_string())?;
            if !has_column {
                tx.execute_batch(sql).map_err(|e| e.to_string())?;
            }
            tx.execute(
                "INSERT INTO schema_migrations VALUES(11,?1,?2)",
                params![
                    format!("{:x}", Sha256::digest(sql.as_bytes())),
                    chrono::Utc::now().timestamp_millis()
                ],
            )
            .map_err(|e| e.to_string())?;
            tx.execute_batch("PRAGMA user_version=11")
                .map_err(|e| e.to_string())?;
            tx.commit().map_err(|e| e.to_string())?;
        }
        if version < 12 {
            let sql = include_str!("../migrations/012_assignment_notifications.sql");
            let tx = conn.transaction().map_err(|e| e.to_string())?;
            tx.execute_batch(sql).map_err(|e| e.to_string())?;
            tx.execute(
                "INSERT INTO schema_migrations VALUES(12,?1,?2)",
                params![
                    format!("{:x}", Sha256::digest(sql.as_bytes())),
                    chrono::Utc::now().timestamp_millis()
                ],
            )
            .map_err(|e| e.to_string())?;
            tx.execute_batch("PRAGMA user_version=12")
                .map_err(|e| e.to_string())?;
            tx.commit().map_err(|e| e.to_string())?;
        }
        if version < 13 {
            let sql = include_str!("../migrations/013_local_bugs.sql");
            let tx = conn.transaction().map_err(|e| e.to_string())?;
            tx.execute_batch(sql).map_err(|e| e.to_string())?;
            tx.execute(
                "INSERT INTO schema_migrations VALUES(13,?1,?2)",
                params![
                    format!("{:x}", Sha256::digest(sql.as_bytes())),
                    chrono::Utc::now().timestamp_millis()
                ],
            )
            .map_err(|e| e.to_string())?;
            tx.execute_batch("PRAGMA user_version=13")
                .map_err(|e| e.to_string())?;
            tx.commit().map_err(|e| e.to_string())?;
        }
        if version < 14 {
            let sql = include_str!("../migrations/014_shared_tables.sql");
            let tx = conn.transaction().map_err(|e| e.to_string())?;
            tx.execute_batch(sql).map_err(|e| e.to_string())?;
            tx.execute(
                "INSERT INTO schema_migrations VALUES(14,?1,?2)",
                params![
                    format!("{:x}", Sha256::digest(sql.as_bytes())),
                    chrono::Utc::now().timestamp_millis()
                ],
            )
            .map_err(|e| e.to_string())?;
            tx.execute_batch("PRAGMA user_version=14")
                .map_err(|e| e.to_string())?;
            tx.commit().map_err(|e| e.to_string())?;
        }
        if version < 15 {
            let sql = include_str!("../migrations/015_shared_table_groups.sql");
            let tx = conn.transaction().map_err(|e| e.to_string())?;
            tx.execute_batch(sql).map_err(|e| e.to_string())?;
            tx.execute(
                "INSERT INTO schema_migrations VALUES(15,?1,?2)",
                params![
                    format!("{:x}", Sha256::digest(sql.as_bytes())),
                    chrono::Utc::now().timestamp_millis()
                ],
            )
            .map_err(|e| e.to_string())?;
            tx.execute_batch("PRAGMA user_version=15")
                .map_err(|e| e.to_string())?;
            tx.commit().map_err(|e| e.to_string())?;
        }
        if version < 16 {
            let sql = include_str!("../migrations/016_app_credentials.sql");
            let tx = conn.transaction().map_err(|e| e.to_string())?;
            tx.execute_batch(sql).map_err(|e| e.to_string())?;
            tx.execute(
                "INSERT INTO schema_migrations VALUES(16,?1,?2)",
                params![
                    format!("{:x}", Sha256::digest(sql.as_bytes())),
                    chrono::Utc::now().timestamp_millis()
                ],
            )
            .map_err(|e| e.to_string())?;
            tx.execute_batch("PRAGMA user_version=16")
                .map_err(|e| e.to_string())?;
            tx.commit().map_err(|e| e.to_string())?;
        }
        if version < 17 {
            let sql = include_str!("../migrations/017_password_vault.sql");
            let tx = conn.transaction().map_err(|e| e.to_string())?;
            tx.execute_batch(sql).map_err(|e| e.to_string())?;
            tx.execute(
                "INSERT INTO schema_migrations VALUES(17,?1,?2)",
                params![
                    format!("{:x}", Sha256::digest(sql.as_bytes())),
                    chrono::Utc::now().timestamp_millis()
                ],
            )
            .map_err(|e| e.to_string())?;
            tx.execute_batch("PRAGMA user_version=17")
                .map_err(|e| e.to_string())?;
            tx.commit().map_err(|e| e.to_string())?;
        }
        if version < 18 {
            let sql = include_str!("../migrations/018_requirements.sql");
            let tx = conn.transaction().map_err(|e| e.to_string())?;
            tx.execute_batch(sql).map_err(|e| e.to_string())?;
            tx.execute(
                "INSERT INTO schema_migrations VALUES(18,?1,?2)",
                params![
                    format!("{:x}", Sha256::digest(sql.as_bytes())),
                    chrono::Utc::now().timestamp_millis()
                ],
            )
            .map_err(|e| e.to_string())?;
            tx.execute_batch("PRAGMA user_version=18")
                .map_err(|e| e.to_string())?;
            tx.commit().map_err(|e| e.to_string())?;
        }
        if version < 19 {
            let sql = include_str!("../migrations/019_requirement_media.sql");
            let tx = conn.transaction().map_err(|e| e.to_string())?;
            crate::requirements::upgrade_media(&tx).map_err(|e| e.to_string())?;
            tx.execute_batch(sql).map_err(|e| e.to_string())?;
            tx.execute(
                "INSERT INTO schema_migrations VALUES(19,?1,?2)",
                params![
                    format!("{:x}", Sha256::digest(sql.as_bytes())),
                    chrono::Utc::now().timestamp_millis()
                ],
            )
            .map_err(|e| e.to_string())?;
            tx.execute_batch("PRAGMA user_version=19")
                .map_err(|e| e.to_string())?;
            tx.commit().map_err(|e| e.to_string())?;
        }
        if version < 20 {
            let sql = include_str!("../migrations/020_open_source_tools.sql");
            let tx = conn.transaction().map_err(|e| e.to_string())?;
            tx.execute_batch(sql).map_err(|e| e.to_string())?;
            tx.execute(
                "INSERT INTO schema_migrations VALUES(20,?1,?2)",
                params![
                    format!("{:x}", Sha256::digest(sql.as_bytes())),
                    chrono::Utc::now().timestamp_millis()
                ],
            )
            .map_err(|e| e.to_string())?;
            tx.execute_batch("PRAGMA user_version=20")
                .map_err(|e| e.to_string())?;
            tx.commit().map_err(|e| e.to_string())?;
        }
        if version < 21 {
            let sql = include_str!("../migrations/021_open_source_tool_kinds.sql");
            let tx = conn.transaction().map_err(|e| e.to_string())?;
            tx.execute_batch(sql).map_err(|e| e.to_string())?;
            tx.execute("INSERT INTO schema_migrations VALUES(21,?1,?2)", params![format!("{:x}", Sha256::digest(sql.as_bytes())), chrono::Utc::now().timestamp_millis()]).map_err(|e| e.to_string())?;
            tx.execute_batch("PRAGMA user_version=21").map_err(|e| e.to_string())?;
            tx.commit().map_err(|e| e.to_string())?;
        }
        if version < 22 {
            let sql = include_str!("../migrations/022_agent_hub.sql");
            let tx = conn.transaction().map_err(|e| e.to_string())?;
            tx.execute_batch(sql).map_err(|e| e.to_string())?;
            tx.execute("INSERT INTO schema_migrations VALUES(22,?1,?2)", params![format!("{:x}", Sha256::digest(sql.as_bytes())), chrono::Utc::now().timestamp_millis()]).map_err(|e| e.to_string())?;
            tx.execute_batch("PRAGMA user_version=22").map_err(|e| e.to_string())?;
            tx.commit().map_err(|e| e.to_string())?;
        }
        if version < 23 {
            let sql = include_str!("../migrations/023_agent_hub_project_folders.sql");
            conn.execute_batch("PRAGMA foreign_keys=OFF;")
                .map_err(|e| e.to_string())?;
            let migrate_res = (|| -> Result<(), String> {
                let tx = conn.transaction().map_err(|e| e.to_string())?;
                tx.execute_batch(sql).map_err(|e| e.to_string())?;
                tx.execute(
                    "INSERT INTO schema_migrations VALUES(23,?1,?2)",
                    params![
                        format!("{:x}", Sha256::digest(sql.as_bytes())),
                        chrono::Utc::now().timestamp_millis()
                    ],
                )
                .map_err(|e| e.to_string())?;
                tx.execute_batch("PRAGMA user_version=23")
                    .map_err(|e| e.to_string())?;
                tx.commit().map_err(|e| e.to_string())
            })();
            let fk_on_res = conn
                .execute_batch("PRAGMA foreign_keys=ON;")
                .map_err(|e| e.to_string());
            migrate_res?;
            fk_on_res?;
            let fk_violation: Option<String> = conn
                .query_row(
                    "SELECT 'table=' || \"table\" || ' rowid=' || rowid || ' parent=' || parent FROM pragma_foreign_key_check LIMIT 1",
                    [],
                    |r| r.get(0),
                )
                .optional()
                .map_err(|e| e.to_string())?;
            if let Some(msg) = fk_violation {
                return Err(format!("迁移 23 外键检查失败：{msg}"));
            }
        }
        if version < 24 {
            let sql = include_str!("../migrations/024_agent_hub_pin_archive.sql");
            let tx = conn.transaction().map_err(|e| e.to_string())?;
            tx.execute_batch(sql).map_err(|e| e.to_string())?;
            tx.execute(
                "INSERT INTO schema_migrations VALUES(24,?1,?2)",
                params![
                    format!("{:x}", Sha256::digest(sql.as_bytes())),
                    chrono::Utc::now().timestamp_millis()
                ],
            )
            .map_err(|e| e.to_string())?;
            tx.execute_batch("PRAGMA user_version=24")
                .map_err(|e| e.to_string())?;
            tx.commit().map_err(|e| e.to_string())?;
        }
        if version < 25 {
            let sql = include_str!("../migrations/025_agent_hub_dual_model.sql");
            let tx = conn.transaction().map_err(|e| e.to_string())?;
            tx.execute_batch(sql).map_err(|e| e.to_string())?;
            tx.execute(
                "INSERT INTO schema_migrations VALUES(25,?1,?2)",
                params![
                    format!("{:x}", Sha256::digest(sql.as_bytes())),
                    chrono::Utc::now().timestamp_millis()
                ],
            )
            .map_err(|e| e.to_string())?;
            tx.execute_batch("PRAGMA user_version=25")
                .map_err(|e| e.to_string())?;
            tx.commit().map_err(|e| e.to_string())?;
        }
        if version < 26 {
            let sql = include_str!("../migrations/026_http_client.sql");
            let tx = conn.transaction().map_err(|e| e.to_string())?;
            tx.execute_batch(sql).map_err(|e| e.to_string())?;
            tx.execute(
                "INSERT OR REPLACE INTO schema_migrations VALUES(26,?1,?2)",
                params![
                    format!("{:x}", Sha256::digest(sql.as_bytes())),
                    chrono::Utc::now().timestamp_millis()
                ],
            )
            .map_err(|e| e.to_string())?;
            tx.execute_batch("PRAGMA user_version=26")
                .map_err(|e| e.to_string())?;
            tx.commit().map_err(|e| e.to_string())?;
        }
        let integrity: String = conn
            .query_row("PRAGMA quick_check", [], |r| r.get(0))
            .map_err(|e| e.to_string())?;
        if integrity != "ok" {
            return Err(format!("数据库完整性检查失败：{integrity}"));
        }
        if !existing {
            atomic_json(&locator, &current)?;
        }
        let store = Self {
            root,
            generation,
            workspace_id,
            conn: Mutex::new(conn),
            _lock: lock,
        };
        store.install_agent_presets_once()?;
        let interrupted = {
            let conn = store.conn.lock().map_err(|e| e.to_string())?;
            let mut stmt = conn
                .prepare("SELECT data FROM messages WHERE status IN ('streaming','pending') ORDER BY rowid")
                .map_err(|e| e.to_string())?;
            let rows = stmt
                .query_map([], |r| r.get::<_, String>(0))
                .map_err(|e| e.to_string())?;
            let mut list = Vec::new();
            for row in rows {
                let mut value: Value =
                    serde_json::from_str(&row.map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
                value["status"] = json!("interrupted");
                list.push(("message", value));
            }
            list
        };
        if !interrupted.is_empty() {
            store.save_batch(interrupted, vec![], false)?;
        }
        // 应用重启时将 Agent Hub 遗留活动运行标为 uncertain，绝不自动重放。
        {
            let conn = store.conn.lock().map_err(|e| e.to_string())?;
            let now = chrono::Utc::now().timestamp_millis();
            let _ = conn.execute(
                "UPDATE agent_hub_runs SET status='uncertain', error_code='app_restarted', error_message='应用重启，上次运行结果未确认，请检查工作树后再继续', ended_at=?1 WHERE status IN ('queued','starting','running','awaiting_permission','cancelling')",
                params![now],
            );
            let _ = conn.execute(
                "UPDATE agent_hub_conversations SET status='paused', updated_at=?1 WHERE status IN ('planning','implementing','reviewing')",
                params![now],
            );
        }
        Ok(store)
    }

    pub(crate) fn entity(&self, kind: &str, id: &str) -> Result<Value, String> {
        let table = entity_table(kind)?;
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        let raw: String = conn
            .query_row(&format!("SELECT data FROM {table} WHERE id=?1"), [id], |r| {
                r.get(0)
            })
            .optional()
            .map_err(|e| e.to_string())?
            .ok_or_else(|| "配置不存在".to_string())?;
        decode_entity(&self.workspace_id, table, id, &raw)
    }

    /// 托盘摘要仅查询未完成任务与是否有任务，避免每 30 秒全表反序列化与解密。
    pub(crate) fn tray_tasks_snapshot(&self) -> Result<(Vec<Value>, bool), String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        let has_any: bool = conn
            .query_row("SELECT EXISTS(SELECT 1 FROM tasks)", [], |r| r.get(0))
            .map_err(|e| e.to_string())?;
        if !has_any {
            return Ok((Vec::new(), false));
        }
        let mut stmt = conn
            .prepare("SELECT data FROM tasks WHERE status!='done' ORDER BY rowid")
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map([], |r| r.get::<_, String>(0))
            .map_err(|e| e.to_string())?;
        let mut tasks = Vec::new();
        for row in rows {
            tasks.push(
                serde_json::from_str(&row.map_err(|e| e.to_string())?)
                    .map_err(|e| e.to_string())?,
            );
        }
        Ok((tasks, true))
    }

    /// 流式回复中间落库仅原地刷新当前 streaming 消息正文，不递增版本或膨胀历史表。
    pub(crate) fn flush_streaming_message(&self, id: &str, content: &str) -> Result<(), String> {
        let mut conn = self.conn.lock().map_err(|e| e.to_string())?;
        let tx = conn.transaction().map_err(|e| e.to_string())?;
        let raw: Option<String> = tx
            .query_row(
                "SELECT data FROM messages WHERE id=?1 AND status='streaming'",
                [id],
                |r| r.get(0),
            )
            .optional()
            .map_err(|e| e.to_string())?;
        if let Some(raw) = raw {
            let mut value: Value = serde_json::from_str(&raw).map_err(|e| e.to_string())?;
            value["content"] = json!(content);
            value["updatedAt"] = json!(chrono::Utc::now().timestamp_millis());
            tx.execute(
                "UPDATE messages SET content=?1,data=?2 WHERE id=?3 AND status='streaming'",
                params![content, value.to_string(), id],
            )
            .map_err(|e| e.to_string())?;
            tx.commit().map_err(|e| e.to_string())?;
        }
        Ok(())
    }

    pub fn snapshot(&self) -> Result<Value, String> {
        self.snapshot_inner(false)
    }

    pub fn workspace_snapshot(&self) -> Result<Value, String> {
        self.snapshot_inner(true)
    }

    fn snapshot_inner(&self, include_local_bugs: bool) -> Result<Value, String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        let mut output = json!({"storagePath":self.root,"workspaceId":self.workspace_id});
        for (table, key) in [
            ("tasks", "tasks"),
            ("bugs", "bugs"),
            ("projects", "projects"),
            ("apps", "apps"),
            ("categories", "categories"),
            ("providers", "providers"),
            ("models", "models"),
            ("agents", "agents"),
            ("skills", "skills"),
            ("knowledge_bases", "knowledge"),
            ("conversations", "conversations"),
            ("messages", "messages"),
            ("documents", "documents"),
            ("connections", "connections"),
        ] {
            let mut stmt = conn
                .prepare(&format!("SELECT id,data FROM {table} ORDER BY rowid"))
                .map_err(|e| e.to_string())?;
            let rows = stmt
                .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))
                .map_err(|e| e.to_string())?;
            let mut values = vec![];
            for row in rows {
                let (id, raw) = row.map_err(|e| e.to_string())?;
                values.push(decode_entity(&self.workspace_id, table, &id, &raw)?);
            }
            output[key] = json!(values);
        }
        if include_local_bugs {
            output["bugs"]
                .as_array_mut()
                .ok_or("BUG 缓存无效")?
                .extend(crate::local_bugs::list(&conn)?);
        }
        Ok(output)
    }

    /// 看板与列表按游标分页读取任务，并返回当前筛选下的各状态总数。
    pub fn task_page(&self, query: Value) -> Result<Value, String> {
        let status = query
            .get("status")
            .and_then(Value::as_str)
            .unwrap_or("active");
        // 状态值拼入固定 SQL 片段；先做白名单校验，避免注入。
        let status_sql = match status {
            "all" => "",
            "active" => " AND COALESCE(json_extract(data,'$.closedWithoutCompletion'),0)=0",
            "closed" => {
                " AND status='done' AND COALESCE(json_extract(data,'$.closedWithoutCompletion'),0)=1"
            }
            "todo" => {
                " AND status='todo' AND COALESCE(json_extract(data,'$.closedWithoutCompletion'),0)=0"
            }
            "doing" => {
                " AND status='doing' AND COALESCE(json_extract(data,'$.closedWithoutCompletion'),0)=0"
            }
            "suspended" => {
                " AND status='suspended' AND COALESCE(json_extract(data,'$.closedWithoutCompletion'),0)=0"
            }
            "done" => {
                " AND status='done' AND COALESCE(json_extract(data,'$.closedWithoutCompletion'),0)=0"
            }
            _ => return Err("无效的任务状态".into()),
        };
        let limit = query
            .get("limit")
            .and_then(Value::as_u64)
            .unwrap_or(10)
            .clamp(1, 100) as usize;
        let project = query
            .get("projectId")
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim();
        let search = query
            .get("search")
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim();

        let mut filter_sql = String::new();
        let mut filter_params: Vec<rusqlite::types::Value> = vec![];
        if !project.is_empty() {
            filter_sql.push_str(" AND project_id=?");
            filter_params.push(rusqlite::types::Value::Text(project.to_string()));
        }
        if !search.is_empty() {
            filter_sql.push_str(
                " AND (title LIKE ? ESCAPE '\\' OR COALESCE(json_extract(data,'$.notes'),'') LIKE ? ESCAPE '\\')",
            );
            let pattern = like_pattern(search);
            filter_params.push(rusqlite::types::Value::Text(pattern.clone()));
            filter_params.push(rusqlite::types::Value::Text(pattern));
        }

        let mut cursor_sql = String::new();
        let mut page_params: Vec<rusqlite::types::Value> = vec![];
        if let Some(cursor) = query.get("cursor").filter(|value| !value.is_null()) {
            let sort_order = cursor
                .get("sortOrder")
                .and_then(Value::as_f64)
                .ok_or("无效的分页游标")?;
            let id = cursor
                .get("id")
                .and_then(Value::as_str)
                .filter(|value| !value.is_empty())
                .ok_or("无效的分页游标")?;
            cursor_sql.push_str(" AND (COALESCE(json_extract(data,'$.sortOrder'),0), id) > (?, ?)");
            page_params.push(rusqlite::types::Value::Real(sort_order));
            page_params.push(rusqlite::types::Value::Text(id.to_string()));
        }

        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        let page_sql = format!(
            "SELECT id,data FROM tasks WHERE 1=1{filter_sql}{status_sql}{cursor_sql} \
             ORDER BY COALESCE(json_extract(data,'$.sortOrder'),0), id LIMIT ?"
        );
        let mut page_bind = filter_params.clone();
        page_bind.extend(page_params);
        page_bind.push(rusqlite::types::Value::Integer(limit as i64 + 1));
        let mut stmt = conn.prepare(&page_sql).map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map(rusqlite::params_from_iter(page_bind), |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
            })
            .map_err(|e| e.to_string())?;
        let mut tasks = vec![];
        for row in rows {
            let (id, raw) = row.map_err(|e| e.to_string())?;
            tasks.push(decode_entity(&self.workspace_id, "tasks", &id, &raw)?);
        }
        let has_more = tasks.len() > limit;
        tasks.truncate(limit);
        let next_cursor = if has_more {
            tasks.last().map(|task| {
                json!({
                    "sortOrder": task["sortOrder"].as_f64().unwrap_or(0.0),
                    "id": text(task, "id"),
                })
            })
        } else {
            None
        };

        let counts_sql = format!(
            "SELECT status, COALESCE(json_extract(data,'$.closedWithoutCompletion'),0), COUNT(*) \
             FROM tasks WHERE 1=1{filter_sql} GROUP BY 1,2"
        );
        let mut counts = json!({"todo":0,"doing":0,"suspended":0,"done":0,"closed":0});
        let mut stmt = conn.prepare(&counts_sql).map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map(rusqlite::params_from_iter(filter_params), |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, i64>(1)?,
                    row.get::<_, i64>(2)?,
                ))
            })
            .map_err(|e| e.to_string())?;
        for row in rows {
            let (status, closed, count) = row.map_err(|e| e.to_string())?;
            let key = if closed != 0 {
                "closed"
            } else {
                status.as_str()
            };
            if let Some(current) = counts.get(key).and_then(Value::as_i64) {
                counts[key] = json!(current + count);
            }
        }
        Ok(json!({"tasks": tasks, "counts": counts, "nextCursor": next_cursor}))
    }

    /// 明确切换远端身份时，连接与指派基线在同一事务中更新。
    pub fn save_connection_with_assignment_reset(&self, value: Value) -> Result<Value, String> {
        let mut conn = self.conn.lock().map_err(|e| e.to_string())?;
        let tx = conn.transaction().map_err(|e| e.to_string())?;
        let saved =
            Self::save_in_transaction(&tx, &self.workspace_id, "connections", value, false)?;
        let id = text(&saved, "id");
        tx.execute(
            "DELETE FROM assignment_notifications WHERE connection_id=?1",
            [id],
        )
        .map_err(|e| e.to_string())?;
        tx.execute("DELETE FROM assignment_scopes WHERE connection_id=?1", [id])
            .map_err(|e| e.to_string())?;
        tx.commit().map_err(|e| e.to_string())?;
        Ok(saved)
    }

    fn save_table(&self, table: &str, value: Value) -> Result<Value, String> {
        self.save_with_origin(table, value, None)
    }

    pub(crate) fn save_with_origin(
        &self,
        table: &str,
        value: Value,
        origin: Option<&crate::requirements::Origin>,
    ) -> Result<Value, String> {
        let mut conn = self.conn.lock().map_err(|e| e.to_string())?;
        let tx = conn.transaction().map_err(|e| e.to_string())?;
        let mut value = value;
        if origin.is_some() {
            crate::requirement_files::store_for_task(&tx, &mut value)?;
        }
        let output = Self::save_in_transaction(&tx, &self.workspace_id, table, value, false)?;
        if let Some(origin) = origin {
            if table != "tasks" || output["revision"] != 1 || output["id"] != origin.id {
                return Err("需求只能转换为新任务".into());
            }
            origin.link(&tx, &self.workspace_id, &origin.id)?;
        }
        // 本机主动创建的禅道执行不属于新指派；仅更新已有账号基线。
        if table == "tasks" && text(&output, "source") == "zentao" {
            tx.execute("INSERT OR IGNORE INTO assignment_members(connection_id,account,kind,remote_id) SELECT connection_id,account,kind,?1 FROM assignment_scopes WHERE connection_id=?2 AND account=?3 AND kind='task'", params![text(&output,"remoteId"),text(&output,"connectionId"),text(&output,"remoteExecutionOwnerAccount")]).map_err(|e|e.to_string())?;
        }
        tx.commit().map_err(|e| e.to_string())?;
        Ok(output)
    }

    /// 会议行动项与本地任务在同一事务落库，禁止经此入口创建远端关联或覆盖既有任务。
    pub(crate) fn create_local_task_in_transaction(
        tx: &rusqlite::Transaction<'_>,
        workspace: &str,
        value: Value,
    ) -> Result<Value, String> {
        if text(&value, "source") != "local"
            || ["projectId", "remoteId", "remoteType", "connectionId"]
                .iter()
                .any(|key| value.get(*key).is_some_and(|field| !field.is_null()))
        {
            return Err("会议行动项只能创建未关联项目的本地任务".into());
        }
        let id = text(&value, "id");
        if id.is_empty() {
            return Err("会议行动项任务标识不能为空".into());
        }
        let exists: bool = tx
            .query_row("SELECT EXISTS(SELECT 1 FROM tasks WHERE id=?1)", [id], |row| row.get(0))
            .map_err(|error| error.to_string())?;
        if exists {
            return Err("该本地任务已存在，不能重复创建".into());
        }
        Self::save_in_transaction(tx, workspace, "tasks", value, false)
    }

    pub(crate) fn save_in_transaction(
        tx: &rusqlite::Transaction<'_>,
        workspace: &str,
        table: &str,
        value: Value,
        trusted_remote: bool,
    ) -> Result<Value, String> {
        Self::write_entity(
            tx,
            workspace,
            table,
            value,
            SaveMode::ordinary(trusted_remote),
        )
    }

    fn write_entity(
        tx: &rusqlite::Transaction<'_>,
        workspace: &str,
        table: &str,
        mut value: Value,
        mode: SaveMode,
    ) -> Result<Value, String> {
        let trusted_remote = mode != SaveMode::Local;
        if !value.is_object() {
            return Err("数据必须是对象".into());
        }
        if table == "tasks" {
            value.as_object_mut().unwrap().remove("dueDate");
            for key in ["startAt", "endAt", "scheduleDate"] {
                value[key] = Value::Null;
            }
            if let Some(schedule) = value.get("schedule").filter(|s| !s.is_null()).cloned() {
                value["timezone"] = schedule["timezone"].clone();
                if text(&schedule, "kind") == "timed" {
                    let start = chrono::DateTime::parse_from_rfc3339(text(&schedule, "start"))
                        .map_err(|_| "开始时间必须包含时区偏移")?;
                    value["startAt"] = json!(start.timestamp_millis());
                    if let Some(end) = optional(&schedule, "end") {
                        value["endAt"] = json!(chrono::DateTime::parse_from_rfc3339(&end)
                            .map_err(|_| "结束时间无效")?
                            .timestamp_millis());
                    }
                } else if text(&schedule, "kind") == "all_day" {
                    let start =
                        chrono::NaiveDate::parse_from_str(text(&schedule, "start"), "%Y-%m-%d")
                            .map_err(|_| "全天开始日期无效")?;
                    if let Some(end) = optional(&schedule, "end") {
                        let end = chrono::NaiveDate::parse_from_str(&end, "%Y-%m-%d")
                            .map_err(|_| "全天结束日期无效")?;
                        if end <= start {
                            return Err("全天结束日期必须晚于开始日期".into());
                        }
                    }
                    value["scheduleDate"] = schedule["start"].clone();
                } else {
                    return Err("无效排期类型".into());
                }
            }
        }
        validate(&value, table)?;
        let id = optional(&value, "id").unwrap_or_else(|| uuid::Uuid::now_v7().to_string());
        let now = chrono::Utc::now().timestamp_millis();
        let previous: Option<(i64, String)> = tx
            .query_row(
                &format!("SELECT revision,data FROM {table} WHERE id=?1"),
                [&id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()
            .map_err(|e| e.to_string())?;
        let mut current_snapshot = None;
        let revision = if let Some((revision, old)) = &previous {
            if value.get("revision").and_then(Value::as_i64) != Some(*revision) {
                return Err("数据已被修改，请刷新后重试".into());
            }
            let old = decode_entity(workspace, table, &id, old)?;
            if !trusted_remote
                && text(&old, "source") == "zentao"
                && (text(&value, "source") != "zentao"
                    || ["projectId", "remoteId", "remoteType", "connectionId"]
                        .iter()
                        .any(|key| old.get(*key) != value.get(*key)))
            {
                return Err("禅道来源及项目关联只能通过同步更新".into());
            }
            value["createdAt"] = old["createdAt"].clone();
            if mode == SaveMode::ZentaoSnapshot {
                current_snapshot = Some(old);
            }
            revision + 1
        } else {
            if value
                .get("revision")
                .and_then(Value::as_i64)
                .is_some_and(|r| r > 0)
            {
                return Err("记录已被删除，请刷新后重试".into());
            }
            value["createdAt"] = json!(now);
            1
        };
        if table == "prompts" {
            // 内容历史由数据库旧值派生，禁止调用者注入或覆盖历史。
            let old = previous
                .as_ref()
                .map(|(_, raw)| serde_json::from_str::<Value>(raw))
                .transpose()
                .map_err(|e| e.to_string())?;
            let mut versions = old
                .as_ref()
                .and_then(|v| v["versions"].as_array())
                .cloned()
                .unwrap_or_default();
            if old
                .as_ref()
                .is_none_or(|v| v["content"] != value["content"])
            {
                versions.push(json!({"id":uuid::Uuid::now_v7().to_string(),"content":value["content"],"createdAt":now}));
            }
            if versions.len() > 30 {
                versions.drain(..versions.len() - 30);
            }
            value["versions"] = json!(versions);
        }
        value["id"] = json!(id);
        if table == "messages" && previous.is_none() {
            let sequence: i64 = tx
                .query_row(
                    "SELECT COALESCE(MAX(sequence),0)+1 FROM messages WHERE conversation_id=?1",
                    [text(&value, "conversationId")],
                    |r| r.get(0),
                )
                .map_err(|e| e.to_string())?;
            value["sequence"] = json!(sequence);
        } else if table == "messages" {
            let old: Value =
                serde_json::from_str(&previous.as_ref().unwrap().1).map_err(|e| e.to_string())?;
            value["sequence"] = old["sequence"].clone();
        }
        if ["tasks", "projects"].contains(&table) {
            if optional(&value, "source").is_none() {
                value["source"] = json!("local");
            }
            if optional(&value, "status").is_none() {
                value["status"] = json!("todo");
            }
        }
        if table == "tasks" {
            if optional(&value, "priority").is_none() {
                value["priority"] = json!("normal");
            }
            if optional(&value, "timezone").is_none() {
                value["timezone"] = json!("Asia/Shanghai");
            }
            let done = value["status"] == "done";
            let closed = done && value["closedWithoutCompletion"] == true;
            if !closed {
                value
                    .as_object_mut()
                    .unwrap()
                    .remove("closedWithoutCompletion");
            }
            if closed {
                value.as_object_mut().unwrap().remove("completedAtSource");
            }
            value["completedAt"] = if done && !closed {
                value
                    .get("completedAt")
                    .filter(|v| v.is_i64())
                    .cloned()
                    .unwrap_or_else(|| {
                        let old_done = previous
                            .as_ref()
                            .and_then(|(_, raw)| serde_json::from_str::<Value>(raw).ok())
                            .filter(|old| text(old, "status") == "done");
                        if trusted_remote && value.get("completedAt") == Some(&Value::Null) {
                            // 同步明确未知时可纠正旧版误用的导入时间。
                            Value::Null
                        } else if let Some(old) = old_done {
                            old.get("completedAt")
                                .filter(|v| v.is_i64())
                                .cloned()
                                .unwrap_or(Value::Null)
                        } else {
                            json!(now)
                        }
                    })
            } else {
                Value::Null
            };
            value.as_object_mut().unwrap().remove("closedAt");
        }
        if let Some(old) = current_snapshot {
            // 规范化后的全部业务字段参与比较，忽略落库时间。
            value["updatedAt"] = old["updatedAt"].clone();
            if value == old {
                return Ok(old);
            }
        }
        value["revision"] = json!(revision);
        value["updatedAt"] = json!(now);
        let stored_data = if table == "connections" {
            crate::credential_vault::encrypt_json(workspace, &format!("connections:{id}"), &value)?
        } else {
            value.to_string()
        };
        let mut columns = vec!["id".to_string(), "revision".to_string(), "data".to_string()];
        let mut vals = vec![
            rusqlite::types::Value::Text(id.clone()),
            rusqlite::types::Value::Integer(revision),
            rusqlite::types::Value::Text(stored_data.clone()),
        ];
        let fields: &[(&str, &str)] = match table {
            "prompts" => &[("title", "title")],
            "bugs" => &[
                ("title", "title"),
                ("connection_id", "connectionId"),
                ("remote_id", "remoteId"),
                ("status", "status"),
            ],
            "tasks" => &[
                ("title", "title"),
                ("project_id", "projectId"),
                ("source", "source"),
                ("status", "status"),
                ("priority", "priority"),
                ("start_at_ms", "startAt"),
                ("end_at_ms", "endAt"),
                ("schedule_date", "scheduleDate"),
                ("timezone", "timezone"),
            ],
            "projects" => &[("name", "name"), ("source", "source"), ("status", "status")],
            "apps" => &[
                ("name", "name"),
                ("category_id", "categoryId"),
                ("url", "url"),
            ],
            "models" => &[("name", "name"), ("provider_id", "providerId")],
            "agents" => &[("name", "name"), ("model_id", "modelId")],
            "knowledge_bases" => &[("name", "name"), ("embedding_model_id", "modelId")],
            "conversations" => &[
                ("title", "title"),
                ("agent_id", "agentId"),
                ("knowledge_base_id", "knowledgeId"),
            ],
            "messages" => &[
                ("conversation_id", "conversationId"),
                ("role", "role"),
                ("content", "content"),
                ("status", "status"),
                ("sequence", "sequence"),
            ],
            "documents" => &[
                ("knowledge_base_id", "knowledgeId"),
                ("name", "name"),
                ("status", "status"),
            ],
            _ => &[("name", "name")],
        };
        for (column, key) in fields {
            columns.push((*column).into());
            vals.push(match value.get(*key) {
                Some(Value::String(s)) if !s.is_empty() || *key == "content" => {
                    rusqlite::types::Value::Text(s.clone())
                }
                Some(Value::Number(n)) => {
                    rusqlite::types::Value::Integer(n.as_i64().ok_or("无效数值")?)
                }
                _ => rusqlite::types::Value::Null,
            });
        }
        if table == "categories" {
            columns.push("normalized_name".into());
            vals.push(rusqlite::types::Value::Text(
                text(&value, "name").trim().to_lowercase(),
            ));
        }
        if table == "knowledge_bases" {
            let model: String = tx
                .query_row(
                    "SELECT data FROM models WHERE id=?1",
                    [text(&value, "modelId")],
                    |r| r.get(0),
                )
                .map_err(|_| "请选择有效的向量模型")?;
            let model: Value = serde_json::from_str(&model).map_err(|e| e.to_string())?;
            if text(&model, "capability") != "embedding" {
                return Err("知识库必须选择向量模型".into());
            }
        }
        let updates = columns
            .iter()
            .skip(1)
            .map(|c| format!("{c}=excluded.{c}"))
            .collect::<Vec<_>>()
            .join(",");
        let sql = format!(
            "INSERT INTO {table} ({}) VALUES ({}) ON CONFLICT(id) DO UPDATE SET {updates}",
            columns.join(","),
            vec!["?"; vals.len()].join(",")
        );
        tx.execute(&sql, rusqlite::params_from_iter(vals))
            .map_err(|e| format!("保存失败，请检查关联与字段：{e}"))?;
        if table == "agents" {
            tx.execute("DELETE FROM agent_skills WHERE agent_id=?1", [&id])
                .map_err(|e| e.to_string())?;
            if let Some(skills) = value["skillIds"].as_array() {
                for skill in skills {
                    tx.execute(
                        "INSERT INTO agent_skills VALUES(?1,?2)",
                        params![id, skill.as_str().ok_or("技能 ID 无效")?],
                    )
                    .map_err(|e| e.to_string())?;
                }
            }
        }
        tx.execute(
            "INSERT INTO entity_history VALUES(?1,?2,?3,?4,?5)",
            params![table, id, revision, stored_data, now],
        )
        .map_err(|e| e.to_string())?;
        if revision > 50 {
            tx.execute(
                "DELETE FROM entity_history WHERE entity_type=?1 AND entity_id=?2 AND revision<=?3",
                params![table, id, revision - 50],
            )
            .map_err(|e| e.to_string())?;
        }
        Ok(value)
    }

    fn delete_table(&self, table: &str, id: &str) -> Result<(), String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        let affected = conn
            .execute(&format!("DELETE FROM {table} WHERE id=?1"), [id])
            .map_err(|_| "该记录仍被其他数据引用，请先解除关联或停用".to_string())?;
        if affected == 0 {
            return Err("记录不存在".into());
        }
        Ok(())
    }

    pub fn backup(&self, destination: &Path) -> Result<(), String> {
        self.backup_with_progress(destination, |_| {})
    }

    pub(crate) fn backup_source(&self) -> BackupSource {
        BackupSource {
            generation: self.generation.clone(),
            workspace_id: self.workspace_id.clone(),
        }
    }

    pub fn backup_with_progress(
        &self,
        destination: &Path,
        progress: impl FnMut(BackupProgress),
    ) -> Result<(), String> {
        self.backup_source().write(destination, progress)
    }
}

impl BackupSource {
    pub(crate) fn write(
        &self,
        destination: &Path,
        mut progress: impl FnMut(BackupProgress),
    ) -> Result<(), String> {
        if destination.exists() {
            return Err("备份目标文件已存在，请选择其他文件名".into());
        }
        // SQLite 在线备份使用独立连接，导出期间页面仍可读写工作空间。
        let mut conn = Connection::open_with_flags(
            self.generation.join("workbench.sqlite3"),
            rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
        )
        .map_err(|e| format!("无法打开备份源数据库：{e}"))?;
        let source = conn.transaction().map_err(|e| e.to_string())?;
        // 固定 WAL 快照，避免录音、同步等持续写入反复重置备份进度。
        source
            .query_row("SELECT COUNT(*) FROM sqlite_schema", [], |row| {
                row.get::<_, i64>(0)
            })
            .map_err(|e| e.to_string())?;
        let staging = self
            .generation
            .join("staging")
            .join(format!("backup-{}.sqlite3", uuid::Uuid::now_v7()));
        let _staging_cleanup = TemporaryFile(staging.clone());
        let mut target = Connection::open(&staging).map_err(|e| e.to_string())?;
        let backup =
            rusqlite::backup::Backup::new(&source, &mut target).map_err(|e| e.to_string())?;
        progress(BackupProgress {
            phase: "database",
            completed: 0,
            total: 0,
        });
        let mut busy_since = None;
        loop {
            let result = backup.step(100).map_err(|e| e.to_string())?;
            let snapshot = backup.progress();
            progress(BackupProgress {
                phase: "database",
                completed: (snapshot.pagecount - snapshot.remaining).max(0) as u64,
                total: snapshot.pagecount.max(0) as u64,
            });
            match result {
                rusqlite::backup::StepResult::Done => break,
                rusqlite::backup::StepResult::More => busy_since = None,
                rusqlite::backup::StepResult::Busy | rusqlite::backup::StepResult::Locked => {
                    let started = busy_since.get_or_insert_with(std::time::Instant::now);
                    if started.elapsed() > std::time::Duration::from_secs(30) {
                        return Err("数据库持续繁忙，备份未完成，请稍后重试".into());
                    }
                    std::thread::sleep(std::time::Duration::from_millis(5));
                }
                _ => return Err("数据库备份返回未知状态".into()),
            }
        }
        drop(backup);
        // 排除高频流式事件日志，防止本地/远程备份包膨胀。
        let _ = target.execute_batch("DELETE FROM agent_hub_events;");
        drop(target);
        source.commit().map_err(|e| e.to_string())?;
        drop(conn);
        let mut files = vec![(staging.clone(), "workbench.sqlite3".to_string())];
        collect_files(
            &self.generation.join("objects"),
            &self.generation,
            &mut files,
        )?;
        let total = files.iter().try_fold(0u64, |sum, (path, _)| {
            let size = fs::metadata(path).map_err(|e| e.to_string())?.len();
            sum.checked_add(size)
                .ok_or_else(|| "备份文件总大小超出范围".to_string())
        })?;
        // 先收集内容再打开输出，避免把正在生成的 ZIP 收进备份自身。
        let archive_staging = destination.with_extension(format!("{}.tmp", uuid::Uuid::now_v7()));
        let _archive_cleanup = TemporaryFile(archive_staging.clone());
        let file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&archive_staging)
            .map_err(|e| e.to_string())?;
        let mut zip = zip::ZipWriter::new(file);
        let options = zip::write::SimpleFileOptions::default();
        let mut manifest = vec![];
        let mut completed = 0u64;
        let mut buffer = vec![0u8; 128 * 1024];
        progress(BackupProgress {
            phase: "packing",
            completed,
            total,
        });
        for (path, name) in files {
            let mut input = File::open(path).map_err(|e| e.to_string())?;
            let mut digest = Sha256::new();
            let mut size = 0u64;
            zip.start_file(&name, options).map_err(|e| e.to_string())?;
            loop {
                let count = input.read(&mut buffer).map_err(|e| e.to_string())?;
                if count == 0 {
                    break;
                }
                zip.write_all(&buffer[..count]).map_err(|e| e.to_string())?;
                digest.update(&buffer[..count]);
                size += count as u64;
                completed += count as u64;
                progress(BackupProgress {
                    phase: "packing",
                    completed,
                    total,
                });
            }
            manifest
                .push(json!({"path":name,"size":size,"sha256":format!("{:x}",digest.finalize())}));
        }
        zip.start_file("manifest.json", options)
            .map_err(|e| e.to_string())?;
        zip.write_all(json!({"formatVersion":1,"schemaVersion":SCHEMA_VERSION,"workspaceId":self.workspace_id,"files":manifest}).to_string().as_bytes()).map_err(|e|e.to_string())?;
        zip.finish()
            .map_err(|e| e.to_string())?
            .sync_all()
            .map_err(|e| e.to_string())?;
        // 同目录硬链接只发布完整备份，且不会覆盖并发创建的目标。
        fs::hard_link(&archive_staging, destination).map_err(|e| e.to_string())?;
        Ok(())
    }
}

/// 将旧版本默认工作空间一次性迁移到 `.perch`。使用同卷原子改名，避免
/// 两个目录同时被应用写入；旧目录仅在改名成功后消失。
fn migrate_legacy_default(legacy: &Path, default: &Path) -> Result<(), String> {
    if default.exists() || !legacy.exists() {
        return Ok(());
    }
    if !legacy.join("current.json").exists() && !legacy.join("bootstrap.json").exists() {
        return Ok(());
    }
    fs::rename(legacy, default).map_err(|error| format!("旧工作空间迁移失败：{error}"))?;
    let bootstrap = default.join("bootstrap.json");
    if bootstrap.exists() {
        let mut config: Value = serde_json::from_slice(
            &fs::read(&bootstrap).map_err(|error| format!("读取迁移配置失败：{error}"))?,
        )
        .map_err(|error| format!("迁移配置损坏：{error}"))?;
        if config["dataRoot"].as_str() == Some(legacy.to_string_lossy().as_ref()) {
            config["dataRoot"] = json!(default);
            atomic_json(&bootstrap, &config)?;
        }
    } else if default.join("current.json").exists() {
        let current: Value = serde_json::from_slice(
            &fs::read(default.join("current.json")).map_err(|error| error.to_string())?,
        )
        .map_err(|error| format!("工作空间定位损坏：{error}"))?;
        atomic_json(
            &bootstrap,
            &json!({"configVersion":1,"dataRoot":default,"workspaceId":current["workspaceId"]}),
        )?;
    }
    Ok(())
}

fn copy_natapp_data(source_root: &Path, target_root: &Path) -> Result<(), String> {
    let tools = source_root.join("tools");
    let source = tools.join("natapp");
    // 工具包和脱敏日志随数据目录迁移；运行时明文凭据不进入迁移副本或备份。
    for path in [&tools, &source] {
        match fs::symlink_metadata(path) {
            Ok(metadata) if metadata.is_dir() && !metadata.file_type().is_symlink() => (),
            Ok(_) => return Err("工具目录必须是普通目录，不能是符号链接".into()),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
            Err(error) => return Err(error.to_string()),
        }
    }
    for entry in walkdir::WalkDir::new(&source).follow_links(false) {
        let entry = entry.map_err(|error| error.to_string())?;
        if entry.file_type().is_symlink() {
            return Err("工具目录不允许符号链接".into());
        }
        let relative = entry
            .path()
            .strip_prefix(source_root)
            .map_err(|error| error.to_string())?;
        let destination = target_root.join(relative);
        if entry.file_type().is_dir() {
            fs::create_dir_all(&destination).map_err(|error| error.to_string())?;
            fs::set_permissions(
                &destination,
                fs::metadata(entry.path())
                    .map_err(|error| error.to_string())?
                    .permissions(),
            )
            .map_err(|error| error.to_string())?;
            continue;
        }
        if !entry.file_type().is_file() {
            return Err("工具目录包含不支持的文件类型".into());
        }
        let name = entry.file_name().to_string_lossy();
        if name == "config.ini" || name.ends_with(".tmp") || name.ends_with(".part") {
            continue;
        }
        fs::copy(entry.path(), &destination).map_err(|error| error.to_string())?;
        if Sha256::digest(fs::read(entry.path()).map_err(|error| error.to_string())?)
            != Sha256::digest(fs::read(&destination).map_err(|error| error.to_string())?)
        {
            return Err("工具数据复制校验失败".into());
        }
    }
    Ok(())
}

fn collect_files(
    directory: &Path,
    root: &Path,
    output: &mut Vec<(PathBuf, String)>,
) -> Result<(), String> {
    for entry in fs::read_dir(directory).map_err(|e| e.to_string())? {
        let entry = entry.map_err(|e| e.to_string())?;
        let kind = entry.file_type().map_err(|e| e.to_string())?;
        if kind.is_symlink() {
            return Err("管理目录不允许符号链接".into());
        }
        if kind.is_dir() {
            collect_files(&entry.path(), root, output)?;
        } else {
            output.push((
                entry.path(),
                entry
                    .path()
                    .strip_prefix(root)
                    .map_err(|e| e.to_string())?
                    .to_string_lossy()
                    .replace('\\', "/"),
            ));
        }
    }
    Ok(())
}

macro_rules! entity_api {
    ($save:ident,$delete:ident,$table:literal) => {
        impl Store {
            pub fn $save(&self, value: Value) -> Result<Value, String> {
                self.save_table($table, value)
            }
            pub fn $delete(&self, id: &str) -> Result<(), String> {
                self.delete_table($table, id)
            }
        }
    };
}
entity_api!(save_task, delete_task, "tasks");
entity_api!(save_project, delete_project, "projects");
entity_api!(save_app, delete_app, "apps");
entity_api!(save_category, delete_category, "categories");
entity_api!(save_provider, delete_provider, "providers");
entity_api!(save_model, delete_model, "models");
entity_api!(save_agent, delete_agent, "agents");
entity_api!(save_skill, delete_skill, "skills");
entity_api!(
    save_knowledge_base,
    delete_knowledge_base,
    "knowledge_bases"
);
entity_api!(save_conversation, delete_conversation, "conversations");
entity_api!(save_message, delete_message, "messages");
entity_api!(save_document, delete_document, "documents");

fn entity_table(kind: &str) -> Result<&'static str, String> {
    match kind {
        "prompt" => Ok("prompts"),
        "task" => Ok("tasks"),
        "bug" => Ok("bugs"),
        "project" => Ok("projects"),
        "app" => Ok("apps"),
        "category" => Ok("categories"),
        "provider" => Ok("providers"),
        "model" => Ok("models"),
        "agent" => Ok("agents"),
        "skill" => Ok("skills"),
        "knowledge" => Ok("knowledge_bases"),
        "conversation" => Ok("conversations"),
        "message" => Ok("messages"),
        "document" => Ok("documents"),
        "connection" => Ok("connections"),
        _ => Err("未知实体类型".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn legacy_credentials_workspace(root: &Path) -> (String, PathBuf) {
        let workspace = uuid::Uuid::now_v7().to_string();
        let generation_id = uuid::Uuid::now_v7().to_string();
        let generation = root
            .join("workspaces")
            .join(&workspace)
            .join("generations")
            .join(&generation_id);
        fs::create_dir_all(&generation).unwrap();
        atomic_json(
            &root.join("current.json"),
            &json!({"workspaceId":workspace,"generationId":generation_id}),
        )
        .unwrap();
        let database = generation.join("workbench.sqlite3");
        let conn = Connection::open(&database).unwrap();
        for sql in [
            include_str!("../migrations/001_initial.sql"),
            include_str!("../migrations/002_mail.sql"),
            include_str!("../migrations/003_task_end.sql"),
            include_str!("../migrations/004_bugs.sql"),
            include_str!("../migrations/005_provider_credentials.sql"),
        ] {
            conn.execute_batch(sql).unwrap();
        }
        conn.execute_batch("PRAGMA user_version=5").unwrap();
        conn.execute(
            "INSERT INTO providers VALUES('model','模型',1,?1)",
            [json!({"id":"model","name":"模型","revision":1}).to_string()],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO provider_credentials VALUES('model','fixture-model-api-key',1)",
            [],
        )
        .unwrap();
        let connection = json!({"id":"zentao","name":"禅道","revision":2,"loginAccount":"fixture-zentao-account","authMode":"account","rememberCredentials":true,"enabled":true,"hasCredential":true});
        conn.execute(
            "INSERT INTO connections VALUES('zentao','禅道',2,?1)",
            [connection.to_string()],
        )
        .unwrap();
        let mut history = connection;
        history["loginAccount"] = json!("fixture-historical-account");
        history["revision"] = json!(1);
        conn.execute(
            "INSERT INTO entity_history VALUES('connections','zentao',1,?1,1)",
            [history.to_string()],
        )
        .unwrap();
        conn.execute("INSERT INTO mail_accounts VALUES('mail',1,?1)", [json!({"id":"mail","revision":1,"username":"fixture-imap-account","smtpUsername":"fixture-smtp-account","hasImapCredential":true,"hasSmtpCredential":true}).to_string()]).unwrap();
        conn.execute("INSERT INTO settings VALUES('dingtalk-caldav',?1)", [json!({"config":{"username":"fixture-caldav-account","enabled":true,"hasCredential":true},"events":[]}).to_string()]).unwrap();
        conn.execute(
            "INSERT INTO settings VALUES('mcp.connection.test',?1)",
            [json!({"id":"test","hasSecrets":true,"enabled":true}).to_string()],
        )
        .unwrap();
        drop(conn);
        (workspace, database)
    }

    fn assert_fixture_credentials_absent(bytes: &[u8]) {
        for marker in [
            "fixture-model-api-key",
            "fixture-zentao-account",
            "fixture-historical-account",
            "fixture-imap-account",
            "fixture-smtp-account",
            "fixture-caldav-account",
        ] {
            assert!(
                !bytes
                    .windows(marker.len())
                    .any(|window| window == marker.as_bytes()),
                "未清理凭据明文：{marker}"
            );
        }
    }

    #[test]
    fn schema_six_encrypts_existing_credentials_and_cleans_database_and_wal() {
        let root = tempfile::tempdir().unwrap();
        let (workspace, database) = legacy_credentials_workspace(root.path());
        assert!(fs::read(&database)
            .unwrap()
            .windows(21)
            .any(|window| window == b"fixture-model-api-key"));
        let store = Store::open_at(root.path().to_path_buf()).unwrap();
        let connection = store.snapshot().unwrap()["connections"][0].clone();
        assert_eq!(connection["loginAccount"], "fixture-zentao-account");
        assert_eq!(connection["revision"], 2);
        assert_eq!(connection["authMode"], "account");
        assert_eq!(connection["rememberCredentials"], true);
        assert_eq!(connection["enabled"], true);
        assert_eq!(connection["hasCredential"], false);
        assert_eq!(
            store.provider_secret("model").unwrap(),
            "fixture-model-api-key"
        );
        {
            let conn = store.conn.lock().unwrap();
            let history: String = conn.query_row("SELECT data FROM entity_history WHERE entity_type='connections' AND entity_id='zentao'", [], |row| row.get(0)).unwrap();
            let history =
                crate::credential_vault::decrypt_json(&workspace, "connections:zentao", &history)
                    .unwrap();
            assert_eq!(history["loginAccount"], "fixture-historical-account");
            assert_eq!(history["revision"], 1);
            let mail: String = conn
                .query_row(
                    "SELECT data FROM mail_accounts WHERE id='mail'",
                    [],
                    |row| row.get(0),
                )
                .unwrap();
            let mail =
                crate::credential_vault::decrypt_json(&workspace, "mail_accounts:mail", &mail)
                    .unwrap();
            assert_eq!(mail["username"], "fixture-imap-account");
            assert_eq!(mail["smtpUsername"], "fixture-smtp-account");
            assert_eq!(mail["hasImapCredential"], false);
            assert_eq!(mail["hasSmtpCredential"], false);
            let calendar: String = conn
                .query_row(
                    "SELECT value FROM settings WHERE key='dingtalk-caldav'",
                    [],
                    |row| row.get(0),
                )
                .unwrap();
            let calendar = crate::credential_vault::decrypt_json(
                &workspace,
                "settings:dingtalk-caldav",
                &calendar,
            )
            .unwrap();
            assert_eq!(calendar["config"]["username"], "fixture-caldav-account");
            assert_eq!(calendar["config"]["enabled"], true);
            assert_eq!(calendar["config"]["hasCredential"], false);
            let mcp: String = conn
                .query_row(
                    "SELECT value FROM settings WHERE key='mcp.connection.test'",
                    [],
                    |row| row.get(0),
                )
                .unwrap();
            assert_eq!(
                serde_json::from_str::<Value>(&mcp).unwrap()["hasSecrets"],
                false
            );
            assert_eq!(
                conn.query_row("PRAGMA user_version", [], |row| row.get::<_, i64>(0))
                    .unwrap(),
                crate::storage::SCHEMA_VERSION
            );
        }
        assert_fixture_credentials_absent(&fs::read(&database).unwrap());
        let wal = database.with_file_name("workbench.sqlite3-wal");
        if wal.exists() {
            assert_fixture_credentials_absent(&fs::read(&wal).unwrap());
        }
        drop(store);
        let store = Store::open_at(root.path().to_path_buf()).unwrap();
        assert_eq!(
            store.provider_secret("model").unwrap(),
            "fixture-model-api-key"
        );
        let mut updated = connection;
        updated["loginAccount"] = json!("fixture-new-account");
        let updated = store.save("connection", updated).unwrap();
        assert_eq!(updated["revision"], 3);
        assert_eq!(store.snapshot().unwrap()["connections"][0], updated);
        let history: String = store
            .conn
            .lock()
            .unwrap()
            .query_row(
                "SELECT data FROM entity_history WHERE entity_type='connections' AND revision=3",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert!(!history.contains("fixture-new-account"));
        assert_eq!(
            crate::credential_vault::decrypt_json(&workspace, "connections:zentao", &history)
                .unwrap(),
            updated
        );
    }

    #[test]
    fn encrypted_records_reject_ciphertext_replacement_and_plaintext_fallback() {
        let root = tempfile::tempdir().unwrap();
        let store = Store::open_at(root.path().to_path_buf()).unwrap();
        for id in ["one", "two"] {
            store
                .save(
                    "connection",
                    json!({"id":id,"name":id,"loginAccount":format!("account-{id}")}),
                )
                .unwrap();
            store
                .save_provider_with_secret(
                    json!({"id":id,"name":id}),
                    Some(&format!("api-key-{id}")),
                )
                .unwrap();
        }
        {
            let conn = store.conn.lock().unwrap();
            conn.execute("UPDATE connections SET data=(SELECT data FROM connections WHERE id='one') WHERE id='two'", []).unwrap();
            conn.execute("UPDATE provider_credentials SET secret=(SELECT secret FROM provider_credentials WHERE provider_id='one') WHERE provider_id='two'", []).unwrap();
        }
        assert!(store.snapshot().is_err());
        assert!(store.provider_secret("two").is_err());
        assert_eq!(store.provider_secret("one").unwrap(), "api-key-one");
        store
            .conn
            .lock()
            .unwrap()
            .execute(
                "UPDATE connections SET data=?1 WHERE id='two'",
                [json!({"id":"two","name":"two","revision":1}).to_string()],
            )
            .unwrap();
        assert!(store.snapshot().is_err());
    }

    #[test]
    fn encrypted_backup_contains_no_secrets_or_key_and_requires_matching_local_key() {
        let root = tempfile::tempdir().unwrap();
        let source = root.path().join("source");
        let (workspace, _) = legacy_credentials_workspace(&source);
        let store = Store::open_at(source.clone()).unwrap();
        let archive = root.path().join("backup.zip");
        store.backup(&archive).unwrap();
        let mut zip = zip::ZipArchive::new(File::open(&archive).unwrap()).unwrap();
        assert_eq!(zip.len(), 2);
        for index in 0..zip.len() {
            let mut entry = zip.by_index(index).unwrap();
            assert!(["workbench.sqlite3", "manifest.json"].contains(&entry.name()));
            let mut bytes = Vec::new();
            std::io::Read::read_to_end(&mut entry, &mut bytes).unwrap();
            assert_fixture_credentials_absent(&bytes);
        }
        drop(zip);
        let restored = Store::restore_to(&archive, &root.path().join("restored")).unwrap();
        assert_eq!(
            restored.provider_secret("model").unwrap(),
            "fixture-model-api-key"
        );
        drop(restored);
        drop(store);
        let key = crate::credential_vault::test_key_path(&workspace);
        let held = key.with_extension("held");
        fs::rename(&key, &held).unwrap();
        assert!(Store::open_at(source.clone()).is_err());
        assert!(!key.exists(), "缺失密钥时禁止创建替代密钥");
        let target = root.path().join("missing-key-restore");
        assert!(Store::restore_to(&archive, &target).is_err());
        assert!(!target.join("current.json").exists());
        assert!(!key.exists());
        fs::rename(held, key).unwrap();
        assert_eq!(
            Store::open_at(source)
                .unwrap()
                .provider_secret("model")
                .unwrap(),
            "fixture-model-api-key"
        );
    }

    #[test]
    fn provider_metadata_and_encrypted_secret_rollback_together() {
        let root = tempfile::tempdir().unwrap();
        let store = Store::open_at(root.path().to_path_buf()).unwrap();
        let provider = store
            .save_provider_with_secret(json!({"name":"原配置"}), Some("original-key"))
            .unwrap();
        store.conn.lock().unwrap().execute_batch("CREATE TEMP TRIGGER refuse_credential_change BEFORE UPDATE ON provider_credentials BEGIN SELECT RAISE(ABORT, 'fixture refusal'); END;").unwrap();
        let mut changed = provider.clone();
        changed["name"] = json!("未提交配置");
        assert!(store
            .save_provider_with_secret(changed, Some("replacement-key"))
            .is_err());
        assert_eq!(
            store.provider_secret(text(&provider, "id")).unwrap(),
            "original-key"
        );
        assert_eq!(store.snapshot().unwrap()["providers"][0], provider);
        assert_eq!(
            store
                .conn
                .lock()
                .unwrap()
                .query_row(
                    "SELECT COUNT(*) FROM entity_history WHERE entity_type='providers'",
                    [],
                    |row| row.get::<_, i64>(0)
                )
                .unwrap(),
            1
        );
        assert!(!store
            .snapshot()
            .unwrap()
            .to_string()
            .contains("original-key"));
    }

    #[test]
    fn task_page_paginates_with_cursor_counts_and_filters() {
        let root = tempfile::tempdir().unwrap();
        let store = Store::open_at(root.path().to_path_buf()).unwrap();
        for (id, title, status, sort_order, closed) in [
            ("a", "甲任务", "todo", 10, false),
            ("b", "乙任务", "todo", 20, false),
            ("c", "丙任务", "todo", 30, false),
            ("d", "丁任务", "done", 40, false),
            ("e", "戊任务", "done", 50, true),
        ] {
            let mut value = json!({
                "id": id,
                "title": title,
                "notes": "",
                "status": status,
                "source": "local",
                "sortOrder": sort_order,
            });
            if closed {
                value["closedWithoutCompletion"] = json!(true);
            }
            store.save("task", value).unwrap();
        }

        let first = store
            .task_page(json!({"status": "todo", "limit": 2}))
            .unwrap();
        assert_eq!(
            first["tasks"]
                .as_array()
                .unwrap()
                .iter()
                .map(|task| text(task, "id"))
                .collect::<Vec<_>>(),
            ["a", "b"]
        );
        assert_eq!(first["counts"]["todo"], 3);
        assert_eq!(first["counts"]["done"], 1);
        assert_eq!(first["counts"]["closed"], 1);
        assert_eq!(first["nextCursor"]["id"], "b");

        let second = store
            .task_page(json!({
                "status": "todo",
                "limit": 2,
                "cursor": first["nextCursor"].clone(),
            }))
            .unwrap();
        assert_eq!(
            second["tasks"]
                .as_array()
                .unwrap()
                .iter()
                .map(|task| text(task, "id"))
                .collect::<Vec<_>>(),
            ["c"]
        );
        assert!(second["nextCursor"].is_null());

        let done = store.task_page(json!({"status": "done"})).unwrap();
        assert_eq!(
            done["tasks"]
                .as_array()
                .unwrap()
                .iter()
                .map(|task| text(task, "id"))
                .collect::<Vec<_>>(),
            ["d"]
        );
        let closed = store.task_page(json!({"status": "closed"})).unwrap();
        assert_eq!(
            closed["tasks"]
                .as_array()
                .unwrap()
                .iter()
                .map(|task| text(task, "id"))
                .collect::<Vec<_>>(),
            ["e"]
        );
        let searched = store
            .task_page(json!({"status": "active", "search": "乙"}))
            .unwrap();
        assert_eq!(
            searched["tasks"]
                .as_array()
                .unwrap()
                .iter()
                .map(|task| text(task, "id"))
                .collect::<Vec<_>>(),
            ["b"]
        );
        assert_eq!(searched["counts"]["todo"], 1);
        assert_eq!(searched["counts"]["done"], 0);
        let all = store.task_page(json!({"status": "all"})).unwrap();
        assert_eq!(
            all["tasks"]
                .as_array()
                .unwrap()
                .iter()
                .map(|task| text(task, "id"))
                .collect::<Vec<_>>(),
            ["a", "b", "c", "d", "e"]
        );
        assert!(store.task_page(json!({"status": "unknown"})).is_err());
    }

    #[test]
    fn remote_preflight_validates_revision_without_publishing_changes() {
        let root = tempfile::tempdir().unwrap();
        let store = Store::open_at(root.path().to_path_buf()).unwrap();
        let original = store
            .save(
                "task",
                json!({"title":"原任务","status":"todo","source":"local"}),
            )
            .unwrap();
        let mut draft = original.clone();
        draft["title"] = json!("待回写标题");
        store.validate_save("task", draft.clone()).unwrap();
        assert_eq!(store.snapshot().unwrap()["tasks"][0], original);
        draft["revision"] = json!(0);
        assert!(store.validate_save("task", draft).is_err());
        assert_eq!(store.snapshot().unwrap()["tasks"][0], original);
    }
    #[test]
    fn agent_presets_are_once_only_and_preserve_edits_and_deletions() {
        let root = tempfile::tempdir().unwrap();
        let store = Store::open_at(root.path().to_path_buf()).unwrap();
        let snapshot = store.snapshot().unwrap();
        let agents = snapshot["agents"].as_array().unwrap();
        assert_eq!(agents.len(), 5);
        assert!(agents
            .iter()
            .all(|a| a["enabled"] == false && a["modelId"] == ""));
        let mut edited = agents[0].clone();
        edited["systemPrompt"] = json!("用户自己的提示词");
        store.save("agent", edited.clone()).unwrap();
        store
            .delete("agent", text(&agents[1], "id"), Some(1))
            .unwrap();
        drop(store);
        let store = Store::open_at(root.path().to_path_buf()).unwrap();
        let snapshot = store.snapshot().unwrap();
        assert_eq!(snapshot["agents"].as_array().unwrap().len(), 4);
        assert!(snapshot["agents"]
            .as_array()
            .unwrap()
            .iter()
            .any(|a| a["systemPrompt"] == "用户自己的提示词"));
    }
    #[test]
    fn agent_presets_select_an_enabled_chat_model_on_upgrade() {
        let root = tempfile::tempdir().unwrap();
        let store = Store::open_at(root.path().to_path_buf()).unwrap();
        let provider = store
            .save("provider", json!({"name":"Provider","enabled":true}))
            .unwrap();
        let model = store.save("model",json!({"name":"Chat","providerId":provider["id"],"capability":"chat","enabled":true})).unwrap();
        // 模拟尚未安装预置的旧工作空间。
        store.conn.lock().unwrap().execute_batch("DELETE FROM agents; DELETE FROM entity_history WHERE entity_type='agents'; DELETE FROM settings WHERE key='agent-presets-v1';").unwrap();
        drop(store);
        let store = Store::open_at(root.path().to_path_buf()).unwrap();
        let snapshot = store.snapshot().unwrap();
        let agents = snapshot["agents"].as_array().unwrap();
        assert_eq!(agents.len(), 5);
        assert!(agents
            .iter()
            .all(|a| a["modelId"] == model["id"] && a["enabled"] == true));
    }
    #[test]
    fn zentao_scope_pruning_is_atomic_and_connection_isolated() {
        let root = tempfile::tempdir().unwrap();
        let store = Store::open_at(root.path().to_path_buf()).unwrap();
        let connection = store.save("connection", json!({"name":"Zentao"})).unwrap();
        let connection_id = text(&connection, "id");
        let projects = store.save_batch(vec![
            ("project", json!({"name":"保留项目","source":"zentao","connectionId":connection_id,"remoteId":"101"})),
            ("project", json!({"name":"已删项目","source":"zentao","connectionId":connection_id,"remoteId":"102"})),
            ("project", json!({"name":"其他连接项目","source":"zentao","connectionId":"other","remoteId":"201"})),
            ("project", json!({"name":"本地项目","source":"local"})),
        ], vec![], true).unwrap();
        let deleted_project_id = text(&projects[1], "id");
        let values = store.save_batch(vec![
            ("task",json!({"title":"保留","source":"zentao","connectionId":connection_id,"projectId":text(&projects[0],"id")})),
            ("task",json!({"title":"关闭执行","source":"zentao","connectionId":connection_id,"projectId":deleted_project_id})),
            ("task",json!({"title":"关闭执行的任务","source":"zentao","connectionId":connection_id})),
            ("task",json!({"title":"其他连接","source":"zentao","connectionId":"other"})),
            ("task",json!({"title":"本地任务","source":"local","projectId":deleted_project_id})),
        ],vec![],true).unwrap();
        let expected = vec![("connection", connection_id.to_owned(), 1)];
        assert!(store
            .save_zentao_snapshot(
                vec![(
                    "task",
                    json!({"id":values[0]["id"],"revision":999,"title":"错误"})
                )],
                expected.clone(),
                connection_id
            )
            .is_err());
        assert_eq!(
            store.snapshot().unwrap()["tasks"].as_array().unwrap().len(),
            5
        );
        assert_eq!(
            store.snapshot().unwrap()["projects"].as_array().unwrap().len(),
            4
        );
        store
            .save_zentao_snapshot(
                vec![
                    ("project", projects[0].clone()),
                    ("task", values[0].clone()),
                ],
                expected,
                connection_id,
            )
            .unwrap();
        let remaining = store.snapshot().unwrap();
        assert_eq!(remaining["tasks"].as_array().unwrap().len(), 3);
        for title in ["保留", "其他连接", "本地任务"] {
            assert!(remaining["tasks"]
                .as_array()
                .unwrap()
                .iter()
                .any(|v| text(v, "title") == title));
        }
        let local_task = remaining["tasks"]
            .as_array()
            .unwrap()
            .iter()
            .find(|v| text(v, "title") == "本地任务")
            .unwrap();
        assert!(local_task.get("projectId").is_none_or(Value::is_null));
        assert_eq!(remaining["projects"].as_array().unwrap().len(), 3);
        for name in ["保留项目", "其他连接项目", "本地项目"] {
            assert!(remaining["projects"]
                .as_array()
                .unwrap()
                .iter()
                .any(|v| text(v, "name") == name));
        }
    }
    #[test]
    fn task_end_migration_preserves_schedule_and_revisions() {
        let root = tempfile::tempdir().unwrap();
        let store = Store::open_at(root.path().to_path_buf()).unwrap();
        let values = [
            json!({"title":"仅截止", "dueDate":"2026-09-08"}),
            json!({"title":"已有结束", "dueDate":"2026-09-01", "schedule":{"kind":"all_day","start":"2026-09-15","end":"2026-09-18","timezone":"Asia/Shanghai"}}),
            json!({"title":"无结束", "schedule":{"kind":"all_day","start":"2026-09-15","timezone":"Asia/Shanghai"}}),
        ];
        let mut saved = Vec::new();
        for value in &values {
            saved.push(store.save("task", value.clone()).unwrap());
        }
        {
            let conn = store.conn.lock().unwrap();
            conn.execute_batch("ALTER TABLE tasks ADD COLUMN due_date TEXT; DROP TABLE shared_tables; DROP TABLE shared_table_groups; DROP TABLE local_bugs; DROP TABLE meeting_segments; DROP TABLE meeting_audio_chunks; DROP TABLE meetings; DROP TABLE prompts; DROP TABLE bugs; DROP TABLE provider_credentials; DROP TABLE task_reminder_deliveries; DELETE FROM schema_migrations WHERE version>=3; DELETE FROM settings WHERE key IN ('credential-encryption-check','credential-encryption-cleanup-pending'); DROP TABLE IF EXISTS agent_hub_events; DROP TABLE IF EXISTS agent_hub_runs; DROP TABLE IF EXISTS agent_hub_native_bindings; DROP TABLE IF EXISTS agent_hub_messages; DROP TABLE IF EXISTS agent_hub_conversations; DROP TABLE IF EXISTS agent_hub_projects; DROP TABLE IF EXISTS agent_hub_usage_snapshots; DROP TABLE IF EXISTS agent_hub_connections; PRAGMA user_version=2;").unwrap();
            for (mut value, old) in saved.into_iter().zip(values) {
                if let Some(due) = old.get("dueDate") {
                    value["dueDate"] = due.clone();
                }
                conn.execute(
                    "UPDATE tasks SET data=?1,due_date=?2 WHERE id=?3",
                    params![
                        value.to_string(),
                        optional(&value, "dueDate"),
                        text(&value, "id")
                    ],
                )
                .unwrap();
            }
        }
        drop(store);
        let store = Store::open_at(root.path().to_path_buf()).unwrap();
        let snapshot = store.snapshot().unwrap();
        let tasks = snapshot["tasks"].as_array().unwrap();
        let task = tasks.iter().find(|v| v["title"] == "仅截止").unwrap();
        assert_eq!(task["schedule"]["end"], "2026-09-09");
        assert_eq!(task["revision"], 2);
        assert!(tasks.iter().all(|v| v.get("dueDate").is_none()));
        assert_eq!(
            tasks.iter().find(|v| v["title"] == "已有结束").unwrap()["schedule"]["end"],
            "2026-09-18"
        );
        assert!(
            tasks.iter().find(|v| v["title"] == "无结束").unwrap()["schedule"]
                .get("end")
                .is_none()
        );
        let conn = store.conn.lock().unwrap();
        assert_eq!(
            conn.query_row(
                "SELECT MAX(revision) FROM entity_history WHERE entity_id=?1",
                [text(task, "id")],
                |r| r.get::<_, i64>(0)
            )
            .unwrap(),
            2
        );
        assert!(conn.prepare("SELECT due_date FROM tasks").is_err());
    }

    #[test]
    fn persistence_revisions_and_relations() {
        let root = tempfile::tempdir().unwrap();
        let store = Store::open_at(root.path().to_path_buf()).unwrap();
        let project = store.save("project", json!({"name":"Project"})).unwrap();
        let task=store.save("task",json!({"title":"Task","projectId":project["id"],"schedule":{"kind":"timed","timezone":"Asia/Shanghai","start":"2026-09-07T23:00:00+08:00","end":"2026-09-08T01:00:00+08:00"}})).unwrap();
        assert!(store
            .delete("project", project["id"].as_str().unwrap(), Some(1))
            .is_err());
        let mut changed = task.clone();
        changed["status"] = json!("done");
        let saved = store.save("task", changed).unwrap();
        assert_eq!(saved["revision"], 2);
        assert!(store.save("task", task).is_err());
        assert!(saved["completedAt"].is_i64());
        drop(store);
        let reopened = Store::open_at(root.path().to_path_buf()).unwrap();
        assert_eq!(reopened.snapshot().unwrap()["tasks"][0]["status"], "done");
    }

    #[test]
    fn provider_secret_persists_without_snapshot_leak_and_follows_backup() {
        let sandbox = tempfile::tempdir().unwrap();
        let root = sandbox.path().join("data");
        let archive = sandbox.path().join("provider-backup.zip");
        let store = Store::open_at(root.clone()).unwrap();
        let provider = store
            .save_provider_with_secret(
                json!({
                    "id":"provider-local-secret",
                    "name":"测试供应商",
                    "baseUrl":"https://example.com/v1",
                    "protocol":"openai-responses",
                    "enabled":true
                }),
                Some("fixture-api-key"),
            )
            .unwrap();
        assert_eq!(
            store.provider_secret(text(&provider, "id")).unwrap(),
            "fixture-api-key"
        );
        assert!(!store
            .snapshot()
            .unwrap()
            .to_string()
            .contains("fixture-api-key"));
        let history: String = store
            .conn
            .lock()
            .unwrap()
            .query_row(
                "SELECT data FROM entity_history WHERE entity_type='providers' AND entity_id=?1",
                [text(&provider, "id")],
                |row| row.get(0),
            )
            .unwrap();
        assert!(!history.contains("fixture-api-key"));
        let mut changed = provider.clone();
        changed["name"] = json!("修改后仍保留密钥");
        let changed = store.save_provider_with_secret(changed, None).unwrap();
        assert_eq!(changed["revision"], 2);
        assert_eq!(
            store.provider_secret(text(&provider, "id")).unwrap(),
            "fixture-api-key"
        );
        store.backup(&archive).unwrap();
        drop(store);

        let reopened = Store::open_at(root).unwrap();
        assert_eq!(
            reopened.provider_secret(text(&provider, "id")).unwrap(),
            "fixture-api-key"
        );
        let restored = Store::restore_to(&archive, &sandbox.path().join("restored")).unwrap();
        assert_eq!(
            restored.provider_secret(text(&provider, "id")).unwrap(),
            "fixture-api-key"
        );
    }

    #[test]
    fn restores_legacy_backup_versions_and_migrates_deadline() {
        for version in [1, 2] {
            let sandbox = tempfile::tempdir().unwrap();
            let db = sandbox.path().join("old.sqlite3");
            let conn = Connection::open(&db).unwrap();
            conn.execute_batch(include_str!("../migrations/001_initial.sql"))
                .unwrap();
            if version == 2 {
                conn.execute_batch(include_str!("../migrations/002_mail.sql"))
                    .unwrap();
            }
            conn.execute_batch(&format!("PRAGMA user_version={version}"))
                .unwrap();
            let task = json!({"id":"old","title":"旧任务","source":"local","status":"todo","priority":"normal","timezone":"Asia/Shanghai","revision":1,"dueDate":"2026-09-08"});
            conn.execute("INSERT INTO tasks(id,title,source,status,priority,timezone,revision,due_date,data) VALUES('old','旧任务','local','todo','normal','Asia/Shanghai',1,'2026-09-08',?1)",[task.to_string()]).unwrap();
            drop(conn);
            let bytes = fs::read(db).unwrap();
            let archive = sandbox.path().join("old.zip");
            let mut zip = zip::ZipWriter::new(File::create(&archive).unwrap());
            let options = zip::write::SimpleFileOptions::default();
            zip.start_file("workbench.sqlite3", options).unwrap();
            zip.write_all(&bytes).unwrap();
            zip.start_file("manifest.json", options).unwrap();
            zip.write_all(json!({"formatVersion":1,"schemaVersion":version,"workspaceId":uuid::Uuid::now_v7().to_string(),"files":[{"path":"workbench.sqlite3","size":bytes.len(),"sha256":format!("{:x}",Sha256::digest(&bytes))}]}).to_string().as_bytes()).unwrap();
            zip.finish().unwrap();
            let restored = Store::restore_to(&archive, &sandbox.path().join("restored")).unwrap();
            let snapshot = restored.snapshot().unwrap();
            assert_eq!(snapshot["tasks"][0]["schedule"]["end"], "2026-09-09");
            assert!(snapshot["tasks"][0].get("dueDate").is_none());
            assert_eq!(
                restored
                    .conn
                    .lock()
                    .unwrap()
                    .query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0))
                    .unwrap(),
                crate::storage::SCHEMA_VERSION
            );
        }
    }

    #[test]
    fn backup_restore_and_copy_preserve_data() {
        let sandbox = tempfile::tempdir().unwrap();
        let store = Store::open_at(sandbox.path().join("source")).unwrap();
        store
            .save("skill", json!({"name":"Skill","content":"hello"}))
            .unwrap();
        let object = store.generation.join("objects/sha256/ab/test");
        fs::create_dir_all(object.parent().unwrap()).unwrap();
        fs::write(&object, b"sample").unwrap();
        let model_cache = store.root.join("models/meeting-speech/x-asr");
        fs::create_dir_all(&model_cache).unwrap();
        fs::write(model_cache.join("encoder.onnx"), b"model cache").unwrap();
        let archive = sandbox.path().join("backup.zip");
        store.backup(&archive).unwrap();
        let zip = zip::ZipArchive::new(File::open(&archive).unwrap()).unwrap();
        assert_eq!(zip.len(), 3);
        assert!(zip.file_names().all(|name| !name.starts_with("models/")));
        drop(zip);
        let restored = Store::restore_to(&archive, &sandbox.path().join("restore")).unwrap();
        assert_eq!(store.info()["workspaceId"], restored.info()["workspaceId"]);
        assert_ne!(
            store.info()["generationId"],
            restored.info()["generationId"]
        );
        assert_eq!(
            restored.snapshot().unwrap()["skills"][0]["content"],
            "hello"
        );
        assert_eq!(
            fs::read(restored.generation.join("objects/sha256/ab/test")).unwrap(),
            b"sample"
        );
        let copied = store
            .migrate_copy(&sandbox.path().join("migrated"))
            .unwrap();
        assert_eq!(copied.workspace_id, store.workspace_id);
        assert!(store.migrate_copy(&store.root.join("nested")).is_err());
    }

    #[test]
    fn backup_reports_database_pages_and_chunked_packing_bytes() {
        let sandbox = tempfile::tempdir().unwrap();
        let store = Store::open_at(sandbox.path().join("source")).unwrap();
        let object = store.generation.join("objects/progress-test.bin");
        let bytes = vec![42u8; 512 * 1024];
        fs::write(&object, &bytes).unwrap();
        let archive = sandbox.path().join("progress.zip");
        let mut events = Vec::new();
        store
            .backup_with_progress(&archive, |event| events.push(event))
            .unwrap();
        let database: Vec<_> = events.iter().filter(|p| p.phase == "database").collect();
        assert!(database
            .last()
            .is_some_and(|p| p.total > 0 && p.completed == p.total));
        let packing: Vec<_> = events.iter().filter(|p| p.phase == "packing").collect();
        assert!(packing
            .iter()
            .any(|p| p.completed > 0 && p.completed < p.total));
        assert!(packing.windows(2).all(|p| p[0].completed <= p[1].completed));
        assert!(packing
            .last()
            .is_some_and(|p| p.completed == p.total && p.total >= bytes.len() as u64));
        let restored = Store::restore_to(&archive, &sandbox.path().join("restored")).unwrap();
        assert_eq!(
            fs::read(restored.generation.join("objects/progress-test.bin")).unwrap(),
            bytes
        );
    }

    #[test]
    fn local_backup_export_keeps_an_isolated_snapshot() {
        let sandbox = tempfile::tempdir().unwrap();
        let store = Store::open_at(sandbox.path().join("source")).unwrap();
        store
            .conn
            .lock()
            .unwrap()
            .execute("INSERT INTO settings VALUES ('export-test', json_quote('before'))", [])
            .unwrap();
        let archive = store.generation.join("objects/export.zip");
        let mut wrote_during_export = false;
        store
            .backup_source()
            .write(&archive, |event| {
                if event.phase == "database" && !wrote_during_export {
                    store
                        .conn
                        .try_lock()
                        .unwrap()
                        .execute(
                            "UPDATE settings SET value=json_quote('after') WHERE key='export-test'",
                            [],
                        )
                        .unwrap();
                    wrote_during_export = true;
                }
            })
            .unwrap();
        assert!(wrote_during_export);
        let zip = zip::ZipArchive::new(File::open(&archive).unwrap()).unwrap();
        assert_eq!(zip.len(), 2);
        assert!(zip.file_names().all(|name| !name.ends_with(".tmp")));
        drop(zip);

        let restored = Store::restore_to(&archive, &sandbox.path().join("restored")).unwrap();
        for (workspace, expected) in [(&store, "after"), (&restored, "before")] {
            let value: String = workspace
                .conn
                .lock()
                .unwrap()
                .query_row(
                    "SELECT json_extract(value, '$') FROM settings WHERE key='export-test'",
                    [],
                    |row| row.get(0),
                )
                .unwrap();
            assert_eq!(value, expected);
        }
    }
    #[test]
    fn tools_follow_data_migration_without_copying_runtime_credentials() {
        let sandbox = tempfile::tempdir().unwrap();
        let store = Store::open_at(sandbox.path().join("source")).unwrap();
        let tool = store.root.join("tools/natapp");
        let tunnel = tool.join("tunnels/example");
        fs::create_dir_all(&tunnel).unwrap();
        fs::write(tool.join("natapp"), b"test-client").unwrap();
        fs::write(tool.join("package.zip"), b"test-package").unwrap();
        fs::write(tunnel.join("output.log"), b"client started\n").unwrap();
        fs::write(tunnel.join("config.ini"), b"authtoken=test-only\n").unwrap();
        fs::write(tool.join("download.part"), b"incomplete").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(tool.join("natapp"), fs::Permissions::from_mode(0o700)).unwrap();
        }
        let archive = sandbox.path().join("backup.zip");
        store.backup(&archive).unwrap();
        let zip = zip::ZipArchive::new(File::open(archive).unwrap()).unwrap();
        assert!(zip.file_names().all(|name| !name.starts_with("tools/")));
        let copied = store
            .migrate_copy(&sandbox.path().join("migrated"))
            .unwrap();
        let destination = copied.root.join("tools/natapp");
        assert_eq!(
            fs::read(destination.join("natapp")).unwrap(),
            b"test-client"
        );
        assert_eq!(
            fs::read(destination.join("package.zip")).unwrap(),
            b"test-package"
        );
        assert_eq!(
            fs::read(destination.join("tunnels/example/output.log")).unwrap(),
            b"client started\n"
        );
        assert!(!destination.join("tunnels/example/config.ini").exists());
        assert!(!destination.join("download.part").exists());
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(
                fs::metadata(destination.join("natapp"))
                    .unwrap()
                    .permissions()
                    .mode()
                    & 0o777,
                0o700
            );
        }
    }

    #[test]
    #[cfg(unix)]
    fn tool_migration_rejects_external_links() {
        let sandbox = tempfile::tempdir().unwrap();
        let source = sandbox.path().join("source");
        let target = sandbox.path().join("target");
        fs::create_dir_all(source.join("tools/natapp")).unwrap();
        let external = sandbox.path().join("external");
        fs::write(&external, b"private").unwrap();
        std::os::unix::fs::symlink(external, source.join("tools/natapp/output.log")).unwrap();
        assert!(copy_natapp_data(&source, &target).is_err());
        assert!(!target.join("tools/natapp/output.log").exists());
    }

    #[test]
    fn chat_empty_stream_and_knowledge_references() {
        let sandbox = tempfile::tempdir().unwrap();
        let store = Store::open_at(sandbox.path().to_path_buf()).unwrap();
        let provider = store.save("provider", json!({"name":"Provider"})).unwrap();
        let model = store
            .save(
                "model",
                json!({"name":"Embedding","providerId":provider["id"],"capability":"embedding"}),
            )
            .unwrap();
        let knowledge = store
            .save(
                "knowledge",
                json!({"name":"Knowledge","modelId":model["id"]}),
            )
            .unwrap();
        let conversation = store
            .save(
                "conversation",
                json!({"title":"Chat","knowledgeId":knowledge["id"]}),
            )
            .unwrap();
        let message=store.save("message",json!({"conversationId":conversation["id"],"role":"assistant","content":"","status":"streaming"})).unwrap();
        assert_eq!(message["sequence"], 1);
        assert!(store
            .delete("model", model["id"].as_str().unwrap(), Some(1))
            .is_err());
        assert!(store
            .delete("knowledge", knowledge["id"].as_str().unwrap(), Some(1))
            .is_err());
    }
    #[test]
    fn interrupted_generation_and_conversation_delete() {
        let sandbox = tempfile::tempdir().unwrap();
        let store = Store::open_at(sandbox.path().to_path_buf()).unwrap();
        let conversation = store
            .save("conversation", json!({"title":"Restart"}))
            .unwrap();
        store.save("message",json!({"conversationId":conversation["id"],"role":"assistant","content":"partial","status":"streaming"})).unwrap();
        assert!(store
            .delete("conversation", text(&conversation, "id"), Some(1))
            .is_err());
        drop(store);
        let reopened = Store::open_at(sandbox.path().to_path_buf()).unwrap();
        assert_eq!(
            reopened.snapshot().unwrap()["messages"][0]["status"],
            "interrupted"
        );
        assert!(reopened
            .delete("conversation", text(&conversation, "id"), Some(2))
            .is_err());
        assert_eq!(
            reopened.snapshot().unwrap()["messages"]
                .as_array()
                .unwrap()
                .len(),
            1
        );
        reopened
            .delete("conversation", text(&conversation, "id"), Some(1))
            .unwrap();
        assert!(reopened.snapshot().unwrap()["messages"]
            .as_array()
            .unwrap()
            .is_empty());
    }
    #[test]
    fn validation_and_workspace_lock() {
        let sandbox = tempfile::tempdir().unwrap();
        let store = Store::open_at(sandbox.path().to_path_buf()).unwrap();
        assert!(Store::open_at(sandbox.path().to_path_buf()).is_err());
        assert!(store.save("task",json!({"title":"bad","schedule":{"kind":"timed","start":"2026-09-07T12:00:00+08:00","end":"2026-09-07T11:00:00+08:00"}})).is_err());
        assert!(store
            .save("provider", json!({"name":"bad","apiKey":"secret"}))
            .is_err());
        assert!(store
            .save("app", json!({"name":"bad","url":"javascript:alert(1)"}))
            .is_err());
    }

    #[test]
    fn batch_conflict_and_failure_roll_back_all_rows_and_history() {
        let sandbox = tempfile::tempdir().unwrap();
        let store = Store::open_at(sandbox.path().to_path_buf()).unwrap();
        let project = store
            .save("project", json!({"id":"p","name":"Before"}))
            .unwrap();
        let mut changed = project.clone();
        changed["name"] = json!("After");
        assert!(store
            .save_batch(
                vec![
                    ("project", changed.clone()),
                    ("task", json!({"title":"Invalid","projectId":"missing"})),
                ],
                vec![],
                false
            )
            .is_err());
        assert_eq!(store.snapshot().unwrap()["projects"][0], project);
        assert!(store
            .save_batch(
                vec![("project", changed.clone())],
                vec![("project", "p".into(), 2)],
                false
            )
            .is_err());
        assert_eq!(store.snapshot().unwrap()["projects"][0], project);
        let saved = store
            .save_batch(
                vec![
                    ("project", changed),
                    ("task", json!({"title":"Valid","projectId":"p"})),
                ],
                vec![("project", "p".into(), 1)],
                false,
            )
            .unwrap();
        assert_eq!(saved[0]["revision"], 2);
        assert_eq!(saved[1]["projectId"], "p");
        let count: i64 = store
            .conn
            .lock()
            .unwrap()
            .query_row(
                "SELECT COUNT(*) FROM entity_history WHERE entity_id='p'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(count, 2);
    }

    #[test]
    fn only_trusted_sync_can_change_remote_association() {
        let sandbox = tempfile::tempdir().unwrap();
        let store = Store::open_at(sandbox.path().to_path_buf()).unwrap();
        let task = store
            .save(
                "task",
                json!({"title":"Remote","source":"zentao","remoteId":"1"}),
            )
            .unwrap();
        let mut changed = task.clone();
        changed["remoteId"] = json!("2");
        assert!(store.save("task", changed).is_err());
        let mut changed = task.clone();
        changed["projectId"] = json!("remote-project");
        assert!(store.save("task", changed.clone()).is_err());
        let saved = store
            .save_batch(
                vec![
                    (
                        "project",
                        json!({"id":"remote-project","name":"Remote","source":"zentao"}),
                    ),
                    ("task", changed),
                ],
                vec![],
                true,
            )
            .unwrap();
        assert_eq!(saved[1]["projectId"], "remote-project");
        let mut personal = saved[1].clone();
        personal["status"] = json!("doing");
        assert!(store.save("task", personal).is_ok());
        assert!(store.save("task", json!([])).is_err());
    }

    #[test]
    fn legacy_default_directory_is_moved_and_bootstrap_is_rewritten() {
        let sandbox = tempfile::tempdir().unwrap();
        let legacy = sandbox.path().join(".self-workbanch");
        let default = sandbox.path().join(".perch");
        fs::create_dir_all(&legacy).unwrap();
        fs::write(
            legacy.join("current.json"),
            r#"{"workspaceId":"01a07c49-45ee-7810-9256-f0f6148f33cf","generationId":"01a07c49-45ee-7810-9256-f104dd4c47ad"}"#,
        )
        .unwrap();
        let bootstrap = serde_json::json!({
            "configVersion": 1,
            "dataRoot": legacy,
            "workspaceId": "01a07c49-45ee-7810-9256-f0f6148f33cf"
        });
        fs::write(
            legacy.join("bootstrap.json"),
            serde_json::to_vec(&bootstrap).unwrap(),
        )
        .unwrap();
        migrate_legacy_default(&legacy, &default).unwrap();
        assert!(!legacy.exists());
        let config: Value =
            serde_json::from_slice(&fs::read(default.join("bootstrap.json")).unwrap()).unwrap();
        assert_eq!(config["dataRoot"], json!(default));
        assert!(default.join("current.json").exists());
    }
    #[test]
    fn task_status_v8_upgrade_preserves_unknown_dates_revision_history_and_reminder_links() {
        let sandbox = tempfile::tempdir().unwrap();
        let root = sandbox.path().join("legacy");
        let store = Store::open_at(root.clone()).unwrap();
        let project=store.save("project",json!({"id":"legacy-project","name":"项目仍可关闭","status":"closed","source":"local"})).unwrap();
        let mut expected_history = Vec::new();
        {
            let conn = store.conn.lock().unwrap();
            conn.execute_batch("DROP TABLE task_reminder_deliveries; DROP TABLE tasks;")
                .unwrap();
            let initial = include_str!("../migrations/001_initial.sql");
            let old_tasks = initial
                .lines()
                .find(|line| line.starts_with("CREATE TABLE tasks("))
                .unwrap()
                .replace(", due_date TEXT", "");
            conn.execute_batch(&old_tasks).unwrap();
            for index in initial
                .lines()
                .filter(|line| line.starts_with("CREATE INDEX tasks_"))
            {
                conn.execute_batch(index).unwrap();
            }
            conn.execute_batch(include_str!("../migrations/007_task_reminders.sql"))
                .unwrap();
            for (id, status, completed, closed) in [
                ("known", "closed", None, Some(111_i64)),
                ("prior", "closed", Some(222_i64), Some(111)),
                ("unknown", "closed", None, None),
                ("finished", "done", Some(333), None),
                ("active", "doing", Some(444), Some(555)),
            ] {
                let value = json!({"id":id,"title":id,"source":"local","status":status,"priority":"normal","projectId":"legacy-project","timezone":"Asia/Shanghai","revision":3,"createdAt":17,"updatedAt":23,"completedAt":completed,"closedAt":closed,"notes":"<p>原备注</p>","custom":{"keep":true}});
                let raw = value.to_string();
                conn.execute("INSERT INTO tasks(id,title,project_id,source,status,priority,timezone,revision,data) VALUES(?1,?1,'legacy-project','local',?2,'normal','Asia/Shanghai',3,?3)",params![id,status,raw]).unwrap();
                conn.execute("INSERT INTO entity_history(entity_type,entity_id,revision,data,created_at_ms) VALUES('tasks',?1,3,?2,23)",params![id,raw]).unwrap();
                expected_history.push((id.to_string(), raw));
            }
            conn.execute(
                "INSERT INTO task_reminder_deliveries VALUES('known',1000,15,999,'submitted')",
                [],
            )
            .unwrap();
            conn.execute(
                "INSERT INTO task_reminder_deliveries VALUES('active',2000,60,1999,'failed')",
                [],
            )
            .unwrap();
            conn.execute_batch(
                "DROP TABLE shared_tables; DROP TABLE shared_table_groups; DROP TABLE local_bugs; DROP TABLE meeting_segments; DROP TABLE meeting_audio_chunks; DROP TABLE meetings; DROP TABLE prompts; DELETE FROM schema_migrations WHERE version>=8; DROP TABLE IF EXISTS agent_hub_events; DROP TABLE IF EXISTS agent_hub_runs; DROP TABLE IF EXISTS agent_hub_native_bindings; DROP TABLE IF EXISTS agent_hub_messages; DROP TABLE IF EXISTS agent_hub_conversations; DROP TABLE IF EXISTS agent_hub_projects; DROP TABLE IF EXISTS agent_hub_usage_snapshots; DROP TABLE IF EXISTS agent_hub_connections; PRAGMA user_version=7;",
            )
            .unwrap();
        }
        let old_archive = sandbox.path().join("schema7.zip");
        store.backup(&old_archive).unwrap();
        drop(store);
        let store = Store::open_at(root.clone()).unwrap();
        let snapshot = store.snapshot().unwrap();
        let tasks = snapshot["tasks"].as_array().unwrap();
        let get = |id: &str| tasks.iter().find(|t| text(t, "id") == id).unwrap();
        for id in ["known", "prior", "unknown"] {
            assert_eq!(get(id)["status"], "done");
            assert_eq!(get(id)["revision"], 3);
            assert_eq!(get(id)["updatedAt"], 23);
            assert_eq!(get(id)["notes"], "<p>原备注</p>");
            assert_eq!(get(id)["custom"]["keep"], true);
            assert!(get(id).get("closedAt").is_none());
        }
        assert_eq!(get("known")["completedAt"], 111);
        assert_eq!(get("prior")["completedAt"], 222);
        assert_eq!(get("unknown")["completedAt"], Value::Null);
        assert_eq!(get("finished")["completedAt"], 333);
        assert_eq!(get("active")["completedAt"], Value::Null);
        assert_eq!(snapshot["projects"][0], project);
        {
            let conn = store.conn.lock().unwrap();
            assert_eq!(
                conn.query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0))
                    .unwrap(),
                crate::storage::SCHEMA_VERSION
            );
            assert_eq!(
                conn.query_row("SELECT COUNT(*) FROM task_reminder_deliveries", [], |r| r
                    .get::<_, i64>(
                    0
                ))
                .unwrap(),
                2
            );
            assert!(conn
                .prepare("PRAGMA foreign_key_check")
                .unwrap()
                .query([])
                .unwrap()
                .next()
                .unwrap()
                .is_none());
            for (id, raw) in &expected_history {
                assert_eq!(conn.query_row("SELECT data FROM entity_history WHERE entity_type='tasks' AND entity_id=?1 AND revision=3",[id],|r|r.get::<_,String>(0)).unwrap(),*raw);
            }
            assert!(conn
                .execute("DELETE FROM projects WHERE id='legacy-project'", [])
                .is_err());
        }
        let mut unknown = get("unknown").clone();
        unknown["notes"] = json!("只修改备注");
        let unknown = store.save("task", unknown).unwrap();
        assert_eq!(unknown["completedAt"], Value::Null);
        let archive = sandbox.path().join("schema8.zip");
        store.backup(&archive).unwrap();
        let restored = Store::restore_to(&archive, &sandbox.path().join("restored8")).unwrap();
        let mut restored_snapshot = restored.snapshot().unwrap();
        let mut current_snapshot = store.snapshot().unwrap();
        restored_snapshot
            .as_object_mut()
            .unwrap()
            .remove("storagePath");
        current_snapshot
            .as_object_mut()
            .unwrap()
            .remove("storagePath");
        assert_eq!(restored_snapshot, current_snapshot);
        let old_restored =
            Store::restore_to(&old_archive, &sandbox.path().join("restored7")).unwrap();
        assert_eq!(
            old_restored.snapshot().unwrap()["tasks"]
                .as_array()
                .unwrap()
                .iter()
                .find(|t| text(t, "id") == "known")
                .unwrap()["completedAt"],
            111
        );
        assert_eq!(
            old_restored
                .conn
                .lock()
                .unwrap()
                .query_row("SELECT COUNT(*) FROM task_reminder_deliveries", [], |r| r
                    .get::<_, i64>(
                    0
                ))
                .unwrap(),
            2
        );
        store.delete("task", "known", Some(3)).unwrap();
        assert_eq!(
            store
                .conn
                .lock()
                .unwrap()
                .query_row("SELECT COUNT(*) FROM task_reminder_deliveries", [], |r| r
                    .get::<_, i64>(
                    0
                ))
                .unwrap(),
            1
        );
        drop(store);
        let reopened = Store::open_at(root).unwrap();
        assert_eq!(
            reopened.snapshot().unwrap()["tasks"]
                .as_array()
                .unwrap()
                .len(),
            4
        );
        assert_eq!(
            reopened
                .conn
                .lock()
                .unwrap()
                .query_row("SELECT COUNT(*) FROM task_reminder_deliveries", [], |r| r
                    .get::<_, i64>(
                    0
                ))
                .unwrap(),
            1
        );
    }
    #[test]
    fn tasks_accept_suspended_reject_closed_and_clear_completion_on_reopen() {
        let root = tempfile::tempdir().unwrap();
        let store = Store::open_at(root.path().to_path_buf()).unwrap();
        let mut task = store
            .save(
                "task",
                json!({"title":"状态测试","status":"suspended","source":"local","closedAt":123}),
            )
            .unwrap();
        assert_eq!(task["status"], "suspended");
        assert!(task.get("closedAt").is_none());
        task["status"] = json!("closed");
        assert!(store.save("task", task.clone()).is_err());
        task["status"] = json!("done");
        let mut task = store.save("task", task).unwrap();
        assert!(task["completedAt"].is_i64());
        task["status"] = json!("todo");
        let task = store.save("task", task).unwrap();
        assert_eq!(task["completedAt"], Value::Null);
        assert!(task.get("closedAt").is_none());
        assert!(store
            .save(
                "project",
                json!({"name":"可关闭项目","status":"closed","source":"local"})
            )
            .is_ok());
    }

    #[test]
    fn delete_purges_entity_history_and_streaming_flush_avoids_history_bloat() {
        let root = tempfile::tempdir().unwrap();
        let store = Store::open_at(root.path().to_path_buf()).unwrap();
        let agent = store.snapshot().unwrap()["agents"][0].clone();
        let conversation = store
            .save(
                "conversation",
                json!({"title":"测试会话","agentId":agent["id"]}),
            )
            .unwrap();
        let cid = text(&conversation, "id").to_owned();
        let msg = store
            .save(
                "message",
                json!({"conversationId":cid,"role":"assistant","content":"","status":"streaming"}),
            )
            .unwrap();
        let mid = text(&msg, "id").to_owned();
        for chunk in ["你", "你好", "你好，世界"] {
            store.flush_streaming_message(&mid, chunk).unwrap();
        }
        assert_eq!(store.entity("message", &mid).unwrap()["content"], "你好，世界");
        assert_eq!(store.entity("message", &mid).unwrap()["revision"], 1);
        let history_before_finalize: i64 = store
            .conn
            .lock()
            .unwrap()
            .query_row(
                "SELECT COUNT(*) FROM entity_history WHERE entity_type='messages' AND entity_id=?1",
                [&mid],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(history_before_finalize, 1);

        let mut completed = store.entity("message", &mid).unwrap();
        completed["status"] = json!("completed");
        store.save("message", completed).unwrap();
        store
            .delete("conversation", &cid, conversation["revision"].as_i64())
            .unwrap();
        let remaining_history: i64 = store
            .conn
            .lock()
            .unwrap()
            .query_row(
                "SELECT COUNT(*) FROM entity_history WHERE entity_id IN (?1, ?2)",
                params![cid, mid],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(remaining_history, 0);
    }
}
