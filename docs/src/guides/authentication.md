# Authentication (Local & Authelia/LLDAP OIDC)

Mediarr supports local Argon2id accounts, external OpenID Connect (PKCE `S256`) with group-to-role mapping, or both simultaneously.

## Local Authentication

When `[auth].local_enabled = true`:
- The very first registered user automatically becomes an **Administrator**.
- Additional admins can be promoted via `[auth].admin_emails` or the `/admin/users` page.
- Set `registration_enabled = false` after creating your initial accounts if you want invite-only / admin-managed signups.

## External OIDC (Authelia + LLDAP)

```toml
[server]
base_url = "https://mediarr.example.com"

[auth]
local_enabled = false
secure_cookies = true

[auth.oidc]
enabled = true
display_name = "Authelia"
issuer_url = "https://auth.example.com"
# Optional: talk to Authelia's discovery/token/userinfo endpoints over a local UDS
# unix_socket = "/run/authelia/authelia.sock"
client_id = "mediarr"
client_secret = "YOUR_CLIENT_SECRET"
scopes = ["openid", "profile", "email", "groups"]
auto_redirect = true
auto_create_users = true
admin_groups = ["mediarr_admin", "lldap_admin"]
auto_approve_movie_groups = ["mediarr_auto_movies"]
auto_approve_tv_groups = ["mediarr_auto_tv"]
```

### Matching Authelia Client Configuration

```yaml
identity_providers:
  oidc:
    clients:
      - client_id: mediarr
        client_name: Mediarr
        client_secret: '$pbkdf2-sha512$...'
        public: false
        authorization_policy: two_factor
        require_pkce: true
        pkce_challenge_method: S256
        redirect_uris:
          - https://mediarr.example.com/auth/oidc/callback
        scopes:
          - openid
          - profile
          - email
          - groups
        token_endpoint_auth_method: client_secret_basic
```

Ensure `server.base_url` matches the exact public origin registered in `redirect_uris`.
