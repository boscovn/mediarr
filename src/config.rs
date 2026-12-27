use std::collections::BTreeMap;
use std::fmt;
use std::path::{Path, PathBuf};

use serde::de::{self, Deserializer, Visitor};
use serde::{Deserialize, Serialize};
use thiserror::Error;

pub const SYSTEM_CONFIG_PATH: &str = "/etc/mediarr/config.toml";
pub const SYSTEM_CONFIG_ALT_PATH: &str = "/etc/mediarr/config";
pub const SYSTEM_DATA_DIR: &str = "/var/lib/mediarr";

#[derive(Debug, Error)]
pub enum ConfigError {
    #[error(
        "configuration file not found at {path}. Place config.toml in $XDG_CONFIG_HOME/mediarr/config.toml, /etc/mediarr/config.toml, or ./config.toml, or pass --config / set MEDIARR_CONFIG."
    )]
    NotFound { path: PathBuf },
    #[error("failed to read configuration file {path}: {source}")]
    Read {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
    #[error("failed to parse configuration file {path}: {source}")]
    Parse {
        path: PathBuf,
        #[source]
        source: toml::de::Error,
    },
    #[error("invalid configuration: {0}")]
    Validation(String),
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct Config {
    #[serde(default)]
    pub server: ServerConfig,
    #[serde(default)]
    pub database: DatabaseConfig,
    #[serde(default)]
    pub media: MediaConfig,
    #[serde(default)]
    pub auth: AuthConfig,
    #[serde(default)]
    pub metadata: MetadataConfig,
    #[serde(default)]
    pub indexers: IndexersConfig,
    #[serde(default)]
    pub downloads: DownloadsConfig,
    #[serde(default)]
    pub monitoring: MonitoringConfig,
    #[serde(default)]
    pub notifications: NotificationsConfig,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct ServerConfig {
    #[serde(default = "default_host")]
    pub host: String,
    #[serde(default = "default_port")]
    pub port: u16,
    #[serde(default)]
    pub unix_socket: Option<PathBuf>,
    #[serde(default, deserialize_with = "deserialize_optional_octal_mode")]
    pub unix_socket_mode: Option<u32>,
    #[serde(default = "default_base_url")]
    pub base_url: String,
    #[serde(default)]
    pub trusted_proxies: Vec<String>,
}

impl Default for ServerConfig {
    fn default() -> Self {
        Self {
            host: default_host(),
            port: default_port(),
            unix_socket: None,
            unix_socket_mode: None,
            base_url: default_base_url(),
            trusted_proxies: Vec::new(),
        }
    }
}

impl ServerConfig {
    pub fn unix_socket_path(&self) -> Option<&Path> {
        self.unix_socket
            .as_deref()
            .filter(|p| !p.as_os_str().to_string_lossy().trim().is_empty())
    }

    pub fn listen_display(&self) -> String {
        if let Some(path) = self.unix_socket_path() {
            match self.unix_socket_mode {
                Some(mode) => format!("unix:{} (mode {:04o})", path.display(), mode),
                None => format!("unix:{}", path.display()),
            }
        } else {
            format!("{}:{}", self.host, self.port)
        }
    }
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct DatabaseConfig {
    #[serde(default = "default_db_path")]
    pub path: PathBuf,
}

impl Default for DatabaseConfig {
    fn default() -> Self {
        Self {
            path: default_db_path(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum ImportMode {
    Hardlink,
    Copy,
    Move,
}

impl ImportMode {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Hardlink => "hardlink",
            Self::Copy => "copy",
            Self::Move => "move",
        }
    }
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct LanguageConfig {
    #[serde(default = "default_preferred_languages")]
    pub preferred: Vec<String>,
    #[serde(default = "default_true")]
    pub prefer_dual_audio: bool,
    #[serde(default)]
    pub strict: bool,
}

impl Default for LanguageConfig {
    fn default() -> Self {
        Self {
            preferred: default_preferred_languages(),
            prefer_dual_audio: true,
            strict: false,
        }
    }
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct MediaConfig {
    #[serde(default = "default_movie_dir")]
    pub movie_directory: PathBuf,
    #[serde(default = "default_tv_dir")]
    pub tv_directory: PathBuf,
    #[serde(default = "default_download_dir")]
    pub download_directory: PathBuf,
    #[serde(default = "default_import_mode")]
    pub import_mode: ImportMode,
    #[serde(default)]
    pub remote_download_prefix: Option<PathBuf>,
    #[serde(default)]
    pub local_download_prefix: Option<PathBuf>,
    #[serde(default)]
    pub languages: LanguageConfig,
}

impl Default for MediaConfig {
    fn default() -> Self {
        Self {
            movie_directory: default_movie_dir(),
            tv_directory: default_tv_dir(),
            download_directory: default_download_dir(),
            import_mode: default_import_mode(),
            remote_download_prefix: None,
            local_download_prefix: None,
            languages: LanguageConfig::default(),
        }
    }
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct AuthConfig {
    #[serde(default = "default_true")]
    pub local_enabled: bool,
    #[serde(default = "default_true")]
    pub registration_enabled: bool,
    #[serde(default = "default_session_lifetime_hours")]
    pub session_lifetime_hours: u64,
    #[serde(default)]
    pub secure_cookies: bool,
    #[serde(default)]
    pub admin_emails: Vec<String>,
    #[serde(default = "default_login_rate_limit_attempts")]
    pub login_rate_limit_attempts: u32,
    #[serde(default = "default_login_rate_limit_window_seconds")]
    pub login_rate_limit_window_seconds: u64,
    #[serde(default)]
    pub oidc: OidcConfig,
}

impl Default for AuthConfig {
    fn default() -> Self {
        Self {
            local_enabled: true,
            registration_enabled: true,
            session_lifetime_hours: default_session_lifetime_hours(),
            secure_cookies: false,
            admin_emails: Vec::new(),
            login_rate_limit_attempts: default_login_rate_limit_attempts(),
            login_rate_limit_window_seconds: default_login_rate_limit_window_seconds(),
            oidc: OidcConfig::default(),
        }
    }
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct OidcConfig {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default = "default_oidc_display_name")]
    pub display_name: String,
    #[serde(default)]
    pub issuer_url: String,
    #[serde(default)]
    pub unix_socket: Option<PathBuf>,
    #[serde(default)]
    pub client_id: String,
    #[serde(default)]
    pub client_secret: String,
    #[serde(default = "default_oidc_scopes")]
    pub scopes: Vec<String>,
    #[serde(default)]
    pub auto_redirect: bool,
    #[serde(default = "default_true")]
    pub auto_create_users: bool,
    #[serde(default)]
    pub admin_groups: Vec<String>,
    #[serde(default)]
    pub auto_approve_movie_groups: Vec<String>,
    #[serde(default)]
    pub auto_approve_tv_groups: Vec<String>,
}

impl Default for OidcConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            display_name: default_oidc_display_name(),
            issuer_url: String::new(),
            unix_socket: None,
            client_id: String::new(),
            client_secret: String::new(),
            scopes: default_oidc_scopes(),
            auto_redirect: false,
            auto_create_users: true,
            admin_groups: Vec::new(),
            auto_approve_movie_groups: Vec::new(),
            auto_approve_tv_groups: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
pub struct MetadataConfig {
    #[serde(default)]
    pub tmdb: TmdbConfig,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct TmdbConfig {
    #[serde(default)]
    pub api_key: String,
    #[serde(default = "default_tmdb_base_url")]
    pub base_url: String,
    #[serde(default = "default_tmdb_image_base_url")]
    pub image_base_url: String,
    #[serde(default = "default_language")]
    pub language: String,
}

impl Default for TmdbConfig {
    fn default() -> Self {
        Self {
            api_key: String::new(),
            base_url: default_tmdb_base_url(),
            image_base_url: default_tmdb_image_base_url(),
            language: default_language(),
        }
    }
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
pub struct IndexersConfig {
    #[serde(default)]
    pub prowlarr: ProwlarrConfig,
    #[serde(default)]
    pub scoring_rules: Vec<ScoringRule>,
    #[serde(default)]
    pub indexer_flag_scores: BTreeMap<String, i32>,
    #[serde(default)]
    pub default_quality_profile: Option<String>,
    #[serde(default)]
    pub quality_profiles: BTreeMap<String, QualityProfile>,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
pub struct QualityProfile {
    #[serde(default)]
    pub preferred_resolutions: Option<Vec<String>>,
    #[serde(default)]
    pub min_seeders: Option<i64>,
    #[serde(default)]
    pub min_size_mb: Option<u64>,
    #[serde(default)]
    pub max_size_mb: Option<u64>,
    #[serde(default)]
    pub max_season_size_mb: Option<u64>,
    #[serde(default)]
    pub scoring_rules: Vec<ScoringRule>,
    #[serde(default)]
    pub indexer_flag_scores: BTreeMap<String, i32>,
    #[serde(default)]
    pub upgrade_allowed: bool,
    #[serde(default)]
    pub upgrade_until_score: i32,
}

impl IndexersConfig {
    pub fn profile_names(&self) -> Vec<&str> {
        self.quality_profiles.keys().map(String::as_str).collect()
    }

    pub fn resolve_profile_name<'a>(&'a self, override_name: Option<&'a str>) -> Option<&'a str> {
        override_name
            .map(str::trim)
            .filter(|s| !s.is_empty() && self.quality_profiles.contains_key(*s))
            .or_else(|| {
                self.default_quality_profile
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty() && self.quality_profiles.contains_key(*s))
            })
    }

    pub fn resolved_profile(&self, override_name: Option<&str>) -> Option<(&str, &QualityProfile)> {
        let name = self.resolve_profile_name(override_name)?;
        self.quality_profiles
            .get_key_value(name)
            .map(|(k, p)| (k.as_str(), p))
    }

    /// Returns a cloned `IndexersConfig` with the requested quality profile (or default profile) applied.
    pub fn effective_for_profile(&self, override_name: Option<&str>) -> Self {
        let Some((_, profile)) = self.resolved_profile(override_name) else {
            return self.clone();
        };
        let mut effective = self.clone();
        if let Some(ref res) = profile.preferred_resolutions {
            effective.prowlarr.preferred_resolutions = res.clone();
        }
        if let Some(min_seeders) = profile.min_seeders {
            effective.prowlarr.min_seeders = min_seeders;
        }
        if profile.min_size_mb.is_some() {
            effective.prowlarr.min_size_mb = profile.min_size_mb;
        }
        if profile.max_size_mb.is_some() {
            effective.prowlarr.max_size_mb = profile.max_size_mb;
        }
        if profile.max_season_size_mb.is_some() {
            effective.prowlarr.max_season_size_mb = profile.max_season_size_mb;
        }
        if !profile.scoring_rules.is_empty() {
            effective.scoring_rules = profile.scoring_rules.clone();
        }
        if !profile.indexer_flag_scores.is_empty() {
            effective.indexer_flag_scores = profile.indexer_flag_scores.clone();
        }
        effective
    }
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct ProwlarrConfig {
    #[serde(default = "default_prowlarr_url")]
    pub url: String,
    #[serde(default)]
    pub unix_socket: Option<PathBuf>,
    #[serde(default)]
    pub api_key: String,
    #[serde(default = "default_timeout_seconds")]
    pub timeout_seconds: u64,
    #[serde(default = "default_min_seeders")]
    pub min_seeders: i64,
    #[serde(default)]
    pub min_size_mb: Option<u64>,
    #[serde(default)]
    pub max_size_mb: Option<u64>,
    #[serde(default)]
    pub max_season_size_mb: Option<u64>,
    #[serde(default = "default_preferred_resolutions")]
    pub preferred_resolutions: Vec<String>,
    #[serde(default)]
    pub indexer_ids: Vec<i64>,
}

impl Default for ProwlarrConfig {
    fn default() -> Self {
        Self {
            url: default_prowlarr_url(),
            unix_socket: None,
            api_key: String::new(),
            timeout_seconds: default_timeout_seconds(),
            min_seeders: default_min_seeders(),
            min_size_mb: None,
            max_size_mb: None,
            max_season_size_mb: None,
            preferred_resolutions: default_preferred_resolutions(),
            indexer_ids: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct ScoringRule {
    pub name: String,
    pub keywords: Vec<String>,
    pub score: i32,
    #[serde(default)]
    pub negate: bool,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
pub struct DownloadsConfig {
    #[serde(default)]
    pub qbittorrent: QbittorrentConfig,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct QbittorrentConfig {
    #[serde(default = "default_qbittorrent_url")]
    pub url: String,
    #[serde(default)]
    pub unix_socket: Option<PathBuf>,
    #[serde(default = "default_qbittorrent_user")]
    pub username: String,
    #[serde(default)]
    pub password: String,
    #[serde(default = "default_category_movies")]
    pub category_movies: String,
    #[serde(default = "default_category_tv")]
    pub category_tv: String,
    #[serde(default = "default_poll_interval_seconds")]
    pub poll_interval_seconds: u64,
    #[serde(default = "default_true")]
    pub auto_import: bool,
    #[serde(default)]
    pub stalled_timeout_minutes: u64,
    #[serde(default = "default_true")]
    pub auto_retry_failed: bool,
}

impl Default for QbittorrentConfig {
    fn default() -> Self {
        Self {
            url: default_qbittorrent_url(),
            unix_socket: None,
            username: default_qbittorrent_user(),
            password: String::new(),
            category_movies: default_category_movies(),
            category_tv: default_category_tv(),
            poll_interval_seconds: default_poll_interval_seconds(),
            auto_import: true,
            stalled_timeout_minutes: 0,
            auto_retry_failed: true,
        }
    }
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct MonitoringConfig {
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default = "default_metadata_refresh_interval_minutes")]
    pub metadata_refresh_interval_minutes: u64,
    #[serde(default = "default_episode_search_interval_minutes")]
    pub episode_search_interval_minutes: u64,
    #[serde(default)]
    pub air_date_delay_days: u32,
    #[serde(default)]
    pub movie_release_delay_days: u32,
}

impl Default for MonitoringConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            metadata_refresh_interval_minutes: default_metadata_refresh_interval_minutes(),
            episode_search_interval_minutes: default_episode_search_interval_minutes(),
            air_date_delay_days: 0,
            movie_release_delay_days: 0,
        }
    }
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
pub struct NotificationsConfig {
    #[serde(default)]
    pub ntfy: NtfyConfig,
    #[serde(default)]
    pub jellyfin: JellyfinConfig,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum JellyfinUpdateMode {
    Targeted,
    Full,
}

impl JellyfinUpdateMode {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Targeted => "targeted",
            Self::Full => "full",
        }
    }
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct JellyfinConfig {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default = "default_jellyfin_url")]
    pub url: String,
    #[serde(default)]
    pub unix_socket: Option<PathBuf>,
    #[serde(default)]
    pub api_key: String,
    #[serde(default = "default_jellyfin_update_mode")]
    pub update_mode: JellyfinUpdateMode,
    #[serde(default)]
    pub remote_movie_directory: Option<PathBuf>,
    #[serde(default)]
    pub remote_tv_directory: Option<PathBuf>,
    #[serde(default = "default_jellyfin_timeout_seconds")]
    pub timeout_seconds: u64,
}

impl Default for JellyfinConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            url: default_jellyfin_url(),
            unix_socket: None,
            api_key: String::new(),
            update_mode: default_jellyfin_update_mode(),
            remote_movie_directory: None,
            remote_tv_directory: None,
            timeout_seconds: default_jellyfin_timeout_seconds(),
        }
    }
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct NtfyConfig {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default = "default_ntfy_url")]
    pub url: String,
    #[serde(default)]
    pub unix_socket: Option<PathBuf>,
    #[serde(default)]
    pub topic: String,
    #[serde(default)]
    pub token: String,
    #[serde(default)]
    pub username: String,
    #[serde(default)]
    pub password: String,
    #[serde(default = "default_ntfy_priority")]
    pub priority: u8,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default = "default_ntfy_timeout_seconds")]
    pub timeout_seconds: u64,
    #[serde(default)]
    pub events: NtfyEventsConfig,
}

impl Default for NtfyConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            url: default_ntfy_url(),
            unix_socket: None,
            topic: String::new(),
            token: String::new(),
            username: String::new(),
            password: String::new(),
            priority: default_ntfy_priority(),
            tags: Vec::new(),
            timeout_seconds: default_ntfy_timeout_seconds(),
            events: NtfyEventsConfig::default(),
        }
    }
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct NtfyEventsConfig {
    #[serde(default = "default_true")]
    pub request_created: bool,
    #[serde(default = "default_true")]
    pub request_approved: bool,
    #[serde(default = "default_true")]
    pub request_declined: bool,
    #[serde(default = "default_true")]
    pub download_grabbed: bool,
    #[serde(default = "default_true")]
    pub media_available: bool,
    #[serde(default = "default_true")]
    pub download_failed: bool,
}

impl Default for NtfyEventsConfig {
    fn default() -> Self {
        Self {
            request_created: true,
            request_approved: true,
            request_declined: true,
            download_grabbed: true,
            media_available: true,
            download_failed: true,
        }
    }
}

impl Config {
    /// Loads config using standard path resolution:
    /// `MEDIARR_CONFIG`, `./config.toml` (if present), XDG config dirs, or `/etc/mediarr/config.toml`.
    pub fn load_default() -> Result<Self, ConfigError> {
        let path = resolve_config_path(None);
        Self::load_from_path(&path)
    }

    pub fn load_from_path(path: &Path) -> Result<Self, ConfigError> {
        if !path.exists() {
            return Err(ConfigError::NotFound {
                path: path.to_path_buf(),
            });
        }
        let raw = std::fs::read_to_string(path).map_err(|source| ConfigError::Read {
            path: path.to_path_buf(),
            source,
        })?;
        let config: Self = toml::from_str(&raw).map_err(|source| ConfigError::Parse {
            path: path.to_path_buf(),
            source,
        })?;
        config.validate()?;
        Ok(config)
    }

    pub fn parse_str(raw: &str) -> Result<Self, ConfigError> {
        let config: Self = toml::from_str(raw).map_err(|source| ConfigError::Parse {
            path: PathBuf::from("<inline>"),
            source,
        })?;
        config.validate()?;
        Ok(config)
    }

    pub fn validate(&self) -> Result<(), ConfigError> {
        validate_unix_socket_field("server.unix_socket", self.server.unix_socket.as_deref())?;
        if let Some(mode) = self.server.unix_socket_mode
            && mode > 0o7777
        {
            return Err(ConfigError::Validation(
                "server.unix_socket_mode must be a valid octal permission mode (0000..=7777)"
                    .into(),
            ));
        }
        if self.server.unix_socket.is_none() {
            if self.server.host.trim().is_empty() {
                return Err(ConfigError::Validation(
                    "server.host cannot be empty".into(),
                ));
            }
            if self.server.port == 0 {
                return Err(ConfigError::Validation("server.port must be > 0".into()));
            }
        }
        for proxy in &self.server.trusted_proxies {
            let trimmed = proxy.trim();
            let valid = trimmed.parse::<std::net::IpAddr>().is_ok()
                || trimmed.parse::<topcoat::router::IpNet>().is_ok();
            if !valid {
                return Err(ConfigError::Validation(format!(
                    "server.trusted_proxies contains invalid IP address or CIDR '{proxy}'"
                )));
            }
        }
        if self.auth.session_lifetime_hours == 0 {
            return Err(ConfigError::Validation(
                "auth.session_lifetime_hours must be > 0".into(),
            ));
        }
        if self.auth.login_rate_limit_attempts > 0 && self.auth.login_rate_limit_window_seconds == 0
        {
            return Err(ConfigError::Validation(
                "auth.login_rate_limit_window_seconds must be > 0 when login_rate_limit_attempts > 0"
                    .into(),
            ));
        }
        validate_integration_endpoint(
            "downloads.qbittorrent",
            &self.downloads.qbittorrent.url,
            self.downloads.qbittorrent.unix_socket.as_deref(),
            true,
        )?;
        if self.downloads.qbittorrent.poll_interval_seconds == 0 {
            return Err(ConfigError::Validation(
                "downloads.qbittorrent.poll_interval_seconds must be > 0".into(),
            ));
        }
        if self.monitoring.metadata_refresh_interval_minutes == 0 {
            return Err(ConfigError::Validation(
                "monitoring.metadata_refresh_interval_minutes must be > 0".into(),
            ));
        }
        if self.monitoring.episode_search_interval_minutes == 0 {
            return Err(ConfigError::Validation(
                "monitoring.episode_search_interval_minutes must be > 0".into(),
            ));
        }
        validate_integration_endpoint(
            "indexers.prowlarr",
            &self.indexers.prowlarr.url,
            self.indexers.prowlarr.unix_socket.as_deref(),
            true,
        )?;
        if self.indexers.prowlarr.timeout_seconds == 0 {
            return Err(ConfigError::Validation(
                "indexers.prowlarr.timeout_seconds must be > 0".into(),
            ));
        }
        if let Some(ref default_prof) = self.indexers.default_quality_profile {
            let trimmed = default_prof.trim();
            if !trimmed.is_empty() && !self.indexers.quality_profiles.contains_key(trimmed) {
                return Err(ConfigError::Validation(format!(
                    "indexers.default_quality_profile '{trimmed}' does not exist in [indexers.quality_profiles.*]"
                )));
            }
        }
        validate_size_bounds(
            "indexers.prowlarr",
            self.indexers.prowlarr.min_size_mb,
            self.indexers.prowlarr.max_size_mb,
            self.indexers.prowlarr.max_season_size_mb,
        )?;
        for (name, profile) in &self.indexers.quality_profiles {
            if name.trim().is_empty() {
                return Err(ConfigError::Validation(
                    "indexers.quality_profiles cannot contain an empty profile name".into(),
                ));
            }
            validate_size_bounds(
                &format!("indexers.quality_profiles.{name}"),
                profile.min_size_mb,
                profile.max_size_mb,
                profile.max_season_size_mb,
            )?;
        }
        if self.media.remote_download_prefix.is_some() ^ self.media.local_download_prefix.is_some()
        {
            return Err(ConfigError::Validation(
                "media.remote_download_prefix and media.local_download_prefix must either both be set or both be omitted"
                    .into(),
            ));
        }
        for lang in &self.media.languages.preferred {
            if crate::services::languages::normalize_language_code(lang).is_none() {
                return Err(ConfigError::Validation(format!(
                    "media.languages.preferred contains unrecognized language code '{lang}'"
                )));
            }
        }
        if !self.auth.local_enabled && !self.auth.oidc.enabled {
            return Err(ConfigError::Validation(
                "at least one of auth.local_enabled or auth.oidc.enabled must be true".into(),
            ));
        }
        validate_integration_endpoint(
            "auth.oidc",
            &self.auth.oidc.issuer_url,
            self.auth.oidc.unix_socket.as_deref(),
            false,
        )?;
        if self.auth.oidc.enabled {
            if self.auth.oidc.issuer_url.trim().is_empty() {
                return Err(ConfigError::Validation(
                    "auth.oidc.issuer_url is required when auth.oidc.enabled = true".into(),
                ));
            }
            if self.auth.oidc.client_id.trim().is_empty() {
                return Err(ConfigError::Validation(
                    "auth.oidc.client_id is required when auth.oidc.enabled = true".into(),
                ));
            }
        }
        validate_integration_endpoint(
            "notifications.ntfy",
            &self.notifications.ntfy.url,
            self.notifications.ntfy.unix_socket.as_deref(),
            true,
        )?;
        if self.notifications.ntfy.timeout_seconds == 0 {
            return Err(ConfigError::Validation(
                "notifications.ntfy.timeout_seconds must be > 0".into(),
            ));
        }
        if !(1..=5).contains(&self.notifications.ntfy.priority) {
            return Err(ConfigError::Validation(
                "notifications.ntfy.priority must be between 1 and 5".into(),
            ));
        }
        if self.notifications.ntfy.enabled {
            let ntfy = &self.notifications.ntfy;
            if ntfy.url.trim().is_empty() && ntfy.unix_socket.is_none() {
                return Err(ConfigError::Validation(
                    "notifications.ntfy.url or notifications.ntfy.unix_socket is required when notifications.ntfy.enabled = true"
                        .into(),
                ));
            }
            let topic = ntfy.topic.trim();
            if topic.is_empty() {
                return Err(ConfigError::Validation(
                    "notifications.ntfy.topic is required when notifications.ntfy.enabled = true"
                        .into(),
                ));
            }
            if topic.contains('/') || topic.chars().any(char::is_whitespace) {
                return Err(ConfigError::Validation(
                    "notifications.ntfy.topic must not contain slashes or whitespace".into(),
                ));
            }
            let has_token = !ntfy.token.trim().is_empty();
            let has_user = !ntfy.username.trim().is_empty();
            let has_pass = !ntfy.password.trim().is_empty();
            if has_token && (has_user || has_pass) {
                return Err(ConfigError::Validation(
                    "notifications.ntfy: configure either token or username/password, not both"
                        .into(),
                ));
            }
            if has_user ^ has_pass {
                return Err(ConfigError::Validation(
                    "notifications.ntfy.username and notifications.ntfy.password must either both be set or both be empty"
                        .into(),
                ));
            }
        }
        validate_integration_endpoint(
            "notifications.jellyfin",
            &self.notifications.jellyfin.url,
            self.notifications.jellyfin.unix_socket.as_deref(),
            true,
        )?;
        if self.notifications.jellyfin.timeout_seconds == 0 {
            return Err(ConfigError::Validation(
                "notifications.jellyfin.timeout_seconds must be > 0".into(),
            ));
        }
        if self.notifications.jellyfin.enabled {
            if self.notifications.jellyfin.url.trim().is_empty()
                && self.notifications.jellyfin.unix_socket.is_none()
            {
                return Err(ConfigError::Validation(
                    "notifications.jellyfin.url or notifications.jellyfin.unix_socket is required when notifications.jellyfin.enabled = true"
                        .into(),
                ));
            }
            if self.notifications.jellyfin.api_key.trim().is_empty() {
                return Err(ConfigError::Validation(
                    "notifications.jellyfin.api_key is required when notifications.jellyfin.enabled = true"
                        .into(),
                ));
            }
        }
        Ok(())
    }

    pub fn is_admin_email(&self, email: &str) -> bool {
        let email_lc = email.trim().to_ascii_lowercase();
        self.auth
            .admin_emails
            .iter()
            .any(|e| e.trim().to_ascii_lowercase() == email_lc)
    }

    pub fn session_lifetime(&self) -> std::time::Duration {
        std::time::Duration::from_secs(self.auth.session_lifetime_hours * 3600)
    }

    /// Returns non-fatal production hygiene warnings for startup logs and `--check-config`.
    pub fn startup_warnings(&self) -> Vec<String> {
        let mut warnings = Vec::new();
        let base_url_lc = self.server.base_url.trim().to_ascii_lowercase();
        if base_url_lc.starts_with("https://") && !self.auth.secure_cookies {
            warnings.push(
                "server.base_url uses https:// but auth.secure_cookies is false; set auth.secure_cookies = true in production."
                    .into(),
            );
        }
        if self.server.unix_socket_path().is_none()
            && matches!(self.server.host.trim(), "0.0.0.0" | "::")
            && !self.auth.secure_cookies
            && self.auth.local_enabled
        {
            warnings.push(
                "server.host binds all interfaces with auth.secure_cookies = false; place Mediarr behind an HTTPS reverse proxy and enable auth.secure_cookies = true."
                    .into(),
            );
        }
        if self.downloads.qbittorrent.password == "adminadmin" {
            warnings.push(
                "downloads.qbittorrent.password is set to the development default ('adminadmin'); change it for production."
                    .into(),
            );
        }
        if self.metadata.tmdb.api_key.trim().is_empty() {
            warnings.push(
                "metadata.tmdb.api_key is empty; Discover and media search will be disabled until configured."
                    .into(),
            );
        }
        if self.indexers.prowlarr.api_key.trim().is_empty() {
            warnings.push(
                "indexers.prowlarr.api_key is empty; release search and auto-grab will be disabled until configured."
                    .into(),
            );
        }
        warnings
    }
}

fn is_regular_user_home(home: &str) -> bool {
    let trimmed = home.trim();
    if trimmed.is_empty() {
        return false;
    }
    !matches!(
        trimmed,
        "/" | "/root" | "/nonexistent" | "/var/empty" | "/var/lib/mediarr"
    ) && !trimmed.starts_with("/var/lib/")
        && !trimmed.starts_with("/run/")
}

fn first_colon_entry(raw: &str) -> Option<&str> {
    raw.split(':').map(str::trim).find(|s| !s.is_empty())
}

/// Resolves the default application data directory (SQLite DB and caches).
///
/// Precedence:
/// 1. `MEDIARR_DATA_DIR`
/// 2. `STATE_DIRECTORY` (systemd `StateDirectory=mediarr` -> `/var/lib/mediarr`)
/// 3. `XDG_DATA_HOME/mediarr`
/// 4. `$HOME/.local/share/mediarr` (for regular interactive user accounts)
/// 5. `/var/lib/mediarr` (distro system service default)
pub fn default_data_dir() -> PathBuf {
    resolve_data_dir_with(|key| std::env::var(key).ok())
}

/// Resolves the application cache directory inside the data directory.
pub fn default_cache_dir() -> PathBuf {
    default_data_dir().join("cache")
}

pub fn resolve_data_dir_with<F>(get_env: F) -> PathBuf
where
    F: Fn(&str) -> Option<String>,
{
    if let Some(dir) = get_env("MEDIARR_DATA_DIR")
        && !dir.trim().is_empty()
    {
        return PathBuf::from(dir.trim());
    }
    if let Some(state_dir) = get_env("STATE_DIRECTORY")
        && let Some(first) = first_colon_entry(&state_dir)
    {
        return PathBuf::from(first);
    }
    if let Some(xdg_data) = get_env("XDG_DATA_HOME")
        && !xdg_data.trim().is_empty()
    {
        return PathBuf::from(xdg_data.trim()).join("mediarr");
    }
    if let Some(home) = get_env("HOME")
        && is_regular_user_home(&home)
    {
        return PathBuf::from(home.trim())
            .join(".local")
            .join("share")
            .join("mediarr");
    }
    PathBuf::from(SYSTEM_DATA_DIR)
}

/// Resolves the configuration file path.
///
/// Precedence:
/// 1. Explicit CLI `--config` path
/// 2. `MEDIARR_CONFIG` environment variable
/// 3. First existing file among:
///    - `./config.toml` (local development checkout)
///    - `$XDG_CONFIG_HOME/mediarr/config.toml` (or `$HOME/.config/mediarr/config.toml` for regular users)
///    - `$CONFIGURATION_DIRECTORY/{config.toml,config}` (systemd `ConfigurationDirectory=mediarr`)
///    - `/etc/mediarr/config.toml` and `/etc/mediarr/config`
///    - `$XDG_CONFIG_DIRS` entries (`<dir>/mediarr/config.toml`, default `/etc/xdg`)
/// 4. Primary expected path for the current environment when none exist yet.
pub fn resolve_config_path(cli_path: Option<PathBuf>) -> PathBuf {
    resolve_config_path_with(cli_path, |key| std::env::var(key).ok(), Path::is_file)
}

pub fn resolve_config_path_with<F, E>(cli_path: Option<PathBuf>, get_env: F, is_file: E) -> PathBuf
where
    F: Fn(&str) -> Option<String>,
    E: Fn(&Path) -> bool,
{
    if let Some(path) = cli_path {
        return path;
    }
    if let Some(env_path) = get_env("MEDIARR_CONFIG")
        && !env_path.trim().is_empty()
    {
        return PathBuf::from(env_path.trim());
    }

    let mut candidates = Vec::new();
    candidates.push(PathBuf::from("config.toml"));

    let xdg_user_config = if let Some(xdg_cfg) = get_env("XDG_CONFIG_HOME")
        && !xdg_cfg.trim().is_empty()
    {
        Some(
            PathBuf::from(xdg_cfg.trim())
                .join("mediarr")
                .join("config.toml"),
        )
    } else if let Some(home) = get_env("HOME")
        && is_regular_user_home(&home)
    {
        Some(
            PathBuf::from(home.trim())
                .join(".config")
                .join("mediarr")
                .join("config.toml"),
        )
    } else {
        None
    };

    if let Some(path) = &xdg_user_config {
        candidates.push(path.clone());
    }

    let systemd_cfg_dir = get_env("CONFIGURATION_DIRECTORY")
        .and_then(|raw| first_colon_entry(&raw).map(PathBuf::from));
    if let Some(dir) = &systemd_cfg_dir {
        candidates.push(dir.join("config.toml"));
        candidates.push(dir.join("config"));
    }

    candidates.push(PathBuf::from(SYSTEM_CONFIG_PATH));
    candidates.push(PathBuf::from(SYSTEM_CONFIG_ALT_PATH));

    let xdg_config_dirs = get_env("XDG_CONFIG_DIRS")
        .filter(|v| !v.trim().is_empty())
        .unwrap_or_else(|| "/etc/xdg".to_string());
    for dir in xdg_config_dirs
        .split(':')
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        candidates.push(PathBuf::from(dir).join("mediarr").join("config.toml"));
    }

    if let Some(found) = candidates.into_iter().find(|p| is_file(p)) {
        return found;
    }

    if let Some(path) = xdg_user_config {
        return path;
    }
    if let Some(dir) = systemd_cfg_dir {
        return dir.join("config.toml");
    }
    PathBuf::from(SYSTEM_CONFIG_PATH)
}

fn default_host() -> String {
    "127.0.0.1".to_string()
}
fn default_port() -> u16 {
    3000
}
fn default_base_url() -> String {
    "http://localhost:3000".to_string()
}
fn default_db_path() -> PathBuf {
    default_data_dir().join("mediarr.db")
}
fn default_movie_dir() -> PathBuf {
    default_data_dir().join("media").join("movies")
}
fn default_tv_dir() -> PathBuf {
    default_data_dir().join("media").join("tv")
}
fn default_download_dir() -> PathBuf {
    default_data_dir().join("downloads")
}
fn default_import_mode() -> ImportMode {
    ImportMode::Hardlink
}
fn default_preferred_languages() -> Vec<String> {
    vec!["original".to_string()]
}
fn default_true() -> bool {
    true
}
fn default_session_lifetime_hours() -> u64 {
    24 * 14
}
fn default_login_rate_limit_attempts() -> u32 {
    10
}
fn default_login_rate_limit_window_seconds() -> u64 {
    300
}

fn validate_size_bounds(
    section: &str,
    min_size_mb: Option<u64>,
    max_size_mb: Option<u64>,
    max_season_size_mb: Option<u64>,
) -> Result<(), ConfigError> {
    if let (Some(min), Some(max)) = (min_size_mb, max_size_mb)
        && min > 0
        && max > 0
        && min > max
    {
        return Err(ConfigError::Validation(format!(
            "{section}.min_size_mb ({min}) cannot exceed {section}.max_size_mb ({max})"
        )));
    }
    if let (Some(min), Some(max_s)) = (min_size_mb, max_season_size_mb)
        && min > 0
        && max_s > 0
        && min > max_s
    {
        return Err(ConfigError::Validation(format!(
            "{section}.min_size_mb ({min}) cannot exceed {section}.max_season_size_mb ({max_s})"
        )));
    }
    Ok(())
}
fn default_oidc_display_name() -> String {
    "Authelia".to_string()
}
fn default_oidc_scopes() -> Vec<String> {
    vec![
        "openid".into(),
        "profile".into(),
        "email".into(),
        "groups".into(),
    ]
}
fn default_tmdb_base_url() -> String {
    "https://api.themoviedb.org/3".to_string()
}
fn default_tmdb_image_base_url() -> String {
    "https://image.tmdb.org/t/p".to_string()
}
fn default_language() -> String {
    "en-US".to_string()
}
pub const DEFAULT_PROWLARR_URL: &str = "http://localhost:9696";
pub const DEFAULT_QBITTORRENT_URL: &str = "http://localhost:8080";
pub const DEFAULT_NTFY_URL: &str = "https://ntfy.sh";
pub const DEFAULT_JELLYFIN_URL: &str = "http://127.0.0.1:8096";

fn validate_unix_socket_field(field_name: &str, socket: Option<&Path>) -> Result<(), ConfigError> {
    let Some(path) = socket else {
        return Ok(());
    };
    if path.as_os_str().to_string_lossy().trim().is_empty() {
        return Err(ConfigError::Validation(format!(
            "{field_name} cannot be empty"
        )));
    }
    #[cfg(not(unix))]
    {
        return Err(ConfigError::Validation(format!(
            "{field_name} is only supported on Unix platforms"
        )));
    }
    #[cfg(unix)]
    Ok(())
}

fn strip_unix_url_prefix(url: &str) -> Option<&str> {
    let trimmed = url.trim();
    if trimmed.len() >= 7 && trimmed[..7].eq_ignore_ascii_case("unix://") {
        Some(&trimmed[7..])
    } else {
        None
    }
}

fn validate_integration_endpoint(
    section: &str,
    url: &str,
    unix_socket: Option<&Path>,
    allow_unix_url: bool,
) -> Result<(), ConfigError> {
    validate_unix_socket_field(&format!("{section}.unix_socket"), unix_socket)?;

    if let Some(raw_path) = strip_unix_url_prefix(url) {
        if !allow_unix_url {
            return Err(ConfigError::Validation(format!(
                "{section}.issuer_url must be an HTTP(S) URL; use {section}.unix_socket for Unix domain socket transport"
            )));
        }
        if unix_socket.is_some() {
            return Err(ConfigError::Validation(format!(
                "{section}: configure either unix_socket or a unix:// URL, not both"
            )));
        }
        if raw_path.trim().is_empty() {
            return Err(ConfigError::Validation(format!(
                "{section}.url unix:// socket path cannot be empty"
            )));
        }
        #[cfg(not(unix))]
        {
            return Err(ConfigError::Validation(format!(
                "{section}.url unix:// sockets are only supported on Unix platforms"
            )));
        }
    }

    Ok(())
}

fn deserialize_optional_octal_mode<'de, D>(deserializer: D) -> Result<Option<u32>, D::Error>
where
    D: Deserializer<'de>,
{
    struct ModeVisitor;

    impl<'de> Visitor<'de> for ModeVisitor {
        type Value = Option<u32>;

        fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.write_str("an octal permission string like \"0660\" or an integer mode like 0o660")
        }

        fn visit_none<E>(self) -> Result<Self::Value, E> {
            Ok(None)
        }

        fn visit_unit<E>(self) -> Result<Self::Value, E> {
            Ok(None)
        }

        fn visit_some<D>(self, deserializer: D) -> Result<Self::Value, D::Error>
        where
            D: Deserializer<'de>,
        {
            deserializer.deserialize_any(self)
        }

        fn visit_u64<E>(self, v: u64) -> Result<Self::Value, E>
        where
            E: de::Error,
        {
            u32::try_from(v)
                .map(Some)
                .map_err(|_| E::custom(format!("unix_socket_mode out of range: {v}")))
        }

        fn visit_i64<E>(self, v: i64) -> Result<Self::Value, E>
        where
            E: de::Error,
        {
            if v < 0 {
                return Err(E::custom("unix_socket_mode cannot be negative"));
            }
            u32::try_from(v)
                .map(Some)
                .map_err(|_| E::custom(format!("unix_socket_mode out of range: {v}")))
        }

        fn visit_str<E>(self, v: &str) -> Result<Self::Value, E>
        where
            E: de::Error,
        {
            let trimmed = v.trim();
            if trimmed.is_empty() {
                return Ok(None);
            }
            let digits = trimmed
                .strip_prefix("0o")
                .or_else(|| trimmed.strip_prefix("0O"))
                .unwrap_or(trimmed);
            u32::from_str_radix(digits, 8)
                .map(Some)
                .map_err(|_| E::custom(format!("invalid octal unix_socket_mode '{v}'")))
        }
    }

    deserializer.deserialize_option(ModeVisitor)
}

