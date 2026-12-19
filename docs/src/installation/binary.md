# Linux Binary & Systemd

Pre-built static Linux (`musl`) tarballs (`x86_64-unknown-linux-musl` and `aarch64-unknown-linux-musl`) are published on the [GitHub Releases](https://github.com/boscovn/mediarr/releases) page and run on any Linux distribution regardless of glibc version. Each tarball includes the `mediarr` binary, its hashed `assets/` directory, `config.example.toml`, and `contrib/` service/proxy templates.

## Installing from a Release Tarball

```bash
VERSION="v0.1.4-rc.1"
ARCH="x86_64-unknown-linux-musl" # or aarch64-unknown-linux-musl

curl -fsSLO "https://github.com/boscovn/mediarr/releases/download/${VERSION}/mediarr-${VERSION}-${ARCH}.tar.gz"
curl -fsSLO "https://github.com/boscovn/mediarr/releases/download/${VERSION}/SHA256SUMS.txt"
sha256sum --ignore-missing -c SHA256SUMS.txt

tar -xzf "mediarr-${VERSION}-${ARCH}.tar.gz"
cd "mediarr-${VERSION}-${ARCH}"

sudo install -Dm755 mediarr /usr/local/bin/mediarr
sudo mkdir -p /usr/local/share/mediarr/assets
sudo cp -r assets/. /usr/local/share/mediarr/assets/
sudo install -Dm640 config.example.toml /etc/mediarr/config.toml
sudo install -Dm644 contrib/mediarr.service /etc/systemd/system/mediarr.service
```

Mediarr automatically discovers bundled assets from:
1. `--assets-dir <DIR>` / `MEDIARR_ASSETS_DIR`
2. `<binary-dir>/assets`
3. `<binary-dir>/../share/mediarr/assets` (matches `/usr/local/bin/mediarr` + `/usr/local/share/mediarr/assets`)

## Creating the Service User & Starting Systemd

For system deployments, Mediarr defaults to `/etc/mediarr/config.toml` (or `/etc/mediarr/config`) for configuration and `/var/lib/mediarr/` for app data (SQLite DB and caches). Regular interactive user sessions follow the XDG Base Directory Specification (`$XDG_CONFIG_HOME/mediarr/config.toml` and `$XDG_DATA_HOME/mediarr/`).

```bash
sudo useradd --system --home-dir /var/lib/mediarr --shell /usr/sbin/nologin mediarr
sudo chown -R root:mediarr /etc/mediarr
sudo chmod 0640 /etc/mediarr/config.toml

# Edit /etc/mediarr/config.toml (point [media] to your bulk storage drive, e.g. /srv/media) and verify it:
sudo -u mediarr /usr/local/bin/mediarr --check-config

sudo systemctl daemon-reload
sudo systemctl enable --now mediarr
sudo systemctl status mediarr
```

Adjust `ReadWritePaths=` in `/etc/systemd/system/mediarr.service` so the `mediarr` user can write to `/var/lib/mediarr` (app data) and your configured bulk `movie_directory`, `tv_directory`, and `download_directory`.
