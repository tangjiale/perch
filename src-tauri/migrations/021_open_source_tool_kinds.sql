CREATE TABLE IF NOT EXISTS open_source_tools_new (
    id TEXT NOT NULL PRIMARY KEY,
    name TEXT NOT NULL CHECK(length(trim(name)) > 0),
    kind TEXT NOT NULL CHECK(kind IN ('opensource', 'plugin', 'software', 'tool', 'mcp', 'skill')),
    category_id TEXT REFERENCES open_source_tool_categories(id) ON DELETE SET NULL,
    url TEXT NOT NULL CHECK(length(trim(url)) > 0),
    description TEXT NOT NULL DEFAULT '',
    tags TEXT NOT NULL DEFAULT '[]' CHECK(json_valid(tags) AND json_type(tags) = 'array'),
    logo TEXT NOT NULL DEFAULT '',
    favorite INTEGER NOT NULL DEFAULT 0 CHECK(favorite IN (0, 1)),
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL,
    revision INTEGER NOT NULL CHECK(revision > 0)
);
INSERT INTO open_source_tools_new SELECT * FROM open_source_tools;
DROP TABLE open_source_tools;
ALTER TABLE open_source_tools_new RENAME TO open_source_tools;

CREATE INDEX IF NOT EXISTS open_source_tools_by_kind ON open_source_tools(kind);
CREATE INDEX IF NOT EXISTS open_source_tools_by_category ON open_source_tools(category_id);
CREATE INDEX IF NOT EXISTS open_source_tools_by_fav_updated ON open_source_tools(favorite DESC, updated_at DESC);

CREATE TRIGGER IF NOT EXISTS open_source_tools_category_removed
AFTER UPDATE OF category_id ON open_source_tools
WHEN OLD.category_id IS NOT NULL AND NEW.category_id IS NULL AND NEW.revision = OLD.revision
BEGIN
    UPDATE open_source_tools
    SET revision = revision + 1,
        updated_at = strftime('%Y-%m-%dT%H:%M:%fZ', 'now')
    WHERE id = NEW.id;
END;
