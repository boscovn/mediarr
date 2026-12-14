-- Support individual episode requests alongside whole-season TV requests

ALTER TABLE media_requests ADD COLUMN requested_episodes TEXT;
