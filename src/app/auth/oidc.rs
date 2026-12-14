use topcoat::Result;
use topcoat::context::{Cx, context};
use topcoat::router::error::{SeeOther, see_other};
use topcoat::router::{href, query_params, route};

use crate::services::auth::start_user_session;
use crate::state::AppState;

#[query_params]
struct OidcCallbackQuery {
    code: Option<String>,
    state: Option<String>,
    error: Option<String>,
    error_description: Option<String>,
}

#[route(GET "./login")]
pub async fn login(cx: &Cx) -> Result<SeeOther> {
    let state: &AppState = context(cx);
    if !state.oidc.is_enabled() {
        let url = format!(
            "{}?error={}",
            href!(crate::app::login::page).resolve(cx),
            urlencoding::encode("OIDC authentication is not enabled in config.toml")
        );
        return Ok(see_other(url));
    }

    match state
        .oidc
        .begin_login(&state.db, &state.config.server.base_url)
        .await
    {
        Ok(auth_url) => Ok(see_other(auth_url)),
        Err(err) => {
            let url = format!(
                "{}?error={}",
                href!(crate::app::login::page).resolve(cx),
                urlencoding::encode(&format!("OIDC login error: {err}"))
            );
            Ok(see_other(url))
        }
    }
}

#[route(GET "./callback")]
pub async fn callback(cx: &Cx) -> Result<SeeOther> {
    let state: &AppState = context(cx);
    let login_base = href!(crate::app::login::page).resolve(cx);

    let q = match query_params::<OidcCallbackQuery>(cx) {
        Ok(q) => q,
        Err(_) => {
            return Ok(see_other(format!(
                "{login_base}?error={}",
                urlencoding::encode("Invalid OIDC callback parameters")
            )));
        }
    };

    if let Some(ref provider_err) = q.error {
        let desc = q
            .error_description
            .as_deref()
            .filter(|s| !s.is_empty())
            .unwrap_or(provider_err.as_str());
        return Ok(see_other(format!(
            "{login_base}?error={}",
            urlencoding::encode(&format!("Sign-in cancelled or denied: {desc}"))
        )));
    }

    let (Some(code), Some(oidc_state)) = (q.code.as_deref(), q.state.as_deref()) else {
        return Ok(see_other(format!(
            "{login_base}?error={}",
            urlencoding::encode("Missing authorization code or state from OIDC provider")
        )));
    };

    match state
        .oidc
        .finish_login(&state.db, &state.config, code, oidc_state)
        .await
    {
        Ok(user) => {
            start_user_session(cx, &user).await?;
            Ok(see_other(href!(crate::app::discover).resolve(cx)))
        }
        Err(err) => Ok(see_other(format!(
            "{login_base}?error={}",
            urlencoding::encode(&format!("OIDC sign-in failed: {err}"))
        ))),
    }
}
