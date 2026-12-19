#!/usr/bin/env bash
set -euo pipefail

echo "=== Mediarr Dev Stack Check ==="

if [ -f "config.toml" ]; then
  echo "[ok] config.toml present"
else
  echo "[warn] config.toml missing (run: cp config.example.toml config.toml)"
fi

if [ -f "data/mediarr.db" ]; then
  echo "[ok] data/mediarr.db present"
else
  echo "[info] data/mediarr.db not created yet (created on first Mediarr startup)"
fi

mediarr_code="$(curl -s -o /dev/null -w "%{http_code}" http://127.0.0.1:3000/login || true)"
if [ "$mediarr_code" = "200" ]; then
  echo "[ok] Mediarr (:3000) -> HTTP 200"
else
  echo "[down] Mediarr (:3000) -> HTTP ${mediarr_code} (start with: nix develop --impure --command dev)"
fi

cookie_jar="$(mktemp)"
trap 'rm -f "$cookie_jar"' EXIT
qbit_login="$(curl -s -o /dev/null -w "%{http_code}" -c "$cookie_jar" \
  -H "Referer: http://127.0.0.1:8080" -H "Origin: http://127.0.0.1:8080" \
  -d "username=admin&password=adminadmin" http://127.0.0.1:8080/api/v2/auth/login || true)"
if [ "$qbit_login" = "204" ] || [ "$qbit_login" = "200" ]; then
  qbit_ver="$(curl -s -b "$cookie_jar" http://127.0.0.1:8080/api/v2/app/version || true)"
  echo "[ok] qBittorrent (:8080) -> ${qbit_ver} (login HTTP ${qbit_login})"
else
  echo "[down] qBittorrent (:8080) -> login HTTP ${qbit_login} (start with: nix develop --impure --command devenv up)"
fi
