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
use crate::services::auth::{authenticate, current_user, start_user_session};
use crate::services::flash::{FlashMessage, FlashText, set_flash, take_flash};
use crate::services::rate_limit::login_rate_limit_keys;
use crate::state::AppState;

#[derive(Deserialize)]
pub struct LoginForm {
    pub identifier: String,
    pub password: String,
}

#[page(with(Metadata::new().title(t!(title_login))))]
pub async fn page(cx: &Cx) -> Result<impl View> {
    if current_user(cx).await?.is_some() {
        return Err(see_other(href!(crate::app::discover).resolve(cx)).into());
    }

    let state: &AppState = context(cx);
    let flash = take_flash(cx);

    let oidc_enabled = state.config.auth.oidc.enabled;
    let oidc_name = state.config.auth.oidc.display_name.clone();
    let local_enabled = state.config.auth.local_enabled;

    if oidc_enabled && state.config.auth.oidc.auto_redirect && flash.is_none() {
        return Err(see_other(href!(crate::app::auth::oidc::login).resolve(cx)).into());
    }

    let user_count = users::count_users(&state.db).await.unwrap_or(0);
    let show_register =
        local_enabled && (user_count == 0 || state.config.auth.registration_enabled);
    let first_time_msg = t!(login_first_time).resolve(cx).into_owned();
    let continue_oidc = t!(login_continue_with, provider: oidc_name.as_str())
        .resolve(cx)
        .into_owned();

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
                        "Mediarr"
                    </h1>
                    <p class="text-sm text-zinc-400">(t!(login_subtitle))</p>
                </div>

                if let Some(ref fl) = flash {
                    alert_box(kind: fl.kind.as_str(), message: &fl.message)
                }

                if local_enabled && user_count == 0 && !oidc_enabled {
                    alert_box(kind: "info", message: &first_time_msg)
                }

                if oidc_enabled {
                    <a
                        href=(href!(crate::app::auth::oidc::login))
                        class="flex w-full items-center justify-center gap-2 rounded-lg bg-zinc-100 px-4 py-2.5 text-sm font-medium text-zinc-950 transition hover:bg-white"
                    >
                        (&continue_oidc)
                    </a>
                }

                if oidc_enabled && local_enabled {
                    <div class="relative flex items-center py-1">
                        <div class="flex-grow border-t border-zinc-800"></div>
                        <span class="mx-3 shrink text-xs text-zinc-500">
                            (t!(login_or))
                        </span>
                        <div class="flex-grow border-t border-zinc-800"></div>
                    </div>
                }

                if local_enabled {
                    <form method="POST" action=(href!(submit)) class="space-y-4">
                        <div>
                            <label
                                for="login-identifier"
                                class="block text-xs font-medium text-zinc-400"
                            >
                                (t!(login_identifier))
                            </label>
                            <input
                                id="login-identifier"
                                type="text"
                                name="identifier"
                                autocomplete="username"
                                required=(true)
                                autofocus=(!oidc_enabled)
                                class="mt-1.5 h-10 w-full rounded-lg border border-zinc-800 bg-zinc-950 px-3 text-sm text-zinc-100 outline-none transition focus:border-zinc-500"
                            >
                        </div>
                        <div>
                            <label
                                for="login-password"
                                class="block text-xs font-medium text-zinc-400"
                            >
                                (t!(login_password))
                            </label>
                            <input
                                id="login-password"
                                type="password"
                                name="password"
                                autocomplete="current-password"
                                required=(true)
                                class="mt-1.5 h-10 w-full rounded-lg border border-zinc-800 bg-zinc-950 px-3 text-sm text-zinc-100 outline-none transition focus:border-zinc-500"
                            >
                        </div>
                        <button
                            type="submit"
                            class="h-10 w-full rounded-lg bg-zinc-100 px-4 text-sm font-medium text-zinc-950 transition hover:bg-white"
                        >
                            (t!(login_submit))
                        </button>
                    </form>
                }

                if show_register {
                    <p class="text-center text-xs text-zinc-400">
                        (t!(login_need_account))
                        " "
                        <a
                            href=(href!(crate::app::register::page))
                            class="font-medium text-zinc-100 hover:underline"
                        >
                            if user_count == 0 {
                                (t!(login_create_admin))
                            } else {
                                (t!(login_register))
                            }
                        </a>
                    </p>
                }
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
pub async fn submit(cx: &Cx, Form(form): Form<LoginForm>) -> Result<Response> {
    let state: &AppState = context(cx);
    if !state.config.auth.local_enabled {
        set_flash(cx, FlashMessage::error(FlashText::LoginLocalDisabled));
        return redirect_response(href!(page).resolve(cx));
    }

    let (rate_keys, acct_key) = login_rate_limit_keys(cx, &form.identifier);
    if let Some(retry_after) = state.auth_rate_limiter.check(&rate_keys) {
        return Ok(Response::builder()
            .status(StatusCode::TOO_MANY_REQUESTS)
            .header(header::RETRY_AFTER, retry_after.to_string())
            .body(Body::empty())?);
    }

    match authenticate(state, &form.identifier, &form.password)
        .await
        .map_err(topcoat::Error::from_anyhow)?
    {
        Some(user) => {
            if let Some(ref key) = acct_key {
                state.auth_rate_limiter.clear(key);
            }
            start_user_session(cx, &user).await?;
            redirect_response(href!(crate::app::discover).resolve(cx))
        }
        None => {
            state.auth_rate_limiter.record_attempt(&rate_keys);
            set_flash(cx, FlashMessage::error(FlashText::LoginInvalidCredentials));
            redirect_response(href!(page).resolve(cx))
        }
    }
}
