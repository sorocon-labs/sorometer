#!/usr/bin/env bash
set -euo pipefail

# Installs sorometer into DEST/bin/sorometer:
#   1. Tries to download the prebuilt GitHub Release archive matching
#      RUNNER_OS, RUNNER_ARCH, and the action's version, verifying SHA256SUMS.
#   2. Falls back to `cargo install --locked --path ...` when no prebuilt
#      archive is available (e.g., unreleased commit or unsupported arch).

ACTION_PATH="${GITHUB_ACTION_PATH:?GITHUB_ACTION_PATH must be set}"
DEST="${SOROMETER_INSTALL_ROOT:-${RUNNER_TEMP:?RUNNER_TEMP must be set}/sorometer}"
OS="${RUNNER_OS:-Linux}"
ARCH="${RUNNER_ARCH:-X64}"
BASE_URL="${SOROMETER_RELEASE_BASE_URL:-https://github.com/sorocon-labs/sorometer/releases/download}"

resolve_target() {
    case "${OS}:${ARCH}" in
        Linux:X64)    echo "x86_64-unknown-linux-gnu tar.gz sorometer" ;;
        Linux:ARM64)  echo "aarch64-unknown-linux-gnu tar.gz sorometer" ;;
        macOS:ARM64)  echo "aarch64-apple-darwin tar.gz sorometer" ;;
        macOS:X64)    echo "x86_64-apple-darwin tar.gz sorometer" ;;
        Windows:X64)  echo "x86_64-pc-windows-msvc zip sorometer.exe" ;;
        *)            return 1 ;;
    esac
}

resolve_version() {
    if [ -n "${SOROMETER_VERSION:-}" ]; then
        echo "$SOROMETER_VERSION"
        return 0
    fi
    local tag
    tag=$(git -C "$ACTION_PATH" describe --tags --exact-match --match 'v*' 2>/dev/null || true)
    if [ -n "$tag" ]; then
        echo "$tag"
        return 0
    fi
    local ver
    ver=$(sed -n 's/^version = "\([^"]*\)"/\1/p' "$ACTION_PATH/Cargo.toml" | head -n 1)
    if [ -n "$ver" ]; then
        echo "v${ver}"
        return 0
    fi
    return 1
}

verify_sha256() {
    local archive_path="$1"
    local archive_name="$2"
    local sums_path="$3"
    local expected
    expected=$(awk -v f="$archive_name" '$2 == f || $2 == "*"f {print $1; exit}' "$sums_path")
    if [ -z "$expected" ]; then
        echo "::notice title=sorometer::Archive ${archive_name} not listed in SHA256SUMS; falling back to cargo install." >&2
        return 1
    fi
    local actual
    if command -v sha256sum >/dev/null 2>&1; then
        actual=$(sha256sum "$archive_path" | awk '{print $1}')
    else
        actual=$(shasum -a 256 "$archive_path" | awk '{print $1}')
    fi
    if [ "$actual" != "$expected" ]; then
        echo "::warning title=sorometer::SHA256 mismatch for ${archive_name} (expected ${expected}, got ${actual}); falling back to cargo install." >&2
        return 1
    fi
    return 0
}

try_prebuilt() {
    local target ext bin_name version
    if ! read -r target ext bin_name < <(resolve_target); then
        echo "::notice title=sorometer::No prebuilt binary for ${OS}/${ARCH}; falling back to cargo install."
        return 1
    fi
    if ! version=$(resolve_version); then
        echo "::notice title=sorometer::Could not determine sorometer version; falling back to cargo install."
        return 1
    fi

    local stem="sorometer-${version}-${target}"
    local archive="${stem}.${ext}"
    local tmpdir
    tmpdir=$(mktemp -d)
    trap 'rm -rf "$tmpdir"' RETURN

    local archive_url="${BASE_URL}/${version}/${archive}"
    local sums_url="${BASE_URL}/${version}/SHA256SUMS"

    if ! curl -fsSL "$archive_url" -o "$tmpdir/$archive" 2>/dev/null; then
        echo "::notice title=sorometer::Prebuilt release ${archive} unavailable at ${archive_url}; falling back to cargo install."
        return 1
    fi

    if curl -fsSL "$sums_url" -o "$tmpdir/SHA256SUMS" 2>/dev/null; then
        verify_sha256 "$tmpdir/$archive" "$archive" "$tmpdir/SHA256SUMS" || return 1
    fi

    mkdir -p "$DEST/bin"
    if [ "$ext" = "tar.gz" ]; then
        tar -xzf "$tmpdir/$archive" -C "$tmpdir"
    else
        unzip -q "$tmpdir/$archive" -d "$tmpdir"
    fi

    if [ ! -f "$tmpdir/$stem/$bin_name" ]; then
        echo "::notice title=sorometer::Expected binary ${stem}/${bin_name} missing from archive; falling back to cargo install."
        return 1
    fi

    cp "$tmpdir/$stem/$bin_name" "$DEST/bin/$bin_name"
    chmod +x "$DEST/bin/$bin_name"
    echo "Installed prebuilt sorometer (${version}, ${target}) to $DEST/bin/$bin_name"
    return 0
}

if try_prebuilt; then
    exit 0
fi

echo "Building sorometer from source with cargo install..."
cargo install --locked --path "$ACTION_PATH/crates/sorometer-cli" --root "$DEST"
