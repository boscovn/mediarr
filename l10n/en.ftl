# Mediarr — English (en)

# Page titles
title_app = Mediarr
title_discover = Discover — Mediarr
title_movies = Movies — Mediarr
title_movie = Movie — Mediarr
title_tv = TV Shows — Mediarr
title_series = Series — Mediarr
title_library = Library — Mediarr
title_requests = Requests — Mediarr
title_activity = Activity — Mediarr
title_login = Sign In — Mediarr
title_register = Register — Mediarr
title_admin_users = Users — Mediarr Admin
title_admin_status = System & Config — Mediarr Admin

# Navigation & shell
nav_discover = Discover
nav_movies = Movies
nav_tv = TV Shows
nav_library = Library
nav_requests = Requests
nav_activity = Activity
nav_admin = Admin
nav_users = Users
nav_system = System
role_admin = Admin
role_member = Member
action_sign_out = Sign out
search_placeholder = Search movies and series...
ui_language_label = Language

# Status badges
status_available = Available
status_partial = Partial
status_downloading = Downloading
status_completed = Completed
status_approved = Approved
status_pending = Pending
status_requested = Requested
status_declined = Declined
status_failed = Failed
status_unmonitored = Unmonitored

# Common media terms
media_movie = Movie
media_series = Series
media_no_poster = No poster
media_no_synopsis = No synopsis available.
media_back_discover = Back to Discover
media_browse_discover = Browse Discover
media_all = All
media_pending = Pending
media_minutes = { $count } min
media_seasons_count =
    { $count ->
        [one] { $count } season
       *[other] { $count } seasons
    }
media_episodes_count =
    { $count ->
        [one] { $count } episode
       *[other] { $count } episodes
    }
media_season_n = Season { $number }
media_episode_n = Episode { $number }

# Discover & search
discover_featured = Featured
discover_view_details = View Details
discover_trending_movies = Trending Movies
discover_trending_tv = Trending Series
discover_this_week = This week
discover_tmdb_missing = TMDB API key is not set. Add your key under [metadata.tmdb] in config.toml to enable discovery.
search_tmdb_missing = Configure [metadata.tmdb].api_key in config.toml to search.
search_results_for = Search results for “{ $query }”
search_clear = Clear
search_close = Close
search_searching = Searching TMDB...
search_prompt_hint = Type at least 2 characters to search movies and series on TMDB.
search_hint_navigate = Navigate
search_hint_open = Open
search_hint_close = Close
search_no_results = No movies or series matched your query.

# Auth (Login & Register)
login_subtitle = Sign in to your media library
login_signed_out = You have been signed out.
login_first_time = First-time setup: no users exist yet. Create the initial Administrator account below.
login_continue_with = Continue with { $provider }
login_or = or
login_identifier = Email or username
login_password = Password
login_submit = Sign In
login_need_account = Need an account?
login_create_admin = Create Admin Account
login_register = Register
login_local_disabled = Local password login is disabled; sign in with OIDC instead
login_invalid_credentials = Invalid email/username or password

register_title_admin = Create Admin Account
register_title_user = Create Account
register_subtitle_admin = The first registered user automatically becomes an Administrator.
register_subtitle_user = Join Mediarr to request movies and series.
register_disabled = Public registration is disabled in config.toml. Ask an administrator or sign in with OIDC.
register_email = Email
register_username = Username
register_password = Password (min 8 chars)
register_submit = Create Account
register_have_account = Already have an account?

# Movies & TV index / Library
movies_subtitle = Tracked movies across your configured library folder.
movies_empty_all = No movies tracked yet. Request a movie from Discover to get started.
movies_empty_filtered = No movies match this status filter.
tv_subtitle = Tracked series across your configured library folder.
tv_empty_all = No TV shows tracked yet. Request a series from Discover to get started.
tv_empty_filtered = No TV shows match this status filter.
library_subtitle = Tracked movies and series across your configured library folders.
library_scan_button = Scan Libraries
library_scan_local_button = Scan Local Libraries
library_series_empty = No series tracked yet.
library_scan_done =
    Library scan complete: { $movies ->
        [one] { $movies } movie
       *[other] { $movies } movies
    } and { $episodes ->
        [one] { $episodes } episode
       *[other] { $episodes } episodes
    } matched.

