-- Add per-user UI locale preference and per-media original language & audio/dub overrides

ALTER TABLE users ADD COLUMN ui_locale TEXT;

ALTER TABLE movies ADD COLUMN original_language TEXT;
ALTER TABLE movies ADD COLUMN preferred_languages TEXT;
ALTER TABLE movies ADD COLUMN prefer_dual_audio INTEGER;
ALTER TABLE movies ADD COLUMN strict_languages INTEGER;

ALTER TABLE tv_shows ADD COLUMN original_name TEXT;
ALTER TABLE tv_shows ADD COLUMN original_language TEXT;
ALTER TABLE tv_shows ADD COLUMN preferred_languages TEXT;
ALTER TABLE tv_shows ADD COLUMN prefer_dual_audio INTEGER;
ALTER TABLE tv_shows ADD COLUMN strict_languages INTEGER;
