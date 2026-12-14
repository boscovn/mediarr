use serde::Deserialize;
use topcoat::Result;
use topcoat::context::{Cx, context};
use topcoat::metadata::Metadata;
use topcoat::router::content::Form;
use topcoat::router::error::{SeeOther, see_other};
use topcoat::router::{href, page, query_params, route};
use topcoat::view::{View, view};

use crate::components::{alert_box, locale_switcher};
use crate::db::users;
use crate::i18n::t;
use crate::services::auth::{authenticate, current_user, start_user_session};
use crate::state::AppState;

#[query_params]
struct LoginQuery {
    error: Option<String>,
    logged_out: Option<String>,
}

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
    let q = query_params::<LoginQuery>(cx).ok();
    let error = q.and_then(|q| q.error.clone());
    let logged_out = q.and_then(|q| q.logged_out.clone()).is_some();

    let oidc_enabled = state.config.auth.oidc.enabled;
    let oidc_name = state.config.auth.oidc.display_name.clone();
    let local_enabled = state.config.auth.local_enabled;

    if oidc_enabled && state.config.auth.oidc.auto_redirect && error.is_none() && !logged_out {
        return Err(see_other(href!(crate::app::auth::oidc::login).resolve(cx)).into());
    }

    let user_count = users::count_users(&state.db).await.unwrap_or(0);
    let show_register = local_enabled && (user_count == 0 || state.config.auth.registration_enabled);
    let signed_out_msg = t!(login_signed_out).resolve(cx).into_owned();
    let first_time_msg = t!(login_first_time).resolve(cx).into_owned();
    let continue_oidc = t!(login_continue_with, provider: oidc_name.as_str()).resolve(cx).into_owned();

    Ok(view! {
        <div class="flex min-h-screen items-center justify-center bg-zinc-950 px-4 py-12">
            <div class="w-full max-w-sm space-y-6 rounded-2xl border border-zinc-800/90 bg-zinc-900/60 p-8">
                <div class="flex justify-end">
                    locale_switcher()
                </div>

                <div class="space-y-1.5 text-center">
                    <div class="mx-auto mb-3 flex h-9 w-9 items-center justify-center rounded-lg bg-zinc-100 text-sm font-semibold text-zinc-950">
                        "M"
                    </div>
                    <h1 class="text-xl font-semibold tracking-tight text-zinc-50">"Mediarr"</h1>
                    <p class="text-sm text-zinc-400">(t!(login_subtitle))</p>
                </div>

                if logged_out {
                    alert_box(kind: "info", message: &signed_out_msg)
                }

                if local_enabled && user_count == 0 && !oidc_enabled {
                    alert_box(
                        kind: "info",
                        message: &first_time_msg,
                    )
                }

                if let Some(err) = error {
                    alert_box(kind: "error", message: &err)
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
                        <span class="mx-3 shrink text-xs text-zinc-500">(t!(login_or))</span>
                        <div class="flex-grow border-t border-zinc-800"></div>
                    </div>
                }

                if local_enabled {
                    <form method="POST" action=(href!(submit)) class="space-y-4">
                        <div>
                            <label class="block text-xs font-medium text-zinc-400">
                                (t!(login_identifier))
                            </label>
                            <input
                                type="text"
                                name="identifier"
                                required=(true)
                                autofocus=(!oidc_enabled)
                                class="mt-1.5 h-10 w-full rounded-lg border border-zinc-800 bg-zinc-950 px-3 text-sm text-zinc-100 outline-none transition focus:border-zinc-500"
                            >
                        </div>
                        <div>
                            <label class="block text-xs font-medium text-zinc-400">
                                (t!(login_password))
                            </label>
                            <input
                                type="password"
                                name="password"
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
                        (t!(login_need_account)) " "
                        <a href=(href!(crate::app::register::page)) class="font-medium text-zinc-100 hover:underline">
                            if user_count == 0 { (t!(login_create_admin)) } else { (t!(login_register)) }
                        </a>
                    </p>
                }
            </div>
        </div>
    })
}

#[route(POST)]
pub async fn submit(cx: &Cx, Form(form): Form<LoginForm>) -> Result<SeeOther> {
    let state: &AppState = context(cx);
    if !state.config.auth.local_enabled {
        let msg = t!(login_local_disabled).resolve(cx).into_owned();
        let url = format!(
            "{}?error={}",
            href!(page).resolve(cx),
            urlencoding::encode(&msg)
        );
        return Ok(see_other(url));
    }

    match authenticate(state, &form.identifier, &form.password)
        .await
        .map_err(topcoat::Error::from_anyhow)?
    {
        Some(user) => {
            start_user_session(cx, &user).await?;
            Ok(see_other(href!(crate::app::discover).resolve(cx)))
        }
        None => {
            let msg = t!(login_invalid_credentials).resolve(cx);
            let url = format!(
                "{}?error={}",
                href!(page).resolve(cx),
                urlencoding::encode(&msg)
            );
            Ok(see_other(url))
        }
    }
}
