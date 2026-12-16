#!/usr/bin/env bash
set -euo pipefail

# Build versioned mdBook documentation for GitHub Pages (or local preview).
#
# Layout:
#   - Latest stable release tag (vX.Y.Z, no pre-release suffix) -> /  (and /vX.Y.Z/)
#   - Development docs (main / HEAD)                             -> /next/
#   - Older / pre-release tags with docs/book.toml               -> /vX.Y.Z/
#   - If no stable release tag exists yet, main is served at / (and /next/).
#
# Environment variables:
#   OUT_DIR   Output directory (default: book-out)
#   BASE_URL  Site base path without trailing slash (default: "", e.g. "/mediarr")
#   MAIN_REF  Git ref for dev/next docs (default: origin/main in CI, else HEAD)

REPO_ROOT="$(git rev-parse --show-toplevel)"
OUT_DIR="${OUT_DIR:-$REPO_ROOT/book-out}"
BASE_URL="${BASE_URL:-}"
# Normalize BASE_URL: strip trailing slash; if "/" treat as ""
BASE_URL="${BASE_URL%/}"

if [ -z "${MAIN_REF:-}" ]; then
    if [ "${GITHUB_ACTIONS:-}" = "true" ] && git rev-parse --verify --quiet refs/remotes/origin/main >/dev/null; then
        MAIN_REF="origin/main"
    else
        MAIN_REF="HEAD"
    fi
fi

SWITCHER_CSS="$REPO_ROOT/docs/theme/version-switcher.css"
SWITCHER_JS="$REPO_ROOT/docs/theme/version-switcher.js"

if ! command -v mdbook >/dev/null 2>&1; then
    echo "Error: mdbook is not installed or not on PATH." >&2
    exit 1
fi

if [ ! -f "$SWITCHER_CSS" ] || [ ! -f "$SWITCHER_JS" ]; then
    echo "Error: missing version switcher assets under docs/theme/." >&2
    exit 1
fi

TMP_DIR="$(mktemp -d)"
WORKTREES=()

cleanup() {
    for wt in "${WORKTREES[@]:-}"; do
        if [ -n "$wt" ] && [ -d "$wt" ]; then
            git -C "$REPO_ROOT" worktree remove --force "$wt" >/dev/null 2>&1 || true
        fi
    done
    rm -rf "$TMP_DIR"
}
trap cleanup EXIT

mkdir -p "$OUT_DIR"
OUT_DIR="$(cd "$OUT_DIR" && pwd)"
rm -rf "${OUT_DIR:?}/"*

build_ref() {
    local ref="$1"
    local dest_dir="$2"
    local version_id="$3"
    local label="$4"
    local path_rel="$5"
    local versions_json_rel="$6"
    local is_latest="$7"
    local is_dev="$8"

    local safe_name
    safe_name="$(printf '%s' "${version_id}_${path_rel:-root}" | tr -c 'A-Za-z0-9._-' '_')"
    local wt_dir="$TMP_DIR/wt-$safe_name"

    echo "==> Building $label ($ref) -> ${dest_dir#"$OUT_DIR"}/"
    git -C "$REPO_ROOT" worktree add --detach --quiet "$wt_dir" "$ref"
    WORKTREES+=("$wt_dir")

    # Always inject the latest version-switcher assets so older tags stay in sync
    mkdir -p "$wt_dir/docs/theme"
    cp "$SWITCHER_CSS" "$wt_dir/docs/theme/version-switcher.css"
    cp "$SWITCHER_JS" "$wt_dir/docs/theme/version-switcher.js"

    local site_url
    if [ -n "$path_rel" ]; then
        site_url="${BASE_URL}/${path_rel}"
    else
        site_url="${BASE_URL}/"
    fi

    mkdir -p "$dest_dir"

    (
        export MDBOOK_OUTPUT__HTML__SITE_URL="$site_url"
        if ! grep -q 'version-switcher\.js' "$wt_dir/docs/book.toml"; then
            export MDBOOK_OUTPUT__HTML__ADDITIONAL_CSS='["theme/version-switcher.css"]'
            export MDBOOK_OUTPUT__HTML__ADDITIONAL_JS='["theme/version-switcher.js"]'
        fi
        mdbook build "$wt_dir/docs" --dest-dir "$dest_dir"
    )

    cat > "$dest_dir/book-version.json" <<EOF
{
  "id": "$version_id",
  "label": "$label",
  "path": "$path_rel",
  "versions_json": "$versions_json_rel",
  "is_latest": $is_latest,
  "is_dev": $is_dev
}
EOF

    git -C "$REPO_ROOT" worktree remove --force "$wt_dir" >/dev/null 2>&1 || true
}

