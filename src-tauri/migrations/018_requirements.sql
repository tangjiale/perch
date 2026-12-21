CREATE TABLE IF NOT EXISTS requirements (
    id TEXT PRIMARY KEY NOT NULL,
    revision INTEGER NOT NULL CHECK(revision > 0),
    title TEXT NOT NULL CHECK(length(trim(title)) > 0),
    summary TEXT NOT NULL DEFAULT '',
    attachment_count INTEGER NOT NULL DEFAULT 0,
    description TEXT NOT NULL,
    attachments TEXT NOT NULL DEFAULT '[]' CHECK(json_valid(attachments) AND json_type(attachments)='array'),
    project_id TEXT REFERENCES projects(id) ON DELETE SET NULL,
    estimated_start TEXT,
    priority TEXT NOT NULL CHECK(priority IN ('low','normal','high')),
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL,
    -- 保留历史关联，即使任务被删除或移出禅道同步范围也不能再次转换。
    task_id TEXT UNIQUE,
    converted_at INTEGER,
    CHECK((task_id IS NULL) = (converted_at IS NULL))
);
CREATE INDEX IF NOT EXISTS requirements_created ON requirements(created_at DESC);
CREATE INDEX IF NOT EXISTS requirements_project ON requirements(project_id);
CREATE TRIGGER IF NOT EXISTS requirements_project_removed
AFTER UPDATE OF project_id ON requirements
WHEN OLD.project_id IS NOT NULL AND NEW.project_id IS NULL AND NEW.revision = OLD.revision
BEGIN
    UPDATE requirements SET revision = revision + 1,
        updated_at = CAST(unixepoch('subsec') * 1000 AS INTEGER)
    WHERE id = NEW.id;
END;

-- 任务列表和历史快照仅携带附件索引，文件在任务删除时一并回收。
CREATE TABLE IF NOT EXISTS requirement_task_files (
    id TEXT PRIMARY KEY NOT NULL,
    task_id TEXT NOT NULL REFERENCES tasks(id) ON DELETE CASCADE DEFERRABLE INITIALLY DEFERRED,
    name TEXT NOT NULL,
    content BLOB NOT NULL
);
CREATE INDEX IF NOT EXISTS requirement_task_files_task ON requirement_task_files(task_id);
