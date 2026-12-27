use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use topcoat::context::{Cx, context};
use topcoat::cookie::{Cookie, Cookies, SameSite, cookies};

use crate::i18n::t;
use crate::services::auth::AuthValidationError;
use crate::state::AppState;

pub const FLASH_COOKIE_NAME: &str = "mediarr_flash";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FlashKind {
    Success,
    Error,
    Info,
    Warning,
}

impl FlashKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Success => "success",
            Self::Error => "error",
            Self::Info => "info",
            Self::Warning => "warning",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "k", rename_all = "snake_case")]
pub enum FlashText {
    LoginSignedOut,
    LoginLocalDisabled,
    LoginInvalidCredentials,
    AuthInvalidEmail,
    AuthInvalidUsername,
    AuthPasswordTooShort,
    AuthLocalRegDisabled,
    AuthPublicRegDisabled,
    AuthAlreadyRegistered,
    OidcDisabled,
    OidcInvalidCallback,
    OidcMissingCode,
    OidcDenied {
        detail: String,
    },
    OidcLoginError {
        detail: String,
    },
    OidcFailed {
        detail: String,
    },
    LibraryScanDone {
        movies: usize,
        episodes: usize,
    },
    LibraryItemRemoved {
        title: String,
        files_deleted: usize,
    },
    LangOverrideSaved,
    LangOverrideReset,
    MovieReqDownloading,
    MovieReqApproved,
    MovieReqAvailable,
    MovieReqPending,
    TvSelectRequired,
    TvReqDownloading,
    TvReqApproved,
    TvReqPending,
    TvTrackedAll {
        title: String,
    },
    TvTrackedFuture {
        title: String,
    },
    TvUntracked {
        title: String,
    },
    TvSeasonMonitored {
        season: i32,
    },
    TvSeasonUnmonitored {
        season: i32,
    },
    TvEpisodeMonitored {
        code: String,
    },
    TvEpisodeUnmonitored {
        code: String,
    },
    TvSearchMissingDone {
        searched: usize,
        grabbed: usize,
    },
    TvSearchMissingNone,
    GrabSent {
        title: String,
    },
    RequestsApproved,
    RequestsDeclined,
    RequestsRemoved,
    ActivitySynced,
    ActivityNotFound,
    ActivityImported {
        count: usize,
    },
    ActivityRemoved,
    ActivityBlocklistedGrabbed {
        title: String,
    },
    ActivityBlocklistedNone,
    ActivityUnblocked,
    QualityProfileSaved,
    MovieMonitored {
        title: String,
    },
    MovieUnmonitored {
        title: String,
    },
    AdminUserCreated {
        username: String,
    },
    AdminUserUpdated,
    AdminCannotDeleteSelf,
    AdminUserDeleted,
    AdminNtfyTestSent,
    AdminJellyfinRefreshed,
    AdminTvMonitorDone {
        discovered: usize,
        grabbed: usize,
    },
    AdminMonitorAllDone {
        discovered: usize,
        tv_grabbed: usize,
        movie_grabbed: usize,
    },
    CalendarTokenRotated,
    Raw {
        message: String,
    },
}

impl FlashText {
    pub fn from_auth_error(err: &anyhow::Error) -> Self {
        if let Some(auth_err) = err.downcast_ref::<AuthValidationError>().or_else(|| {
            err.chain()
                .find_map(|cause| cause.downcast_ref::<AuthValidationError>())
        }) {
            match auth_err {
                AuthValidationError::InvalidEmail => Self::AuthInvalidEmail,
                AuthValidationError::InvalidUsernameLength => Self::AuthInvalidUsername,
                AuthValidationError::PasswordTooShort => Self::AuthPasswordTooShort,
                AuthValidationError::LocalRegistrationDisabled => Self::AuthLocalRegDisabled,
                AuthValidationError::PublicRegistrationDisabled => Self::AuthPublicRegDisabled,
                AuthValidationError::AlreadyRegistered => Self::AuthAlreadyRegistered,
            }
        } else {
            Self::Raw {
                message: err.to_string(),
            }
        }
    }

