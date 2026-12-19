#!/usr/bin/env bash
set -euo pipefail

# Read stdin payload (required by hook contract) and extract cwd if present.
payload="$(cat || true)"
repo_root="$(python3 -c 'import json,sys; d=json.loads(sys.argv[1] or "{}"); print(d.get("cwd") or (d.get("workspacePaths") or ["."])[0])' "$payload" 2>/dev/null || pwd)"

check_port() {
  local port="$1"
  python3 -c "import socket,sys; s=socket.socket(); s.settimeout(0.15); sys.exit(0 if s.connect_ex(('127.0.0.1', $port)) == 0 else 1)" 2>/dev/null
}

cfg_status="missing"
[ -f "$repo_root/config.toml" ] && cfg_status="present"

db_status="not created"
[ -f "$repo_root/data/mediarr.db" ] && db_status="present"

mediarr_status="down"
check_port 3000 && mediarr_status="up (:3000)"

qbit_status="down"
check_port 8080 && qbit_status="up (:8080)"

msg="Mediarr live workspace status — config.toml: ${cfg_status} | sqlite: ${db_status} | Mediarr: ${mediarr_status} | qBittorrent: ${qbit_status}. Use \`nix develop --impure --command ...\` for Cargo commands and \`nix develop --impure --command devenv up\` for qBittorrent."

python3 -c 'import json,sys; print(json.dumps({"injectSteps": [{"systemMessage": {"systemMessage": sys.argv[1]}}]}))' "$msg"