# Discover v* tags that contain docs/book.toml, sorted newest-first
TAGS=()
while IFS= read -r tag; do
    [ -z "$tag" ] && continue
    if git -C "$REPO_ROOT" cat-file -e "${tag}:docs/book.toml" 2>/dev/null; then
        TAGS+=("$tag")
    fi
done < <(git -C "$REPO_ROOT" tag -l 'v*' --sort=-v:refname)

# Latest stable tag = first tag without a pre-release '-' suffix
LATEST_STABLE=""
for tag in "${TAGS[@]:-}"; do
    [ -z "$tag" ] && continue
    if [[ "$tag" != *-* ]]; then
        LATEST_STABLE="$tag"
        break
    fi
done

VERSIONS_ENTRIES=()
add_version_entry() {
    local id="$1"
    local label="$2"
    local path_rel="$3"
    local is_latest="$4"
    local is_dev="$5"
    VERSIONS_ENTRIES+=("    {\"id\": \"$id\", \"label\": \"$label\", \"path\": \"$path_rel\", \"is_latest\": $is_latest, \"is_dev\": $is_dev}")
}

if [ -n "$LATEST_STABLE" ]; then
    # Root serves latest stable release
    build_ref "$LATEST_STABLE" "$OUT_DIR" "$LATEST_STABLE" "$LATEST_STABLE (latest)" "" "versions.json" "true" "false"
    add_version_entry "$LATEST_STABLE" "$LATEST_STABLE (latest)" "" "true" "false"

    # /next/ serves main (dev)
    build_ref "$MAIN_REF" "$OUT_DIR/next" "next" "next (dev)" "next/" "../versions.json" "false" "true"
    add_version_entry "next" "next (dev)" "next/" "false" "true"

    # Every tag gets its own permanent /vX.Y.Z/ directory
    for tag in "${TAGS[@]}"; do
        if [ "$tag" = "$LATEST_STABLE" ]; then
            build_ref "$tag" "$OUT_DIR/$tag" "$tag" "$tag (latest)" "$tag/" "../versions.json" "true" "false"
        else
            build_ref "$tag" "$OUT_DIR/$tag" "$tag" "$tag" "$tag/" "../versions.json" "false" "false"
            add_version_entry "$tag" "$tag" "$tag/" "false" "false"
        fi
    done
else
    echo "No stable v* release tag with docs/book.toml found; serving $MAIN_REF at root."
    build_ref "$MAIN_REF" "$OUT_DIR" "next" "next (dev)" "" "versions.json" "false" "true"
    add_version_entry "next" "next (dev)" "" "false" "true"

    # Also serve at /next/ so /next/ bookmarks work before the first release
    build_ref "$MAIN_REF" "$OUT_DIR/next" "next" "next (dev)" "next/" "../versions.json" "false" "true"

    # Build any pre-release tags if present
    for tag in "${TAGS[@]:-}"; do
        [ -z "$tag" ] && continue
        build_ref "$tag" "$OUT_DIR/$tag" "$tag" "$tag" "$tag/" "../versions.json" "false" "false"
        add_version_entry "$tag" "$tag" "$tag/" "false" "false"
    done
fi

# Write versions.json at the site root
{
    echo "{"
    echo "  \"latest\": $( [ -n "$LATEST_STABLE" ] && printf '"%s"' "$LATEST_STABLE" || printf 'null' ),"
    echo "  \"versions\": ["
    for i in "${!VERSIONS_ENTRIES[@]}"; do
        if [ "$i" -lt $(( ${#VERSIONS_ENTRIES[@]} - 1 )) ]; then
            echo "${VERSIONS_ENTRIES[$i]},"
        else
            echo "${VERSIONS_ENTRIES[$i]}"
        fi
    done
    echo "  ]"
    echo "}"
} > "$OUT_DIR/versions.json"

touch "$OUT_DIR/.nojekyll"

echo "==> Done! Versioned docs built in $OUT_DIR"
echo "==> versions.json:"
cat "$OUT_DIR/versions.json"
