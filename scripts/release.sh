#!/usr/bin/env bash
set -euo pipefail

REPO_ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "${REPO_ROOT}"
trap 'rm -f Cargo.toml.tmp' EXIT

if ! command -v cargo >/dev/null 2>&1 && [ -f "$HOME/.cargo/bin/cargo" ]; then
  export PATH="$HOME/.cargo/bin:$PATH"
fi

DRY_RUN=false
SKIP_TESTS=false
AUTO_YES=false
FORCE=false
REQUESTED_VER=""

while [ $# -gt 0 ]; do
  case "$1" in
    -n|--dry-run) DRY_RUN=true; shift ;;
    -y|--yes) AUTO_YES=true; shift ;;
    -f|--force) FORCE=true; shift ;;
    --skip-tests) SKIP_TESTS=true; shift ;;
    -h|--help)
      cat <<'EOF'
Usage: ./scripts/release.sh [OPTIONS] [VERSION | patch | minor | major]

Arguments:
  VERSION       Explicit version (e.g. 0.6.0, v0.6.0)
  patch         Increment patch version [default]
  minor         Increment minor version
  major         Increment major version

Options:
  -n, --dry-run     Preview without modifying git or pushing
  -f, --force       Overwrite existing local/remote tag
  -y, --yes         Skip confirmation prompt
      --skip-tests  Skip running cargo test before releasing
  -h, --help        Show this help message
EOF
      exit 0
      ;;
    *)
      if [ -z "${REQUESTED_VER}" ]; then
        REQUESTED_VER="$1"
      else
        echo "Error: Unexpected argument '$1'" >&2
        exit 1
      fi
      shift
      ;;
  esac
done

cargo_pkg_version() {
  awk -v new_ver="${1:-}" '
    /^\[package\]/ { in_pkg=1 }
    in_pkg && /^\[/ && !/^\[package\]/ { in_pkg=0 }
    in_pkg && !done && /^version *= *"/ {
      if (new_ver == "") {
        sub(/^version *= *"/, ""); sub(/".*$/, ""); print; exit
      }
      print "version = \"" new_ver "\""
      done=1; next
    }
    new_ver != "" { print }
  ' Cargo.toml
}

CURRENT_VER="$(cargo_pkg_version)"
if [ -z "${CURRENT_VER}" ]; then
  echo "Error: Could not determine current version from Cargo.toml" >&2
  exit 1
fi

CORE_VER="${CURRENT_VER%%[-+]*}"
MAJOR="${CORE_VER%%.*}"
REST="${CORE_VER#*.}"
MINOR="${REST%%.*}"
PATCH="${REST#*.}"

case "${REQUESTED_VER}" in
  ""|patch) NEW_VER="${MAJOR}.${MINOR}.$((PATCH + 1))" ;;
  minor)    NEW_VER="${MAJOR}.$((MINOR + 1)).0" ;;
  major)    NEW_VER="$((MAJOR + 1)).0.0" ;;
  *)
    CLEAN_VER="${REQUESTED_VER#v}"
    if ! printf '%s\n' "${CLEAN_VER}" | grep -Eq '^[0-9]+\.[0-9]+\.[0-9]+(-[0-9A-Za-z.-]+)?$'; then
      echo "Error: Invalid version format '${REQUESTED_VER}'. Must be semver (e.g. '0.6.0')." >&2
      exit 1
    fi
    NEW_VER="${CLEAN_VER}"
    ;;
esac

TAG="v${NEW_VER}"

# Ensure no uncommitted edits (other than docs/src/changelog.md) are left out of the release tag
DIRTY_FILES=$(git status --porcelain --untracked-files=no | grep -v ' docs/src/changelog\.md$' || true)
if [ -n "${DIRTY_FILES}" ]; then
  echo "Error: Working tree has uncommitted changes outside docs/src/changelog.md:" >&2
  echo "${DIRTY_FILES}" >&2
  exit 1
fi

CURRENT_BRANCH=$(git branch --show-current)
if [ -z "${CURRENT_BRANCH}" ]; then
  echo "Error: Detached HEAD state; check out a branch before releasing." >&2
  exit 1
fi
if [ "${CURRENT_BRANCH}" != "master" ] && [ "${CURRENT_BRANCH}" != "main" ]; then
  echo "Warning: You are currently on branch '${CURRENT_BRANCH}', not 'master'."
  if [ "${AUTO_YES}" != "true" ] && [ "${DRY_RUN}" != "true" ]; then
    read -r -p "Continue release from '${CURRENT_BRANCH}'? [y/N]: " CONFIRM_BRANCH
    [ "${CONFIRM_BRANCH}" = "y" ] || [ "${CONFIRM_BRANCH}" = "Y" ] || { echo "Release aborted."; exit 1; }
  fi
fi

