-- 第 18 版开发期间存在不同的表结构。缺失的列由同一事务内的 upgrade_media 补齐。
CREATE TABLE IF NOT EXISTS requirement_task_files (
    id TEXT PRIMARY KEY NOT NULL,
    task_id TEXT NOT NULL REFERENCES tasks(id) ON DELETE CASCADE DEFERRABLE INITIALLY DEFERRED,
    name TEXT NOT NULL,
    content BLOB NOT NULL
);
CREATE INDEX IF NOT EXISTS requirement_task_files_task ON requirement_task_files(task_id);
