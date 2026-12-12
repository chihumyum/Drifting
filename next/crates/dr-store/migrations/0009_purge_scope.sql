-- Local deletions retain the historical last-document rule. A remote
-- child tombstone can arrive before its book has ever been seen here.
ALTER TABLE purged_doc ADD COLUMN closes_book INTEGER NOT NULL DEFAULT 1
    CHECK (closes_book IN (0, 1));
