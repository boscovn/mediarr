use serde::Deserialize;
use topcoat::Result;
use topcoat::context::{Cx, context};
use topcoat::metadata::Metadata;
use topcoat::router::content::Form;
use topcoat::router::error::{SeeOther, see_other};
use topcoat::router::{href, page, route};
use topcoat::view::{View, class, view};

use crate::components::{alert_box, app_shell};
use crate::db::{requests as db_requests, users};
use crate::i18n::t;
use crate::services::auth::{register_user, require_admin};
use crate::services::flash::{FlashMessage, FlashText, set_flash, take_flash};
use crate::services::requests;
use crate::state::AppState;

#[derive(Deserialize)]
pub struct CreateUserForm {
    pub email: String,
    pub username: String,
    pub password: String,
}

#[derive(Deserialize)]
pub struct UpdateUserForm {
    pub user_id: i64,
    pub role: String,
    #[serde(default)]
    pub auto_approve_movies: Option<String>,
    #[serde(default)]
    pub auto_approve_tv: Option<String>,
}

#[derive(Deserialize)]
pub struct DeleteUserForm {
    pub user_id: i64,
}

#[page(with(Metadata::new().title(t!(title_admin_users))))]
pub async fn page(cx: &Cx) -> Result<impl View> {
    let admin = require_admin(cx).await?;
    let state: &AppState = context(cx);
    let flash = take_flash(cx);

    let user_list = users::list_users(&state.db)
        .await
        .map_err(topcoat::Error::from_anyhow)?;

    let email_ph = t!(register_email).resolve(cx).into_owned();
    let username_ph = t!(register_username).resolve(cx).into_owned();
    let password_ph = t!(register_password).resolve(cx).into_owned();

    Ok(view! {
        app_shell(
            user: &admin,
            active: "admin-users",
            <div class="space-y-6">
                <div>
                    <h1 class="text-2xl font-semibold tracking-tight text-zinc-50">
                        (t!(nav_users))
                    </h1>
                    <p class="mt-1 text-sm text-zinc-400">(t!(admin_users_subtitle))</p>
                </div>

                if let Some(ref fl) = flash {
                    alert_box(kind: fl.kind.as_str(), message: &fl.message)
                }

                <section
                    class="rounded-xl border border-zinc-800/80 bg-zinc-900/50 p-5"
                >
                    <h2 class="text-sm font-semibold text-zinc-100">
                        (t!(admin_users_create_heading))
                    </h2>
                    <form
                        method="POST"
                        action=(href!(create))
                        class="mt-3.5 grid grid-cols-1 gap-3 sm:grid-cols-4"
                    >
                        <div>
                            <label for="admin-create-email" class="sr-only">
                                (t!(register_email))
                            </label>
                            <input
                                id="admin-create-email"
                                type="email"
                                name="email"
                                autocomplete="email"
                                placeholder=(&email_ph)
                                required=(true)
                                class="h-9 w-full rounded-lg border border-zinc-800 bg-zinc-950 px-3 text-sm text-zinc-100 placeholder-zinc-500 outline-none focus:border-zinc-600"
                            >
                        </div>
                        <div>
                            <label for="admin-create-username" class="sr-only">
                                (t!(register_username))
                            </label>
                            <input
                                id="admin-create-username"
                                type="text"
                                name="username"
                                autocomplete="username"
                                placeholder=(&username_ph)
                                required=(true)
                                class="h-9 w-full rounded-lg border border-zinc-800 bg-zinc-950 px-3 text-sm text-zinc-100 placeholder-zinc-500 outline-none focus:border-zinc-600"
                            >
                        </div>
                        <div>
                            <label for="admin-create-password" class="sr-only">
                                (t!(register_password))
                            </label>
                            <input
                                id="admin-create-password"
                                type="password"
                                name="password"
                                autocomplete="new-password"
                                minlength="8"
                                placeholder=(&password_ph)
                                required=(true)
                                class="h-9 w-full rounded-lg border border-zinc-800 bg-zinc-950 px-3 text-sm text-zinc-100 placeholder-zinc-500 outline-none focus:border-zinc-600"
                            >
                        </div>
                        <button
                            type="submit"
                            class="h-9 rounded-lg bg-zinc-100 px-4 text-sm font-medium text-zinc-950 transition hover:bg-white"
                        >
                            (t!(admin_users_add))
                        </button>
                    </form>
                </section>

                <section class="rounded-xl border border-zinc-800/80 bg-zinc-900/40">
                    <div
                        class="hidden border-b border-zinc-800 px-5 py-3 text-[11px] font-medium uppercase tracking-wider text-zinc-500 lg:grid lg:grid-cols-[minmax(0,1fr)_28rem_5rem] lg:items-center lg:gap-6"
                    >
                        <div>(t!(admin_users_col_user))</div>
                        <div>(t!(admin_users_col_permissions))</div>
                        <div class="text-right">(t!(admin_users_col_actions))</div>
                    </div>
                    <div class="divide-y divide-zinc-800/60">
                        for u in &user_list {
                            <div
                                class="grid grid-cols-[minmax(0,1fr)_auto] items-start gap-x-3 gap-y-3 p-4 text-sm transition hover:bg-zinc-900/70 sm:px-5 lg:grid-cols-[minmax(0,1fr)_28rem_5rem] lg:items-center lg:gap-6"
                            >
                                <div class="order-1 min-w-0">
                                    <div class="flex flex-wrap items-center gap-2">
                                        <span class="truncate font-medium text-zinc-100">
                                            (&u.username)
                                        </span>
                                        if u.is_oidc_linked() {
                                            <span
                                                class="rounded bg-zinc-800 px-1.5 py-0.5 font-mono text-[10px] font-medium uppercase text-zinc-300"
                                            >
                                                "OIDC"
                                            </span>
                                        }
                                    </div>
                                    <div class="truncate text-xs text-zinc-500">
                                        (&u.email)
                                    </div>
                                </div>

                                <div
                                    class="order-2 shrink-0 justify-self-end text-right lg:order-3"
                                >
                                    if u.id != admin.id {
                                        <form method="POST" action=(href!(delete))>
                                            <input type="hidden" name="user_id" value=(u.id)>
                                            <button
                                                type="submit"
                                                class="rounded-md border border-rose-500/25 bg-rose-500/10 px-2.5 py-1 text-xs font-medium text-rose-300 transition hover:bg-rose-500/20"
                                            >
                                                (t!(requests_delete))
                                            </button>
                                        </form>
                                    } else {
                                        <span class="font-mono text-xs text-zinc-500">
                                            (t!(admin_users_you))
                                        </span>
                                    }
                                </div>

                                <div class="col-span-2 order-3 lg:col-span-1 lg:order-2">
                                    let is_self = u.id == admin.id;
                                    <form
                                        method="POST"
                                        action=(href!(update))
                                        class="flex flex-wrap items-center gap-x-4 gap-y-2.5"
                                    >
                                        <input type="hidden" name="user_id" value=(u.id)>
                                        if is_self {
                                            <input type="hidden" name="role" value=(&u.role)>
                                        }
                                        <select
                                            name="role"
                                            disabled=(is_self)
                                            class=(class!(
                                                "h-8 rounded-md border border-zinc-800 bg-zinc-950 px-2.5 text-xs outline-none focus:border-zinc-600",
                                                "cursor-not-allowed text-zinc-500 opacity-60" if is_self else "text-zinc-100",
                                            ))
                                        >
                                            <option value="user" selected=(u.role == "user")>
                                                (t!(admin_users_role_user))
                                            </option>
                                            <option value="admin" selected=(u.role == "admin")>
                                                (t!(role_admin))
                                            </option>
                                        </select>

                                        <label
                                            class="flex cursor-pointer items-center gap-1.5 text-xs text-zinc-300"
                                        >
                                            <input
                                                type="checkbox"
                                                name="auto_approve_movies"
                                                value="1"
                                                checked=(u.auto_approve_movies)
                                                class="accent-zinc-100"
                                            >
                                            (t!(admin_users_auto_movies))
                                        </label>

                                        <label
                                            class="flex cursor-pointer items-center gap-1.5 text-xs text-zinc-300"
                                        >
                                            <input
                                                type="checkbox"
                                                name="auto_approve_tv"
                                                value="1"
                                                checked=(u.auto_approve_tv)
                                                class="accent-zinc-100"
                                            >
                                            (t!(admin_users_auto_tv))
                                        </label>

                                        <button
                                            type="submit"
                                            class="rounded-md border border-zinc-800 bg-zinc-900 px-3 py-1 text-xs font-medium text-zinc-200 transition hover:border-zinc-700 hover:bg-zinc-800 hover:text-white"
                                        >
                                            (t!(admin_users_save))
                                        </button>
                                    </form>
                                </div>
                            </div>
                        }
                    </div>
                </section>
            </div>
        )
    })
}