fn default_prowlarr_url() -> String {
    DEFAULT_PROWLARR_URL.to_string()
}
fn default_timeout_seconds() -> u64 {
    30
}
fn default_min_seeders() -> i64 {
    1
}
fn default_preferred_resolutions() -> Vec<String> {
    vec!["1080p".into(), "2160p".into(), "720p".into()]
}
fn default_qbittorrent_url() -> String {
    DEFAULT_QBITTORRENT_URL.to_string()
}
fn default_qbittorrent_user() -> String {
    "admin".to_string()
}
fn default_category_movies() -> String {
    "mediarr-movies".to_string()
}
fn default_category_tv() -> String {
    "mediarr-tv".to_string()
}
fn default_poll_interval_seconds() -> u64 {
    15
}
fn default_metadata_refresh_interval_minutes() -> u64 {
    360
}
fn default_episode_search_interval_minutes() -> u64 {
    60
}
fn default_ntfy_url() -> String {
    DEFAULT_NTFY_URL.to_string()
}
fn default_ntfy_priority() -> u8 {
    3
}
fn default_ntfy_timeout_seconds() -> u64 {
    15
}
fn default_jellyfin_url() -> String {
    DEFAULT_JELLYFIN_URL.to_string()
}
fn default_jellyfin_update_mode() -> JellyfinUpdateMode {
    JellyfinUpdateMode::Targeted
}
fn default_jellyfin_timeout_seconds() -> u64 {
    15
}
