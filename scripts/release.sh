#!/bin/sh
# Prepares a release: bumps the version everywhere, commits and creates the tag.
# Usage: ./scripts/release.sh 0.2.0
# First: in CHANGELOG.md, turn “Unreleased” into “## 0.2.0 — YYYY-MM-DD” and commit it.
# Then: git push && git push origin v0.2.0 (the “Publish a release” workflow does the rest).
set -e
cd "$(dirname "$0")/.."

version="$1"
if ! printf '%s\n' "$version" | grep -Eq '^[0-9]+\.[0-9]+\.[0-9]+$'; then
  echo "Usage: $0 X.Y.Z (for example 0.2.0)" >&2
  exit 1
fi
# The GitHub release text comes from this version's section of CHANGELOG.md.
if ! grep -q "^## $version " CHANGELOG.md; then
  echo "CHANGELOG.md has no “## $version — YYYY-MM-DD” section: rename “Unreleased” to it" >&2
  echo "(and commit) before releasing, so the release has its changelog." >&2
  exit 1
fi
# Untracked files don't matter: only changes to tracked files count.
if [ -n "$(git status --porcelain --untracked-files=no)" ]; then
  echo "There are uncommitted changes: commit them first." >&2
  exit 1
fi
if git rev-parse -q --verify "refs/tags/v$version" >/dev/null; then
  echo "Tag v$version already exists." >&2
  exit 1
fi

# The app version: Cargo workspace, app/package.json, and the XcodeGen/plist metadata.
sed -i.bak "/^\[workspace.package\]/,/^\[/s/^version = \".*\"/version = \"$version\"/" Cargo.toml && rm Cargo.toml.bak
(cd app && npm version "$version" --no-git-tag-version --allow-same-version >/dev/null)
# XcodeGen reads project.yml; keep its version and tracked plist aligned with Cargo/package.json.
sed -i.bak -E "s/^([[:space:]]*CFBundleShortVersionString:).*/\\1 $version/; s/^([[:space:]]*CFBundleVersion:).*/\\1 \"$version\"/" app/src-tauri/gen/apple/project.yml && rm app/src-tauri/gen/apple/project.yml.bak
sed -i.bak -E '/<key>CFBundleShortVersionString<\/key>/{n;s#<string>[^<]*</string>#<string>'"$version"'</string>#;}; /<key>CFBundleVersion<\/key>/{n;s#<string>[^<]*</string>#<string>'"$version"'</string>#;}' app/src-tauri/gen/apple/yato_iOS/Info.plist && rm app/src-tauri/gen/apple/yato_iOS/Info.plist.bak
cargo update --workspace --quiet

git add Cargo.toml Cargo.lock app/package.json app/package-lock.json
git commit -q -m "Veloly $version"
git tag "v$version"
echo "Version $version ready. To publish it:"
echo "  git push && git push origin v$version"