#[route(POST "./create")]
pub async fn create(cx: &Cx, Form(form): Form<CreateUserForm>) -> Result<SeeOther> {
    let _admin = require_admin(cx).await?;
    let state: &AppState = context(cx);
    let base = href!(page).resolve(cx);

    match register_user(state, &form.email, &form.username, &form.password, true).await {
        Ok(u) => {
            set_flash(
                cx,
                FlashMessage::success(FlashText::AdminUserCreated {
                    username: u.username,
                }),
            );
            Ok(see_other(base))
        }
        Err(err) => {
            set_flash(cx, FlashMessage::error(FlashText::from_auth_error(&err)));
            Ok(see_other(base))
        }
    }
}

#[route(POST "./update")]
pub async fn update(cx: &Cx, Form(form): Form<UpdateUserForm>) -> Result<SeeOther> {
    let admin = require_admin(cx).await?;
    let state: &AppState = context(cx);
    let base = href!(page).resolve(cx);

    let role = if form.user_id == admin.id {
        admin.role.as_str()
    } else if form.role == "admin" {
        "admin"
    } else {
        "user"
    };
    let auto_movies = form.auto_approve_movies.is_some();
    let auto_tv = form.auto_approve_tv.is_some();

    users::update_permissions(&state.db, form.user_id, role, auto_movies, auto_tv)
        .await
        .map_err(topcoat::Error::from_anyhow)?;
    set_flash(cx, FlashMessage::success(FlashText::AdminUserUpdated));
    Ok(see_other(base))
}

#[route(POST "./delete")]
pub async fn delete(cx: &Cx, Form(form): Form<DeleteUserForm>) -> Result<SeeOther> {
    let admin = require_admin(cx).await?;
    let state: &AppState = context(cx);
    let base = href!(page).resolve(cx);

    if form.user_id == admin.id {
        set_flash(cx, FlashMessage::error(FlashText::AdminCannotDeleteSelf));
        return Ok(see_other(base));
    }

    let affected_tv_shows = db_requests::list_tv_show_ids_for_user(&state.db, form.user_id)
        .await
        .unwrap_or_default();

    users::delete_user(&state.db, form.user_id)
        .await
        .map_err(topcoat::Error::from_anyhow)?;

    for tv_show_id in affected_tv_shows {
        let _ = requests::reconcile_tv_monitoring(&state.db, tv_show_id).await;
    }

    set_flash(cx, FlashMessage::success(FlashText::AdminUserDeleted));
    Ok(see_other(base))
}
