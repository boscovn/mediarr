-- Named quality profiles, recorded quality metadata, movie release monitoring,
-- live download speed/ETA tracking, and release blocklist.

ALTER TABLE movies ADD COLUMN quality_profile TEXT;
ALTER TABLE movies ADD COLUMN quality_label TEXT;
ALTER TABLE movies ADD COLUMN quality_score INTEGER;
ALTER TABLE movies ADD COLUMN monitored INTEGER NOT NULL DEFAULT 0;

ALTER TABLE tv_shows ADD COLUMN quality_profile TEXT;

ALTER TABLE episodes ADD COLUMN quality_label TEXT;
ALTER TABLE episodes ADD COLUMN quality_score INTEGER;

ALTER TABLE downloads ADD COLUMN download_speed INTEGER NOT NULL DEFAULT 0;
ALTER TABLE downloads ADD COLUMN eta_seconds INTEGER NOT NULL DEFAULT -1;
ALTER TABLE downloads ADD COLUMN quality_label TEXT;
ALTER TABLE downloads ADD COLUMN quality_score INTEGER;

CREATE TABLE IF NOT EXISTS blocklisted_releases (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    media_type TEXT NOT NULL CHECK (media_type IN ('movie', 'tv')),
    movie_id INTEGER REFERENCES movies(id) ON DELETE CASCADE,
    tv_show_id INTEGER REFERENCES tv_shows(id) ON DELETE CASCADE,
    season_number INTEGER,
    episode_number INTEGER,
    info_hash TEXT,
    normalized_title TEXT NOT NULL,
    release_title TEXT NOT NULL,
    indexer_name TEXT NOT NULL DEFAULT '',
    reason TEXT NOT NULL DEFAULT '',
    created_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%SZ', 'now'))
);

CREATE INDEX IF NOT EXISTS idx_blocklist_movie ON blocklisted_releases(movie_id);
CREATE INDEX IF NOT EXISTS idx_blocklist_tv ON blocklisted_releases(tv_show_id, season_number, episode_number);
CREATE INDEX IF NOT EXISTS idx_blocklist_hash ON blocklisted_releases(info_hash);
CREATE INDEX IF NOT EXISTS idx_movies_monitored ON movies(monitored, status);
