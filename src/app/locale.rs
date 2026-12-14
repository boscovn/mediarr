use serde::Deserialize;
use topcoat::Result;
use topcoat::context::{Cx, context};
use topcoat::router::content::Form;
use topcoat::router::error::{SeeOther, see_other};
use topcoat::router::route;

use crate::db::users;
use crate::i18n::{parse_supported_locale, sanitize_redirect_target, write_locale_cookie};
use crate::services::auth::current_user;
use crate::state::AppState;

#[derive(Deserialize)]
pub struct SwitchLocaleForm {
    pub locale: String,
    #[serde(default)]
    pub redirect: Option<String>,
}

#[route(POST)]
pub async fn switch(cx: &Cx, Form(form): Form<SwitchLocaleForm>) -> Result<SeeOther> {
    let state: &AppState = context(cx);
    if let Some(matched) = parse_supported_locale(&form.locale) {
        let code = matched.id().to_string();
        write_locale_cookie(cx, &code, state.config.auth.secure_cookies);

        if let Ok(Some(user)) = current_user(cx).await.map(|u| u.as_ref()) {
            let _ = users::update_ui_locale(&state.db, user.id, Some(&code)).await;
        }
    }

    let target = sanitize_redirect_target(form.redirect.as_deref());
    Ok(see_other(target))
}
