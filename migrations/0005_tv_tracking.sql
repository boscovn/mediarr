-- Track TV shows for automatic future-season discovery and episode monitoring.
ALTER TABLE tv_shows ADD COLUMN monitored INTEGER NOT NULL DEFAULT 0;