# Movie & TV detail
movie_load_error = Failed to load movie from TMDB: { $error }
tv_load_error = Failed to load series from TMDB: { $error }
season_load_error = Failed to load Season { $season } episodes from TMDB: { $error }
library_path_prefix = Library
movie_note_placeholder = Optional note (e.g. 4K preferred)
movie_request_auto = Request & Auto-Grab
movie_request_submit = Request Movie
movie_hide_releases = Hide Releases
movie_search_prowlarr = Search Prowlarr
movie_req_downloading = Request auto-approved and sent to qBittorrent!
movie_req_approved = Request auto-approved. You can grab a release manually from Prowlarr.
movie_req_available = Movie is already available in your library.
movie_req_pending = Movie request submitted and is awaiting admin approval.

tv_request_seasons_title = Request Seasons
tv_request_seasons_hint = Request whole seasons below, or select individual episodes in the episode list.
tv_note_placeholder = Optional note...
tv_episodes_note_placeholder = Optional note for selected episodes...
tv_all_seasons_available = All Seasons Available
tv_request_seasons_auto = Request Seasons & Auto-Grab
tv_request_seasons_submit = Request Selected Seasons
tv_episodes_heading = Episodes
tv_search_whole_season = Search Whole Season ({ $code })
tv_search_episode = Search { $code }
tv_request_episodes_auto = Request Episodes & Auto-Grab
tv_request_episodes_submit = Request Selected Episodes
tv_select_required = Please select at least one season or episode to request
tv_req_downloading = TV request auto-approved and sent to qBittorrent!
tv_req_approved = TV request auto-approved. Grab releases manually below if needed.
tv_req_pending = TV request submitted and is awaiting admin approval.
grab_sent = Sent '{ $title }' to qBittorrent

# Prowlarr releases table
releases_title = Prowlarr Releases
releases_subtitle = Torrent results ranked by your config.toml scoring rules, language preferences, and seeders.
releases_none = No torrent releases found on Prowlarr.
releases_none_query = No torrent releases found on Prowlarr for this query.
releases_col_release = Release
releases_col_indexer = Indexer
releases_col_size = Size
releases_col_seeds = Seeds
releases_col_score = Score
releases_col_action = Action
releases_grab = Grab
releases_rejected = Rejected
releases_multi_season = Multi-Season
releases_season_pack = Season Pack
releases_episode_target = { $code } · Episode
releases_season_target = Season { $season } · Full Season
releases_prowlarr_error = Prowlarr search failed: { $error }
releases_tmdb_error = TMDB lookup failed: { $error }
releases_searching = Searching Prowlarr indexers...
releases_close = Close

# Media audio & dub languages
lang_original_badge = Original: { $lang }
lang_audio_label = Audio: { $summary }
lang_source_global = Global default
lang_source_override = Custom override
lang_dual_badge = Dual/Multi
lang_strict_badge = Strict
lang_panel_title = Audio & Dub Language Override
lang_panel_hint = Customize preferred audio/dub priority for this title. “Original language” automatically resolves to the title's TMDB original language.
lang_priority_1 = 1st Priority
lang_priority_2 = 2nd Priority
lang_priority_3 = 3rd Priority
lang_none_option = None
lang_dual_option = Dual / Multi Audio Bonus
lang_strict_option = Strict Language Mode
lang_inherit_default = Inherit global default
lang_enabled = Enabled
lang_disabled = Disabled
lang_strict_on = Strict (require match)
lang_strict_off = Allow original fallback
lang_save_override = Save Override
lang_reset_default = Reset to Default
lang_override_saved = Audio language override saved.
lang_override_reset = Audio language override reset to global default.
lang_tag_dual = DUAL
lang_tag_multi = MULTI
lang_tag_vose = VOSE

# Requests page
requests_subtitle_admin = Review, approve, or auto-grab movie and series requests.
requests_subtitle_user = Track the status of your movie and series requests.
requests_empty = No requests match this filter yet.
requests_by = Requested by
requests_seasons_prefix = Seasons:
requests_episodes_prefix = Episodes:
requests_reviewed_by = Reviewed by { $reviewer }
requests_approve_grab = Approve & Grab
requests_retry_grab = Retry Auto-Grab
requests_approve = Approve
requests_decline = Decline
requests_delete = Delete
requests_msg_approved = Request approved
requests_msg_declined = Request declined
requests_msg_removed = Request removed

