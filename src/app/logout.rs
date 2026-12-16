use topcoat::Result;
use topcoat::context::{Cx, context};
use topcoat::router::error::{SeeOther, see_other};
use topcoat::router::{href, route};

use crate::services::auth::stop_user_session;
use crate::services::flash::{FlashMessage, FlashText, set_flash};
use crate::state::AppState;

#[route(POST)]
pub async fn logout(cx: &Cx) -> Result<SeeOther> {
    let state: &AppState = context(cx);
    stop_user_session(cx).await?;

    if !state.config.auth.local_enabled
        && let Some(end_session) = state.oidc.end_session_url().await
    {
        return Ok(see_other(end_session));
    }

    set_flash(cx, FlashMessage::info(FlashText::LoginSignedOut));
    Ok(see_other(href!(crate::app::login::page).resolve(cx)))
}
