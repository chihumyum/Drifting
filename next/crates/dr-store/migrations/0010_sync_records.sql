-- What sync keeps beside the documents (dr-store `quarantine.rs`,
-- `purge.rs`, `sync_state.rs`).

-- Records of the sync service this device could not use, with everything it
-- takes to fetch and try them again without listing the feed.
CREATE TABLE sync_quarantine (
    object_id TEXT PRIMARY KEY NOT NULL CHECK (length(object_id) > 0),
    channel TEXT NOT NULL CHECK (channel IN ('docs', 'assets')),
    seq INTEGER NOT NULL,
    -- The document or attachment it is about, and its book, when known.
    subject TEXT,
    book_id TEXT,
    reason TEXT NOT NULL,
    detail TEXT NOT NULL,
    record_json TEXT NOT NULL,
    -- The App version that last tried it.
    app_version TEXT NOT NULL,
    first_ms INTEGER NOT NULL,
    last_ms INTEGER NOT NULL,
    attempts INTEGER NOT NULL CHECK (attempts > 0)
) STRICT, WITHOUT ROWID;
CREATE INDEX sync_quarantine_by_subject ON sync_quarantine (channel, subject);

-- When the sync service took the tombstone; NULL: not yet.
ALTER TABLE purged_doc ADD COLUMN uploaded_ms INTEGER;

-- Books deleted whole: one tombstone for all their documents and
-- attachments. Kept for good, like `purged_doc`.
CREATE TABLE purged_book (
    book_id TEXT PRIMARY KEY NOT NULL CHECK (length(book_id) > 0),
    purged_ms INTEGER NOT NULL,
    uploaded_ms INTEGER
) STRICT, WITHOUT ROWID;

-- Attachments the author (here or on another device) deleted for good.
CREATE TABLE purged_asset (
    asset_id TEXT PRIMARY KEY NOT NULL CHECK (length(asset_id) > 0),
    book_id TEXT NOT NULL,
    purged_ms INTEGER NOT NULL,
    uploaded_ms INTEGER
) STRICT, WITHOUT ROWID;
CREATE INDEX purged_asset_by_book ON purged_asset (book_id);