# Activity page
activity_subtitle = qBittorrent transfer progress and automated post-download imports.
activity_sync = Sync qBittorrent
activity_empty = No downloads tracked yet.
activity_pack = { $code } Pack
activity_indexer = Indexer: { $name }
activity_size = Size: { $size }
activity_qbit = qBit: { $state }
activity_import_now = Import Now
activity_remove = Remove
activity_cancel_remove = Cancel & Remove
activity_msg_synced = Synced download status with qBittorrent
activity_msg_not_found = Download not found
activity_msg_imported =
    { $count ->
        [one] Imported { $count } file
       *[other] Imported { $count } files
    }
activity_msg_removed = Download entry removed

# Admin Users
admin_users_subtitle = Manage user accounts, roles, and per-media auto-approve permissions.
admin_users_create_heading = Create User
admin_users_add = Add User
admin_users_col_user = User
admin_users_col_permissions = Permissions
admin_users_col_actions = Actions
admin_users_role_user = User
admin_users_auto_movies = Auto-approve Movies
admin_users_auto_tv = Auto-approve Series
admin_users_save = Save
admin_users_you = You
admin_users_created = Created user '{ $username }'
admin_users_updated = User permissions updated
admin_users_cannot_delete_self = You cannot delete your own account
admin_users_deleted = User deleted

# Admin System
admin_status_subtitle = Integration health and read-only configuration loaded from config.toml (secrets redacted).
admin_status_tmdb = TMDB Metadata
admin_status_prowlarr = Prowlarr (Torrents)
admin_status_qbit = qBittorrent Web
admin_status_oidc = OIDC Auth
admin_status_ntfy = ntfy Notifications
admin_status_ntfy_config = ntfy Notifications
admin_status_ntfy_disabled = Disabled
admin_status_ntfy_test = Send Test Notification
admin_status_ntfy_test_sent = Test notification sent to ntfy
admin_status_jellyfin = Jellyfin
admin_status_jellyfin_config = Jellyfin Library Sync
admin_status_jellyfin_disabled = Disabled
admin_status_jellyfin_refresh = Refresh Jellyfin Library
admin_status_jellyfin_refreshed = Jellyfin library refresh triggered
admin_status_healthy = Healthy
admin_status_disabled = Disabled
admin_status_offline = Offline
health_tmdb_connected = Connected to TMDB API
health_disabled_local_auth = Disabled (local auth mode)
health_connected_detail = Connected ({ $detail })
health_api_key_missing = API key not configured in config.toml
health_url_or_api_key_missing = URL or API key not configured in config.toml
health_url_or_topic_missing = URL or topic not configured in config.toml
health_url_missing = URL not configured in config.toml

# Auth validation & OIDC errors
auth_err_invalid_email = Please enter a valid email address
auth_err_invalid_username = Username must be between 2 and 32 characters
auth_err_password_too_short = Password must be at least 8 characters long
auth_err_local_reg_disabled = Local registration is disabled in config.toml
auth_err_public_reg_disabled = Public registration is disabled in config.toml
auth_err_already_registered = Email or username is already registered
oidc_err_disabled = OIDC authentication is not enabled in config.toml
oidc_err_invalid_callback = Invalid OIDC callback parameters
oidc_err_missing_code = Missing authorization code or state from OIDC provider
oidc_err_denied = Sign-in cancelled or denied: { $detail }
oidc_err_failed = OIDC sign-in failed: { $detail }
oidc_err_login = OIDC login error: { $detail }

