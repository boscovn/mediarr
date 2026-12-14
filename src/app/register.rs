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
use crate::services::auth::{current_user, register_user, start_user_session};
use crate::state::AppState;

#[query_params]
struct RegisterQuery {
    error: Option<String>,
}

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
    let error = query_params::<RegisterQuery>(cx)
        .ok()
        .and_then(|q| q.error.clone());
    let disabled_msg = t!(register_disabled).resolve(cx).into_owned();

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
                    <h1 class="text-xl font-semibold tracking-tight text-zinc-50">
                        if user_count == 0 { (t!(register_title_admin)) } else { (t!(register_title_user)) }
                    </h1>
                    <p class="text-sm text-zinc-400">
                        if user_count == 0 {
                            (t!(register_subtitle_admin))
                        } else {
                            (t!(register_subtitle_user))
                        }
                    </p>
                </div>

                if let Some(err) = error {
                    alert_box(kind: "error", message: &err)
                }

                if !allowed {
                    alert_box(
                        kind: "warning",
                        message: &disabled_msg,
                    )
                } else {
                    <form method="POST" action=(href!(submit)) class="space-y-4">
                        <div>
                            <label class="block text-xs font-medium text-zinc-400">
                                (t!(register_email))
                            </label>
                            <input
                                type="email"
                                name="email"
                                required=(true)
                                class="mt-1.5 h-10 w-full rounded-lg border border-zinc-800 bg-zinc-950 px-3 text-sm text-zinc-100 outline-none transition focus:border-zinc-500"
                            >
                        </div>
                        <div>
                            <label class="block text-xs font-medium text-zinc-400">
                                (t!(register_username))
                            </label>
                            <input
                                type="text"
                                name="username"
                                required=(true)
                                class="mt-1.5 h-10 w-full rounded-lg border border-zinc-800 bg-zinc-950 px-3 text-sm text-zinc-100 outline-none transition focus:border-zinc-500"
                            >
                        </div>
                        <div>
                            <label class="block text-xs font-medium text-zinc-400">
                                (t!(register_password))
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
                            (t!(register_submit))
                        </button>
                    </form>
                }

                <p class="text-center text-xs text-zinc-400">
                    (t!(register_have_account)) " "
                    <a href=(href!(crate::app::login::page)) class="font-medium text-zinc-100 hover:underline">
                        (t!(login_submit))
                    </a>
                </p>
            </div>
        </div>
    })
}

#[route(POST)]
pub async fn submit(cx: &Cx, Form(form): Form<RegisterForm>) -> Result<SeeOther> {
    let state: &AppState = context(cx);
    match register_user(state, &form.email, &form.username, &form.password, false).await {
        Ok(user) => {
            start_user_session(cx, &user).await?;
            Ok(see_other(href!(crate::app::discover).resolve(cx)))
        }
        Err(err) => {
            let url = format!(
                "{}?error={}",
                href!(page).resolve(cx),
                urlencoding::encode(&err.to_string())
            );
            Ok(see_other(url))
        }
    }
}
