# Notifications (ntfy & Jellyfin)

## Push Notifications via ntfy

Configure `[notifications.ntfy]` to send push notifications to `ntfy.sh` or a self-hosted ntfy server (over HTTP/HTTPS or a local Unix domain socket):

```toml
[notifications.ntfy]
enabled = true
url = "https://ntfy.sh"
topic = "my-mediarr-alerts"
# Configure either an access token OR username + password (optional)
token = ""
priority = 3
tags = ["mediarr"]

[notifications.ntfy.events]
request_created = true
request_approved = true
request_declined = true
download_grabbed = true
media_available = true
download_failed = true
```

Verify connectivity and send a test alert from **System (`/admin/status`)**.

## Jellyfin Library Notifications

Configure `[notifications.jellyfin]` to trigger immediate library updates whenever a movie or TV episode finishes importing:

```toml
[notifications.jellyfin]
enabled = true
url = "http://127.0.0.1:8096"
# Optional: connect via Jellyfin's Kestrel Unix domain socket
# unix_socket = "/run/jellyfin/jellyfin.sock"
api_key = "YOUR_JELLYFIN_API_KEY"
# "targeted" (POST /Library/Media/Updated) or "full" (POST /Library/Refresh)
update_mode = "targeted"
# Optional path remapping when Jellyfin mounts libraries at different paths (e.g. Docker):
# remote_movie_directory = "/media/movies"
# remote_tv_directory = "/media/tv"
timeout_seconds = 15
```

You can also check Jellyfin connectivity and trigger a manual scan from **System (`/admin/status`)**.