# HTTP error pages
error_404_title = Page Not Found
error_404_body = The page you requested does not exist or may have been moved.
error_400_title = Invalid Request
error_400_body = The request URL or parameter is malformed.
error_403_title = Access Denied
error_403_body = You do not have permission to view this page.
error_500_title = Something Went Wrong
error_500_body = Mediarr encountered an unexpected server error. Check the server logs for details.
admin_status_movies_ratio = Movies (Avail / Total)
admin_status_series_episodes = Series / Available Episodes
admin_status_pending_active = Pending / Active DLs
admin_status_config_heading = Active config.toml Settings
admin_status_server_addr = Server Address
admin_status_auth_mode = Authentication Mode
admin_status_oidc_redirect = OIDC Callback Redirect URI
admin_status_sqlite = SQLite Database
admin_status_movies_dir = Movies Directory
admin_status_tv_dir = TV Directory
admin_status_import_mode = Import Mode
admin_status_prowlarr_url = Prowlarr URL (Torrents only)
admin_status_qbit_url = qBittorrent URL
admin_status_scoring_rules = Scoring Rules Loaded
admin_status_rules_count =
    { $count ->
        [one] { $count } rule
       *[other] { $count } rules
    }
admin_status_audio_languages = Default Audio Languages
admin_status_auth_local_oidc = Local + OIDC ({ $provider })
admin_status_auth_oidc_only = OIDC Only ({ $provider })
admin_status_auth_local = Local Accounts
admin_status_auth_none = None
admin_status_tv_monitor_run = Check New Episodes
admin_status_tv_monitor_done = TV monitor finished: { $discovered } new episode(s) discovered, { $grabbed } torrent(s) grabbed.
admin_status_tv_monitor_config = TV Episode Monitor
admin_status_tv_monitor_enabled = Enabled (metadata: { $refresh }m, search: { $search }m, air-date delay: { $delay }d)
admin_status_tv_monitor_disabled = Disabled
library_remove_button = Remove from Library
library_remove_modal_title = Remove { $title } from library?
library_remove_modal_desc = This removes the title, its monitoring status, and associated requests from Mediarr.
library_remove_local_files_label = Also delete local files from disk
library_remove_local_files_warning = Permanently deletes tracked video and subtitle files inside your library folder (empty folders will be cleaned up).
library_remove_local_files_count = { $count } tracked local file(s) on disk.
library_remove_no_local_files = No tracked local files on disk.
library_remove_cancel = Cancel
library_remove_confirm = Remove
library_removed_db_only = Removed { $title } from your library (local files kept).
library_removed_with_files = Removed { $title } from your library and deleted { $files } local file(s).

# TV automatic tracking & monitoring
tv_tracking_badge = Tracking
tv_tracking_panel_title = Automatic Episode Tracking
tv_tracking_panel_hint = Automatically discover newly announced seasons and episodes on TMDB and download them as they air.
tv_tracking_active = Tracking active
tv_tracking_inactive = Not tracked
tv_tracking_mode_label = Missing episodes
tv_tracking_mode_all = All missing + future episodes
tv_tracking_mode_future = Future episodes only
tv_track_button = Track Show
tv_untrack_button = Untrack Show
tv_search_missing_button = Search Missing Now
tv_season_monitor_on = Monitor Season
tv_season_monitor_off = Unmonitor Season
tv_episode_monitor_on = Monitor
tv_episode_monitor_off = Monitored
tv_tracked_all_flash = Now tracking '{ $title }' (all missing and future episodes). Searching for aired missing episodes in the background.
tv_tracked_future_flash = Now tracking '{ $title }' (future episodes and new seasons only).
tv_untracked_flash = Stopped automatic tracking for '{ $title }'.
tv_season_monitored_flash = Monitoring Season { $season }. Background search queued for aired missing episodes.
tv_season_unmonitored_flash = Unmonitored Season { $season }.
tv_episode_monitored_flash = Monitoring { $code }. Background search queued if already aired.
tv_episode_unmonitored_flash = Unmonitored { $code }.
tv_search_missing_done = Searched { $searched } wanted episode(s); grabbed { $grabbed } torrent(s).
tv_search_missing_none = No wanted aired episodes needed searching right now.

# Discover tabs & recommendations
discover_tab_trending = Trending
discover_tab_for_you = For You
discover_tab_popular = Popular
discover_tab_upcoming = Upcoming
discover_tab_top_rated = Top Rated
discover_popular_movies = Popular Movies
discover_popular_tv = Popular Series
discover_upcoming_movies = Upcoming Movies
discover_on_the_air_tv = On The Air Series
discover_top_rated_movies = Top Rated Movies
discover_top_rated_tv = Top Rated Series
discover_for_you_featured = Picked for you
discover_for_you_movies = Recommended Movies
discover_for_you_tv = Recommended Series
discover_for_you_movies_hint =
    { $count ->
        [one] Based on { $count } movie in your library
       *[other] Based on { $count } movies in your library
    }
