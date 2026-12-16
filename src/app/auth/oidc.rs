use topcoat::Result;
use topcoat::context::{Cx, context};
use topcoat::router::error::{SeeOther, see_other};
use topcoat::router::{href, query_params, route};

use crate::services::auth::start_user_session;
use crate::services::flash::{FlashMessage, FlashText, set_flash};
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
        set_flash(cx, FlashMessage::error(FlashText::OidcDisabled));
        return Ok(see_other(href!(crate::app::login::page).resolve(cx)));
    }

    match state
        .oidc
        .begin_login(&state.db, &state.config.server.base_url)
        .await
    {
        Ok(auth_url) => Ok(see_other(auth_url)),
        Err(err) => {
            set_flash(
                cx,
                FlashMessage::error(FlashText::OidcLoginError {
                    detail: err.to_string(),
                }),
            );
            Ok(see_other(href!(crate::app::login::page).resolve(cx)))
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
            set_flash(cx, FlashMessage::error(FlashText::OidcInvalidCallback));
            return Ok(see_other(login_base));
        }
    };

    if let Some(ref provider_err) = q.error {
        let desc = q
            .error_description
            .as_deref()
            .filter(|s| !s.is_empty())
            .unwrap_or(provider_err.as_str());
        set_flash(
            cx,
            FlashMessage::error(FlashText::OidcDenied {
                detail: desc.to_string(),
            }),
        );
        return Ok(see_other(login_base));
    }

    let (Some(code), Some(oidc_state)) = (q.code.as_deref(), q.state.as_deref()) else {
        set_flash(cx, FlashMessage::error(FlashText::OidcMissingCode));
        return Ok(see_other(login_base));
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
        Err(err) => {
            set_flash(
                cx,
                FlashMessage::error(FlashText::OidcFailed {
                    detail: err.to_string(),
                }),
            );
            Ok(see_other(login_base))
        }
    }
}