    pub fn resolve(&self, cx: &Cx) -> String {
        match self {
            Self::LoginSignedOut => t!(login_signed_out).resolve(cx).into_owned(),
            Self::LoginLocalDisabled => t!(login_local_disabled).resolve(cx).into_owned(),
            Self::LoginInvalidCredentials => t!(login_invalid_credentials).resolve(cx).into_owned(),
            Self::AuthInvalidEmail => t!(auth_err_invalid_email).resolve(cx).into_owned(),
            Self::AuthInvalidUsername => t!(auth_err_invalid_username).resolve(cx).into_owned(),
            Self::AuthPasswordTooShort => t!(auth_err_password_too_short).resolve(cx).into_owned(),
            Self::AuthLocalRegDisabled => t!(auth_err_local_reg_disabled).resolve(cx).into_owned(),
            Self::AuthPublicRegDisabled => {
                t!(auth_err_public_reg_disabled).resolve(cx).into_owned()
            }
            Self::AuthAlreadyRegistered => t!(auth_err_already_registered).resolve(cx).into_owned(),
            Self::OidcDisabled => t!(oidc_err_disabled).resolve(cx).into_owned(),
            Self::OidcInvalidCallback => t!(oidc_err_invalid_callback).resolve(cx).into_owned(),
            Self::OidcMissingCode => t!(oidc_err_missing_code).resolve(cx).into_owned(),
            Self::OidcDenied { detail } => t!(oidc_err_denied, detail: detail.as_str())
                .resolve(cx)
                .into_owned(),
            Self::OidcLoginError { detail } => t!(oidc_err_login, detail: detail.as_str())
                .resolve(cx)
                .into_owned(),
            Self::OidcFailed { detail } => t!(oidc_err_failed, detail: detail.as_str())
                .resolve(cx)
                .into_owned(),
            Self::LibraryScanDone { movies, episodes } => {
                t!(library_scan_done, movies: *movies, episodes: *episodes)
                    .resolve(cx)
                    .into_owned()
            }
            Self::LibraryItemRemoved {
                title,
                files_deleted,
            } => {
                if *files_deleted > 0 {
                    t!(
                        library_removed_with_files,
                        title: title.as_str(),
                        files: *files_deleted,
                    )
                    .resolve(cx)
                    .into_owned()
                } else {
                    t!(library_removed_db_only, title: title.as_str())
                        .resolve(cx)
                        .into_owned()
                }
            }
            Self::LangOverrideSaved => t!(lang_override_saved).resolve(cx).into_owned(),
            Self::LangOverrideReset => t!(lang_override_reset).resolve(cx).into_owned(),
            Self::MovieReqDownloading => t!(movie_req_downloading).resolve(cx).into_owned(),
            Self::MovieReqApproved => t!(movie_req_approved).resolve(cx).into_owned(),
            Self::MovieReqAvailable => t!(movie_req_available).resolve(cx).into_owned(),
            Self::MovieReqPending => t!(movie_req_pending).resolve(cx).into_owned(),
            Self::TvSelectRequired => t!(tv_select_required).resolve(cx).into_owned(),
            Self::TvReqDownloading => t!(tv_req_downloading).resolve(cx).into_owned(),
            Self::TvReqApproved => t!(tv_req_approved).resolve(cx).into_owned(),
            Self::TvReqPending => t!(tv_req_pending).resolve(cx).into_owned(),
            Self::TvTrackedAll { title } => t!(tv_tracked_all_flash, title: title.as_str())
                .resolve(cx)
                .into_owned(),
            Self::TvTrackedFuture { title } => t!(tv_tracked_future_flash, title: title.as_str())
                .resolve(cx)
                .into_owned(),
            Self::TvUntracked { title } => t!(tv_untracked_flash, title: title.as_str())
                .resolve(cx)
                .into_owned(),
            Self::TvSeasonMonitored { season } => t!(tv_season_monitored_flash, season: *season)
                .resolve(cx)
                .into_owned(),
            Self::TvSeasonUnmonitored { season } => {
                t!(tv_season_unmonitored_flash, season: *season)
                    .resolve(cx)
                    .into_owned()
            }
            Self::TvEpisodeMonitored { code } => {
                t!(tv_episode_monitored_flash, code: code.as_str())
                    .resolve(cx)
                    .into_owned()
            }
            Self::TvEpisodeUnmonitored { code } => {
                t!(tv_episode_unmonitored_flash, code: code.as_str())
                    .resolve(cx)
                    .into_owned()
            }
            Self::TvSearchMissingDone { searched, grabbed } => t!(
                tv_search_missing_done,
                searched: *searched,
                grabbed: *grabbed,
            )
            .resolve(cx)
            .into_owned(),
            Self::TvSearchMissingNone => t!(tv_search_missing_none).resolve(cx).into_owned(),
            Self::GrabSent { title } => t!(grab_sent, title: title.as_str())
                .resolve(cx)
                .into_owned(),
            Self::RequestsApproved => t!(requests_msg_approved).resolve(cx).into_owned(),
            Self::RequestsDeclined => t!(requests_msg_declined).resolve(cx).into_owned(),
            Self::RequestsRemoved => t!(requests_msg_removed).resolve(cx).into_owned(),
            Self::ActivitySynced => t!(activity_msg_synced).resolve(cx).into_owned(),
            Self::ActivityNotFound => t!(activity_msg_not_found).resolve(cx).into_owned(),
            Self::ActivityImported { count } => t!(activity_msg_imported, count: *count)
                .resolve(cx)
                .into_owned(),
            Self::ActivityRemoved => t!(activity_msg_removed).resolve(cx).into_owned(),
            Self::ActivityBlocklistedGrabbed { title } => {
                t!(activity_msg_blocklisted_grabbed, title: title.as_str())
                    .resolve(cx)
                    .into_owned()
            }
            Self::ActivityBlocklistedNone => {
                t!(activity_msg_blocklisted_none).resolve(cx).into_owned()
            }
            Self::ActivityUnblocked => t!(activity_msg_unblocked).resolve(cx).into_owned(),
            Self::QualityProfileSaved => t!(quality_profile_saved).resolve(cx).into_owned(),
            Self::MovieMonitored { title } => t!(movie_monitored_flash, title: title.as_str())
                .resolve(cx)
                .into_owned(),
            Self::MovieUnmonitored { title } => t!(movie_unmonitored_flash, title: title.as_str())
                .resolve(cx)
                .into_owned(),
            Self::AdminUserCreated { username } => {
                t!(admin_users_created, username: username.as_str())
                    .resolve(cx)
                    .into_owned()
            }
            Self::AdminUserUpdated => t!(admin_users_updated).resolve(cx).into_owned(),
            Self::AdminCannotDeleteSelf => {
                t!(admin_users_cannot_delete_self).resolve(cx).into_owned()
            }
            Self::AdminUserDeleted => t!(admin_users_deleted).resolve(cx).into_owned(),
            Self::AdminNtfyTestSent => t!(admin_status_ntfy_test_sent).resolve(cx).into_owned(),
            Self::AdminJellyfinRefreshed => {
                t!(admin_status_jellyfin_refreshed).resolve(cx).into_owned()
            }
            Self::AdminTvMonitorDone {
                discovered,
                grabbed,
            } => t!(
                admin_status_tv_monitor_done,
                discovered: *discovered,
                grabbed: *grabbed,
            )
            .resolve(cx)
            .into_owned(),
            Self::AdminMonitorAllDone {
                discovered,
                tv_grabbed,
                movie_grabbed,
            } => t!(
                admin_status_monitor_all_done,
                discovered: *discovered,
                tv_grabbed: *tv_grabbed,
                movie_grabbed: *movie_grabbed,
            )
            .resolve(cx)
            .into_owned(),
            Self::CalendarTokenRotated => t!(calendar_ical_rotated).resolve(cx).into_owned(),
            Self::Raw { message } => message.clone(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FlashMessage {
    pub kind: FlashKind,
    pub text: FlashText,
}

impl FlashMessage {
    pub fn success(text: FlashText) -> Self {
        Self {
            kind: FlashKind::Success,
            text,
        }
    }

    pub fn error(text: FlashText) -> Self {
        Self {
            kind: FlashKind::Error,
            text,
        }
    }

    pub fn info(text: FlashText) -> Self {
        Self {
            kind: FlashKind::Info,
            text,
        }
    }

    pub fn warning(text: FlashText) -> Self {
        Self {
            kind: FlashKind::Warning,
            text,
        }
    }
}

#[derive(Debug, Clone)]
pub struct ResolvedFlash {
    pub kind: FlashKind,
    pub message: String,
}

fn hmac_sha256(key: &[u8; 32], data: &[u8]) -> [u8; 32] {
    let mut ipad = [0x36u8; 64];
    let mut opad = [0x5cu8; 64];
    for i in 0..32 {
        ipad[i] ^= key[i];
        opad[i] ^= key[i];
    }

    let mut inner = Sha256::new();
    inner.update(ipad);
    inner.update(data);
    let inner_hash = inner.finalize();

    let mut outer = Sha256::new();
    outer.update(opad);
    outer.update(inner_hash);
    outer.finalize().into()
}

fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (&x, &y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

fn encode_signed(key: &[u8; 32], flash: &FlashMessage) -> Option<String> {
    let json = serde_json::to_vec(flash).ok()?;
    let payload = URL_SAFE_NO_PAD.encode(&json);
    let mac = hmac_sha256(key, payload.as_bytes());
    let sig = URL_SAFE_NO_PAD.encode(mac);
    Some(format!("{payload}.{sig}"))
}

fn decode_signed(key: &[u8; 32], raw: &str) -> Option<FlashMessage> {
    let (payload, sig_b64) = raw.split_once('.')?;
    let sig = URL_SAFE_NO_PAD.decode(sig_b64).ok()?;
    let expected = hmac_sha256(key, payload.as_bytes());
    if !constant_time_eq(&sig, &expected) {
        return None;
    }
    let json = URL_SAFE_NO_PAD.decode(payload).ok()?;
    serde_json::from_slice(&json).ok()
}

pub fn set_flash(cx: &Cx, flash: FlashMessage) {
    let state: &AppState = context(cx);
    let Some(value) = encode_signed(&state.flash_key, &flash) else {
        return;
    };
    let cookie = Cookie::build((FLASH_COOKIE_NAME, value))
        .path("/")
        .http_only(true)
        .same_site(SameSite::Lax)
        .secure(state.config.auth.secure_cookies)
        .max_age(topcoat::cookie::time::Duration::seconds(300))
        .build();
    cookies(cx).add(cookie);
}

pub fn take_flash(cx: &Cx) -> Option<ResolvedFlash> {
    let state: &AppState = context(cx);
    let raw = cookies(cx).get(FLASH_COOKIE_NAME)?.value().to_string();

    // Always consume the flash cookie on read so refreshes or locale switches never replay it.
    let removal = Cookie::build((FLASH_COOKIE_NAME, ""))
        .path("/")
        .http_only(true)
        .same_site(SameSite::Lax)
        .secure(state.config.auth.secure_cookies)
        .build();
    cookies(cx).remove(removal);

    let flash = decode_signed(&state.flash_key, &raw)?;
    Some(ResolvedFlash {
        kind: flash.kind,
        message: flash.text.resolve(cx),
    })
}
