//! 侧栏分组单独保存，移动会议不更改转录版本或纪要状态。
use super::*;
use serde::{Deserialize, Serialize};

const KEY: &str = "meeting-groups";

#[derive(Default, Serialize, Deserialize)]
pub(crate) struct Groups {
    revision: u64,
    groups: Vec<Group>,
}

#[derive(Serialize, Deserialize)]
struct Group {
    id: String,
    name: String,
    collapsed: bool,
    members: Vec<String>,
}

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub(crate) enum Change {
    Create {
        name: String,
    },
    Rename {
        id: String,
        name: String,
    },
    Collapse {
        id: String,
        collapsed: bool,
    },
    Move {
        meeting: String,
        group: Option<String>,
    },
    Sort {
        id: String,
        target: String,
    },
}

fn read_groups(conn: &Connection) -> Result<Groups, String> {
    let raw: Option<String> = conn
        .query_row("SELECT value FROM settings WHERE key=?1", [KEY], |r| {
            r.get(0)
        })
        .optional()
        .map_err(db)?;
    match raw {
        Some(raw) => serde_json::from_str(&raw).map_err(|_| "会议分组数据格式无效".into()),
        None => Ok(Groups::default()),
    }
}

impl Groups {
    fn save(&self, tx: &rusqlite::Transaction) -> Result<(), String> {
        let raw = serde_json::to_string(self).map_err(|e| e.to_string())?;
        tx.execute("INSERT INTO settings(key,value) VALUES(?1,?2) ON CONFLICT(key) DO UPDATE SET value=excluded.value",params![KEY,raw]).map_err(db)?;
        Ok(())
    }
    fn index(&self, id: &str) -> Result<usize, String> {
        self.groups
            .iter()
            .position(|g| g.id == id)
            .ok_or_else(|| "会议分组不存在".into())
    }
    fn name(&self, name: String, except: &str) -> Result<String, String> {
        let name = name.trim();
        if name.is_empty() || name.chars().count() > 48 || name.chars().any(char::is_control) {
            return Err("请输入 1 到 48 个字符的分组名称".into());
        }
        if self.groups.iter().any(|g| g.id != except && g.name == name) {
            return Err("该分组名称已存在".into());
        }
        Ok(name.to_owned())
    }
    fn detach(&mut self, id: &str) -> bool {
        for group in &mut self.groups {
            if let Some(index) = group.members.iter().position(|m| m == id) {
                group.members.remove(index);
                return true;
            }
        }
        false
    }
}

pub(super) fn remove_meeting(tx: &rusqlite::Transaction, id: &str) -> Result<(), String> {
    let mut state = read_groups(tx)?;
    // 只清理已删除的引用。后续增量命令均按最新成员执行，不会覆写其余会议。
    if state.detach(id) {
        state.save(tx)?;
    }
    Ok(())
}

fn update(conn: &mut Connection, revision: u64, change: Change) -> Result<Groups, String> {
    let tx = conn.transaction().map_err(db)?;
    let mut state = read_groups(&tx)?;
    if state.revision != revision {
        return Err("分组已更新，请刷新分组后重试".into());
    }
    match change {
        Change::Create { name } => {
            let name = state.name(name, "")?;
            state.groups.push(Group {
                id: uuid::Uuid::now_v7().to_string(),
                name,
                collapsed: false,
                members: Vec::new(),
            });
        }
        Change::Rename { id, name } => {
            let i = state.index(&id)?;
            state.groups[i].name = state.name(name, &id)?;
        }
        Change::Collapse { id, collapsed } => {
            let i = state.index(&id)?;
            state.groups[i].collapsed = collapsed;
        }
        Change::Sort { id, target } => {
            let from = state.index(&id)?;
            let to = state.index(&target)?;
            let item = state.groups.remove(from);
            state.groups.insert(to, item);
        }
        Change::Move { meeting, group } => {
            if !tx
                .query_row(
                    "SELECT EXISTS(SELECT 1 FROM meetings WHERE id=?1)",
                    [&meeting],
                    |r| r.get::<_, bool>(0),
                )
                .map_err(db)?
            {
                return Err("会议不存在".into());
            }
            state.detach(&meeting);
            if let Some(id) = group {
                let i = state.index(&id)?;
                state.groups[i].members.push(meeting);
                state.groups[i].collapsed = false;
            }
        }
    }
    state.revision += 1;
    state.save(&tx)?;
    tx.commit().map_err(db)?;
    Ok(state)
}

#[tauri::command]
pub(crate) fn meeting_groups(
    state: State<AppState>,
    workspace_id: String,
    revision: Option<u64>,
    change: Option<Change>,
) -> Result<Groups, String> {
    let store = state.store.lock().map_err(|e| e.to_string())?;
    workspace(&store, &workspace_id)?;
    let mut conn = store.conn.lock().map_err(|e| e.to_string())?;
    match change {
        None => read_groups(&conn),
        Some(action) => update(&mut conn, revision.ok_or("缺少分组版本")?, action),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn meeting_groups_persist_and_reject_conflicts() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open_at(dir.path().join("fixture")).unwrap();
        let mut conn = store.conn.lock().unwrap();
        conn.execute("INSERT INTO meetings VALUES ('m',1,'{}')", [])
            .unwrap();
        let create = |name: &str| Change::Create { name: name.into() };
        let a = update(&mut conn, 0, create("甲")).unwrap().groups[0]
            .id
            .clone();
        assert!(update(&mut conn, 0, create("乙")).is_err());
        assert!(update(&mut conn, 1, create(" 甲 ")).is_err());
        let b = update(&mut conn, 1, create("乙")).unwrap().groups[1]
            .id
            .clone();
        let assign = |id: Option<&String>| Change::Move {
            meeting: "m".into(),
            group: id.cloned(),
        };
        update(&mut conn, 2, assign(Some(&a))).unwrap();
        update(
            &mut conn,
            3,
            Change::Collapse {
                id: a.clone(),
                collapsed: true,
            },
        )
        .unwrap();
        update(
            &mut conn,
            4,
            Change::Sort {
                id: a.clone(),
                target: b.clone(),
            },
        )
        .unwrap();
        let saved = read_groups(&conn).unwrap();
        assert!(saved.groups[1].collapsed);
        assert_eq!(saved.groups[1].members, ["m"]);
        assert!(update(&mut conn, 5, assign(Some(&"missing".into()))).is_err());
        assert_eq!(read_groups(&conn).unwrap().groups[1].members, ["m"]);
        let moved = update(&mut conn, 5, assign(Some(&b))).unwrap();
        assert!(moved.groups[1].members.is_empty());
        assert_eq!(moved.groups[0].members, ["m"]);
        assert!(update(&mut conn, 6, assign(None)).unwrap().groups[0]
            .members
            .is_empty());
    }
}
