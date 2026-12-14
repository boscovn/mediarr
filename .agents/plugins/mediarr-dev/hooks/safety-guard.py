#!/usr/bin/env python3
"""PreToolUse safety guard for Mediarr workspace."""
import json
import re
import sys


def respond(decision: str, reason: str = "") -> None:
    out = {"decision": decision}
    if reason:
        out["reason"] = reason
    print(json.dumps(out))
    sys.exit(0)


def main() -> None:
    try:
        payload = json.load(sys.stdin)
    except Exception:
        respond("allow")

    tool = payload.get("toolCall", {})
    name = tool.get("name", "")
    args = tool.get("args", {}) or {}

    if name == "run_command":
        cmd = str(args.get("CommandLine", ""))
        # Block accidentally staging/committing config.toml with secrets
        if re.search(r"\bgit\s+add\b.*\bconfig\.toml\b", cmd):
            respond(
                "deny",
                "Blocked: config.toml contains local secrets and is gitignored. Update config.example.toml instead.",
            )
        # Prompt before deleting SQLite database or media data directory
        if re.search(r"\brm\b.*(mediarr\.db|/data\b|\bdata/)", cmd):
            respond(
                "ask",
                "This command removes Mediarr SQLite/media data files. Confirm before proceeding.",
            )

    if name in ("edit_file", "write_file"):
        path = str(args.get("Path", ""))
        # Warn/ask if modifying already-shipped SQLite migrations (SQLx validates checksums)
        if re.search(r"/migrations/000[1-3]_.*\.sql$", path):
            respond(
                "ask",
                "Existing SQLite migration files are checksum-verified by sqlx. Prefer creating a new numbered migration instead.",
            )

    respond("allow")


if __name__ == "__main__":
    main()
