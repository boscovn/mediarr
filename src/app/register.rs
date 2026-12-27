use serde::Deserialize;
use topcoat::Result;
use topcoat::context::{Cx, context};
use topcoat::metadata::Metadata;
use topcoat::router::content::Form;
use topcoat::router::error::see_other;
use topcoat::router::response::Response;
use topcoat::router::{Body, StatusCode, header, href, page, route};
use topcoat::view::{View, view};

use crate::components::{alert_box, locale_switcher};
use crate::db::users;
use crate::i18n::t;
use crate::services::auth::{current_user, register_user, start_user_session};
use crate::services::flash::{FlashMessage, FlashText, set_flash, take_flash};
use crate::services::rate_limit::register_rate_limit_keys;
use crate::state::AppState;

#[derive(Deserialize)]
pub struct RegisterForm {
    pub email: String,
    pub username: String,
    pub password: String,
}

#[page(with(Metadata::new().title(t!(title_register))))]
pub async fn page(cx: &Cx) -> Result<impl View> {
    if current_user(cx).await?.is_some() {
        return Err(see_other(href!(crate::app::discover).resolve(cx)).into());
    }

    let state: &AppState = context(cx);
    let user_count = users::count_users(&state.db).await.unwrap_or(0);
    let allowed = state.config.auth.local_enabled
        && (user_count == 0 || state.config.auth.registration_enabled);
    let flash = take_flash(cx);
    let disabled_msg = t!(register_disabled).resolve(cx).into_owned();

    Ok(view! {
        <div
            class="flex min-h-screen items-center justify-center bg-zinc-950 px-4 py-12"
        >
            <div
                class="w-full max-w-sm space-y-6 rounded-2xl border border-zinc-800/90 bg-zinc-900/60 p-8"
            >
                <div class="flex justify-end">locale_switcher()</div>

                <div class="space-y-1.5 text-center">
                    <img
                        src="/favicon.ico"
                        alt="Mediarr"
                        class="mx-auto mb-3 h-10 w-10 rounded-xl"
                    >
                    <h1 class="text-xl font-semibold tracking-tight text-zinc-50">
                        if user_count == 0 {
                            (t!(register_title_admin))
                        } else {
                            (t!(register_title_user))
                        }
                    </h1>
                    <p class="text-sm text-zinc-400">
                        if user_count == 0 {
                            (t!(register_subtitle_admin))
                        } else {
                            (t!(register_subtitle_user))
                        }
                    </p>
                </div>

                if let Some(ref fl) = flash {
                    alert_box(kind: fl.kind.as_str(), message: &fl.message)
                }

                if !allowed {
                    alert_box(kind: "warning", message: &disabled_msg)
                } else {
                    <form method="POST" action=(href!(submit)) class="space-y-4">
                        <div>
                            <label
                                for="register-email"
                                class="block text-xs font-medium text-zinc-400"
                            >
                                (t!(register_email))
                            </label>
                            <input
                                id="register-email"
                                type="email"
                                name="email"
                                autocomplete="email"
                                required=(true)
                                class="mt-1.5 h-10 w-full rounded-lg border border-zinc-800 bg-zinc-950 px-3 text-sm text-zinc-100 outline-none transition focus:border-zinc-500"
                            >
                        </div>
                        <div>
                            <label
                                for="register-username"
                                class="block text-xs font-medium text-zinc-400"
                            >
                                (t!(register_username))
                            </label>
                            <input
                                id="register-username"
                                type="text"
                                name="username"
                                autocomplete="username"
                                required=(true)
                                class="mt-1.5 h-10 w-full rounded-lg border border-zinc-800 bg-zinc-950 px-3 text-sm text-zinc-100 outline-none transition focus:border-zinc-500"
                            >
                        </div>
                        <div>
                            <label
                                for="register-password"
                                class="block text-xs font-medium text-zinc-400"
                            >
                                (t!(register_password))
                            </label>
                            <input
                                id="register-password"
                                type="password"
                                name="password"
                                autocomplete="new-password"
                                minlength="8"
                                required=(true)
                                class="mt-1.5 h-10 w-full rounded-lg border border-zinc-800 bg-zinc-950 px-3 text-sm text-zinc-100 outline-none transition focus:border-zinc-500"
                            >
                        </div>
                        <button
                            type="submit"
                            class="h-10 w-full rounded-lg bg-zinc-100 px-4 text-sm font-medium text-zinc-950 transition hover:bg-white"
                        >
                            (t!(register_submit))
                        </button>
                    </form>
                }

                <p class="text-center text-xs text-zinc-400">
                    (t!(register_have_account))
                    " "
                    <a
                        href=(href!(crate::app::login::page))
                        class="font-medium text-zinc-100 hover:underline"
                    >
                        (t!(login_submit))
                    </a>
                </p>
            </div>
        </div>
    })
}

fn redirect_response(location: String) -> Result<Response> {
    Ok(Response::builder()
        .status(StatusCode::SEE_OTHER)
        .header(header::LOCATION, location)
        .body(Body::empty())?)
}

#[route(POST)]
pub async fn submit(cx: &Cx, Form(form): Form<RegisterForm>) -> Result<Response> {
    let state: &AppState = context(cx);
    let rate_keys = register_rate_limit_keys(cx);
    if let Some(retry_after) = state.auth_rate_limiter.check(&rate_keys) {
        return Ok(Response::builder()
            .status(StatusCode::TOO_MANY_REQUESTS)
            .header(header::RETRY_AFTER, retry_after.to_string())
            .body(Body::empty())?);
    }

    match register_user(state, &form.email, &form.username, &form.password, false).await {
        Ok(user) => {
            state.auth_rate_limiter.record_attempt(&rate_keys);
            start_user_session(cx, &user).await?;
            redirect_response(href!(crate::app::discover).resolve(cx))
        }
        Err(err) => {
            state.auth_rate_limiter.record_attempt(&rate_keys);
            set_flash(cx, FlashMessage::error(FlashText::from_auth_error(&err)));
            redirect_response(href!(page).resolve(cx))
        }
    }
}