discover_for_you_tv_hint =
    { $count ->
        [one] Based on { $count } series in your library
       *[other] Based on { $count } series in your library
    }
discover_for_you_empty_title = Build your library for tailored picks
discover_for_you_empty_body = Once you have movies or series in your library or requests, Mediarr analyzes your collection to suggest new titles you do not have yet.
discover_for_you_none = No new suggestions found outside your current library right now. Try browsing Trending or adding a few more titles.
discover_for_you_browse_trending = Browse Trending
discover_because_one = Because you have { $title }
discover_because_two = Because you have { $first } & { $second }
discover_because_many = Because you have { $first } + { $extra } more
detail_recommendations = Recommended Similar Titles

# Library / Movies / TV filter, sort & pagination
filter_title_placeholder = Filter by title...
sort_recent = Recently updated
sort_title = Title (A–Z)
sort_year_desc = Year (newest)
sort_year_asc = Year (oldest)
filter_apply = Apply
pagination_prev = Previous
pagination_next = Next
pagination_page = Page { $page } of { $total }

# Calendar
title_calendar = Calendar — Mediarr
nav_calendar = Calendar
calendar_subtitle = Upcoming and recent release dates for tracked movies and monitored TV episodes.
calendar_empty = No upcoming or recent releases scheduled in the next 45 days.
calendar_today = Today
calendar_window_hint = Showing past 7 days through next 45 days
calendar_ical_heading = iCalendar (.ics) Subscription Feed
calendar_ical_hint = Subscribe in Apple Calendar, Google Calendar, or Thunderbird with your private feed URL.
calendar_ical_download = Download .ics
calendar_ical_rotate = Regenerate Token
calendar_ical_rotated = Calendar feed token rotated. Previous feed URLs have been revoked.

# Activity live, blocklist & manual import
activity_live_badge = Live
activity_blocklist_retry = Blocklist & Retry
activity_manual_import = Manual Import
activity_blocklist_heading = Blocklisted Releases
activity_blocklist_empty = No blocklisted releases.
activity_blocklist_remove = Unblock
activity_msg_blocklisted_grabbed = Release blocklisted and replacement '{ $title }' sent to qBittorrent.
activity_msg_blocklisted_none = Release blocklisted; no alternative release matched right now.
activity_msg_unblocked = Removed release from blocklist.
manual_import_title = Manual Import
manual_import_subtitle = Map downloaded video files to the exact movie or episodes before importing into your library.
manual_import_back = Back to Activity
manual_import_col_file = File
manual_import_col_size = Size
manual_import_col_season = Season
manual_import_col_episode = Episode
manual_import_col_include = Import
manual_import_submit = Import Selected Files
manual_import_no_files = No video files were found in this download path.
manual_import_skip = Skip

# Quality profiles, badges, movie monitoring & release filter
quality_panel_title = Quality Profile
quality_panel_hint = Select a config.toml quality profile override for this title.
quality_profile_default = Global default
quality_profile_save = Save Profile
quality_profile_saved = Quality profile updated.
quality_current_label = Quality: { $quality }
movie_monitor_on = Monitor Movie
movie_monitor_off = Monitoring
movie_monitored_flash = Monitoring '{ $title }'. Mediarr will search automatically once released.
movie_unmonitored_flash = Stopped monitoring '{ $title }'.
releases_blocklisted = Blocklisted
releases_filter_placeholder = Filter releases (e.g. 2160p, HEVC, Dual)...
releases_hide_rejected = Hide rejected
releases_filter_all = All
admin_status_quality_profiles = Quality Profiles
admin_status_monitor_all_done = Monitor finished: { $discovered } new ep(s), { $tv_grabbed } TV & { $movie_grabbed } movie grab(s).

# Rate limiting
error_429_title = Too Many Requests
error_429_body = Too many authentication attempts. Please wait a moment and try again.
