use serde::Deserialize;
use topcoat::Result;
use topcoat::context::{Cx, context};
use topcoat::metadata::Metadata;
use topcoat::router::content::Form;
use topcoat::router::error::{SeeOther, see_other};
use topcoat::router::{href, page, query_params, route};
use topcoat::view::{View, view};

use crate::components::{alert_box, app_shell};
use crate::db::{requests as db_requests, users};
use crate::i18n::t;
use crate::services::auth::{register_user, require_admin};
use crate::services::requests;
use crate::state::AppState;

#[query_params]
struct UsersQuery {
    msg: Option<String>,
    err: Option<String>,
}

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

    let q = query_params::<UsersQuery>(cx).ok();
    let msg = q.and_then(|q| q.msg.clone());
    let err_msg = q.and_then(|q| q.err.clone());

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
                    <h1 class="text-2xl font-semibold tracking-tight text-zinc-50">(t!(nav_users))</h1>
                    <p class="mt-1 text-sm text-zinc-400">
                        (t!(admin_users_subtitle))
                    </p>
                </div>

                if let Some(m) = msg {
                    alert_box(kind: "success", message: &m)
                }
                if let Some(e) = err_msg {
                    alert_box(kind: "error", message: &e)
                }

                <section class="rounded-xl border border-zinc-800/80 bg-zinc-900/50 p-5">
                    <h2 class="text-sm font-semibold text-zinc-100">(t!(admin_users_create_heading))</h2>
                    <form method="POST" action=(href!(create)) class="mt-3.5 grid grid-cols-1 gap-3 sm:grid-cols-4">
                        <input
                            type="email"
                            name="email"
                            placeholder=(&email_ph)
                            required=(true)
                            class="h-9 rounded-lg border border-zinc-800 bg-zinc-950 px-3 text-sm text-zinc-100 placeholder-zinc-500 outline-none focus:border-zinc-600"
                        >
                        <input
                            type="text"
                            name="username"
                            placeholder=(&username_ph)
                            required=(true)
                            class="h-9 rounded-lg border border-zinc-800 bg-zinc-950 px-3 text-sm text-zinc-100 placeholder-zinc-500 outline-none focus:border-zinc-600"
                        >
                        <input
                            type="password"
                            name="password"
                            placeholder=(&password_ph)
                            required=(true)
                            class="h-9 rounded-lg border border-zinc-800 bg-zinc-950 px-3 text-sm text-zinc-100 placeholder-zinc-500 outline-none focus:border-zinc-600"
                        >
                        <button
                            type="submit"
                            class="h-9 rounded-lg bg-zinc-100 px-4 text-sm font-medium text-zinc-950 transition hover:bg-white"
                        >
                            (t!(admin_users_add))
                        </button>
                    </form>
                </section>

                <section class="overflow-x-auto rounded-xl border border-zinc-800/80 bg-zinc-900/40">
                    <table class="w-full text-left text-sm">
                        <thead class="border-b border-zinc-800 text-[11px] font-medium uppercase tracking-wider text-zinc-500">
                            <tr>
                                <th class="px-5 py-3">(t!(admin_users_col_user))</th>
                                <th class="px-5 py-3">(t!(admin_users_col_permissions))</th>
                                <th class="px-5 py-3 text-right">(t!(admin_users_col_actions))</th>
                            </tr>
                        </thead>
                        <tbody class="divide-y divide-zinc-800/60">
                            for u in &user_list {
                                <tr class="transition hover:bg-zinc-900/70">
                                    <td class="px-5 py-3.5">
                                        <div class="flex items-center gap-2">
                                            <span class="font-medium text-zinc-100">(&u.username)</span>
                                            if u.is_oidc_linked() {
                                                <span class="rounded bg-zinc-800 px-1.5 py-0.5 font-mono text-[10px] font-medium uppercase text-zinc-300">
                                                    "OIDC"
                                                </span>
                                            }
                                        </div>
                                        <div class="text-xs text-zinc-500">(&u.email)</div>
                                    </td>
                                    <td class="px-5 py-3.5">
                                        <form method="POST" action=(href!(update)) class="flex flex-wrap items-center gap-4">
                                            <input type="hidden" name="user_id" value=(u.id)>
                                            <select
                                                name="role"
                                                class="h-8 rounded-md border border-zinc-800 bg-zinc-950 px-2.5 text-xs text-zinc-100 outline-none focus:border-zinc-600"
                                            >
                                                <option value="user" selected=(u.role == "user")>(t!(admin_users_role_user))</option>
                                                <option value="admin" selected=(u.role == "admin")>(t!(role_admin))</option>
                                            </select>

                                            <label class="flex cursor-pointer items-center gap-1.5 text-xs text-zinc-300">
                                                <input
                                                    type="checkbox"
                                                    name="auto_approve_movies"
                                                    value="1"
                                                    checked=(u.auto_approve_movies)
                                                    class="accent-zinc-100"
                                                >
                                                (t!(admin_users_auto_movies))
                                            </label>

                                            <label class="flex cursor-pointer items-center gap-1.5 text-xs text-zinc-300">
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
                                    </td>
                                    <td class="px-5 py-3.5 text-right">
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
                                            <span class="font-mono text-xs text-zinc-500">(t!(admin_users_you))</span>
                                        }
                                    </td>
                                </tr>
                            }
                        </tbody>
                    </table>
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
            let msg = t!(admin_users_created, username: u.username.as_str()).resolve(cx).into_owned();
            Ok(see_other(format!("{base}?msg={}", urlencoding::encode(&msg))))
        }
        Err(err) => Ok(see_other(format!(
            "{base}?err={}",
            urlencoding::encode(&err.to_string())
        ))),
    }
}

#[route(POST "./update")]
pub async fn update(cx: &Cx, Form(form): Form<UpdateUserForm>) -> Result<SeeOther> {
    let _admin = require_admin(cx).await?;
    let state: &AppState = context(cx);
    let base = href!(page).resolve(cx);

    let role = if form.role == "admin" { "admin" } else { "user" };
    let auto_movies = form.auto_approve_movies.is_some();
    let auto_tv = form.auto_approve_tv.is_some();

    users::update_permissions(&state.db, form.user_id, role, auto_movies, auto_tv)
        .await
        .map_err(topcoat::Error::from_anyhow)?;
    let msg = t!(admin_users_updated).resolve(cx).into_owned();
    Ok(see_other(format!("{base}?msg={}", urlencoding::encode(&msg))))
}

#[route(POST "./delete")]
pub async fn delete(cx: &Cx, Form(form): Form<DeleteUserForm>) -> Result<SeeOther> {
    let admin = require_admin(cx).await?;
    let state: &AppState = context(cx);
    let base = href!(page).resolve(cx);

    if form.user_id == admin.id {
        let msg = t!(admin_users_cannot_delete_self).resolve(cx).into_owned();
        return Ok(see_other(format!("{base}?err={}", urlencoding::encode(&msg))));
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

    let msg = t!(admin_users_deleted).resolve(cx).into_owned();
    Ok(see_other(format!("{base}?msg={}", urlencoding::encode(&msg))))
}