resolve_tag_overwrite() {
  local scope="$1" exists="$2"
  [ "${exists}" = "true" ] || return 1
  if [ "${FORCE}" = "true" ]; then
    return 0
  elif [ "${DRY_RUN}" = "true" ]; then
    echo "Notice: ${scope} git tag '${TAG}' already exists (would require -f / confirmation to overwrite)."
    return 1
  elif [ "${AUTO_YES}" != "true" ]; then
    read -r -p "${scope} git tag '${TAG}' already exists. Delete and re-tag '${TAG}'? [y/N]: " CONFIRM_RETAG
    [ "${CONFIRM_RETAG}" = "y" ] || [ "${CONFIRM_RETAG}" = "Y" ] && return 0
    echo "Release aborted." >&2
    exit 1
  else
    echo "Error: ${scope} git tag '${TAG}' already exists. Use -f / --force to overwrite." >&2
    exit 1
  fi
}

LOCAL_TAG_EXISTS=false
git rev-parse -q --verify "refs/tags/${TAG}" >/dev/null 2>&1 && LOCAL_TAG_EXISTS=true
REMOTE_TAG_EXISTS=false
git ls-remote --exit-code --tags origin "refs/tags/${TAG}" >/dev/null 2>&1 && REMOTE_TAG_EXISTS=true

DELETE_LOCAL_TAG=false
DELETE_REMOTE_TAG=false
resolve_tag_overwrite "Local" "${LOCAL_TAG_EXISTS}" && DELETE_LOCAL_TAG=true
resolve_tag_overwrite "Remote" "${REMOTE_TAG_EXISTS}" && DELETE_REMOTE_TAG=true

echo "srz Release: ${CURRENT_VER} -> ${NEW_VER} (${TAG}) on ${CURRENT_BRANCH}$([ "${DRY_RUN}" = "true" ] && echo ' [DRY RUN]')"

# Confirmation prompt before any destructive tag or file mutations
if [ "${AUTO_YES}" != "true" ] && [ "${DRY_RUN}" != "true" ]; then
  read -r -p "Ready to proceed with release ${TAG}? [y/N]: " CONFIRM
  [ "${CONFIRM}" = "y" ] || [ "${CONFIRM}" = "Y" ] || { echo "Release cancelled."; exit 0; }
fi

if [ "${SKIP_TESTS}" != "true" ]; then
  echo "==> Running test suite (cargo test --locked --all-targets)..."
  [ "${DRY_RUN}" = "true" ] || cargo test --locked --all-targets
fi

if [ "${CURRENT_VER}" != "${NEW_VER}" ]; then
  echo "==> Bumping version in Cargo.toml: ${CURRENT_VER} -> ${NEW_VER}..."
  if [ "${DRY_RUN}" != "true" ]; then
    cargo_pkg_version "${NEW_VER}" > Cargo.toml.tmp
    mv Cargo.toml.tmp Cargo.toml
    echo "==> Updating Cargo.lock..."
    cargo update -p srz --offline >/dev/null 2>&1 || cargo check --quiet
  fi
fi

# Warn if changelog lacks exact heading for this release tag
if [ -f "docs/src/changelog.md" ] && ! grep -Fxq "## ${TAG}" docs/src/changelog.md; then
  echo "Warning: No section '## ${TAG}' found in docs/src/changelog.md (CI will auto-generate notes)."
fi

if [ "${DRY_RUN}" = "true" ]; then
  git status --short
  echo "==> [Dry Run] Would commit, tag ${TAG}, push ${CURRENT_BRANCH}, and push tag ${TAG}."
  exit 0
fi

if git diff --quiet Cargo.toml Cargo.lock && { [ ! -f "docs/src/changelog.md" ] || git diff --quiet docs/src/changelog.md; }; then
  echo "==> No release file changes to commit."
else
  echo "==> Committing release prep..."
  git add Cargo.toml Cargo.lock
  if [ -f "docs/src/changelog.md" ] && ! git diff --quiet docs/src/changelog.md; then
    git add docs/src/changelog.md
  fi
  git commit -m "chore: bump version to ${TAG}"
fi

# Push branch before mutating remote tags so a branch push failure never strands the remote tag
echo "==> Pushing ${CURRENT_BRANCH} to origin..."
git push origin "${CURRENT_BRANCH}"

if [ "${DELETE_LOCAL_TAG}" = "true" ]; then
  git tag -d "${TAG}" >/dev/null
fi
echo "==> Creating annotated tag ${TAG}..."
git tag -a "${TAG}" -m "Release ${TAG}"

if [ "${DELETE_REMOTE_TAG}" = "true" ]; then
  echo "Notice: Deleting existing remote tag '${TAG}' on origin..."
  git push --delete origin "${TAG}"
fi
echo "==> Pushing tag ${TAG} to origin..."
git push origin "${TAG}"

echo "✔ Release ${TAG} triggered: https://github.com/NewGuy012/srz/actions"
