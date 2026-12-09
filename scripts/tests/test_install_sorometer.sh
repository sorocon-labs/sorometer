#!/usr/bin/env bash
set -euo pipefail

REPO_ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
PASS=0
FAIL=0

assert_eq() {
    local desc="$1" expected="$2" actual="$3"
    if [ "$expected" = "$actual" ]; then
        echo "PASS: $desc"
        PASS=$((PASS + 1))
    else
        echo "FAIL: $desc (expected='$expected', actual='$actual')" >&2
        FAIL=$((FAIL + 1))
    fi
}

# 1. Syntax & YAML check
bash -n "$REPO_ROOT/scripts/install-sorometer.sh"
echo "PASS: bash -n scripts/install-sorometer.sh"
PASS=$((PASS + 1))

python3 -c "import yaml, pathlib; d = yaml.safe_load(pathlib.Path('$REPO_ROOT/action.yml').read_text()); assert any('install-sorometer.sh' in str(s.get('run','')) for s in d['runs']['steps'])"
echo "PASS: action.yml valid YAML and invokes install-sorometer.sh"
PASS=$((PASS + 1))

TMPDIR_TEST=$(mktemp -d)
trap 'rm -rf "$TMPDIR_TEST"' EXIT

# Build a fake release directory served via file:// URL
VER="v0.1.0"
TARGET="x86_64-unknown-linux-gnu"
STEM="sorometer-${VER}-${TARGET}"
REL_DIR="$TMPDIR_TEST/releases/$VER"
mkdir -p "$REL_DIR/$STEM"
cat > "$REL_DIR/$STEM/sorometer" << 'BIN'
#!/usr/bin/env bash
echo "sorometer-prebuilt-ok"
BIN
chmod +x "$REL_DIR/$STEM/sorometer"
(cd "$REL_DIR" && tar -czf "${STEM}.tar.gz" "$STEM" && rm -rf "$STEM" && sha256sum "${STEM}.tar.gz" > SHA256SUMS)

# Mock cargo that records fallback invocations
MOCK_BIN="$TMPDIR_TEST/mock-bin"
mkdir -p "$MOCK_BIN"
CARGO_LOG="$TMPDIR_TEST/cargo.log"
cat > "$MOCK_BIN/cargo" << MOCK
#!/usr/bin/env bash
echo "\$*" >> "$CARGO_LOG"
# Create destination binary so caller sees success
while [ \$# -gt 0 ]; do
    if [ "\$1" = "--root" ]; then
        mkdir -p "\$2/bin"
        printf '#!/usr/bin/env bash\necho sorometer-cargo-fallback\n' > "\$2/bin/sorometer"
        chmod +x "\$2/bin/sorometer"
    fi
    shift
done
exit 0
MOCK
chmod +x "$MOCK_BIN/cargo"

# Test 1: Prebuilt hit with valid SHA256SUMS (cargo NOT called)
DEST1="$TMPDIR_TEST/dest1"
: > "$CARGO_LOG"
PATH="$MOCK_BIN:$PATH" \
GITHUB_ACTION_PATH="$REPO_ROOT" \
RUNNER_TEMP="$DEST1" \
RUNNER_OS="Linux" \
RUNNER_ARCH="X64" \
SOROMETER_VERSION="$VER" \
SOROMETER_RELEASE_BASE_URL="file://$TMPDIR_TEST/releases" \
"$REPO_ROOT/scripts/install-sorometer.sh" >/dev/null

assert_eq "prebuilt binary installed and executable" "sorometer-prebuilt-ok" "$("$DEST1/sorometer/bin/sorometer")"
assert_eq "cargo not invoked on prebuilt hit" "" "$(cat "$CARGO_LOG")"

# Test 2: Missing release triggers cargo install fallback
DEST2="$TMPDIR_TEST/dest2"
: > "$CARGO_LOG"
PATH="$MOCK_BIN:$PATH" \
GITHUB_ACTION_PATH="$REPO_ROOT" \
RUNNER_TEMP="$DEST2" \
RUNNER_OS="Linux" \
RUNNER_ARCH="X64" \
SOROMETER_VERSION="v9.9.9" \
SOROMETER_RELEASE_BASE_URL="file://$TMPDIR_TEST/releases" \
"$REPO_ROOT/scripts/install-sorometer.sh" >/dev/null

assert_eq "missing release falls back to cargo install" "sorometer-cargo-fallback" "$("$DEST2/sorometer/bin/sorometer")"
assert_eq "cargo install invoked with --locked" "yes" "$(grep -q 'install --locked' "$CARGO_LOG" && echo yes || echo no)"

# Test 3: Checksum mismatch triggers cargo install fallback
echo "0000000000000000000000000000000000000000000000000000000000000000  ${STEM}.tar.gz" > "$REL_DIR/SHA256SUMS"
DEST3="$TMPDIR_TEST/dest3"
: > "$CARGO_LOG"
PATH="$MOCK_BIN:$PATH" \
GITHUB_ACTION_PATH="$REPO_ROOT" \
RUNNER_TEMP="$DEST3" \
RUNNER_OS="Linux" \
RUNNER_ARCH="X64" \
SOROMETER_VERSION="$VER" \
SOROMETER_RELEASE_BASE_URL="file://$TMPDIR_TEST/releases" \
"$REPO_ROOT/scripts/install-sorometer.sh" >/dev/null 2>&1

assert_eq "checksum mismatch falls back to cargo install" "sorometer-cargo-fallback" "$("$DEST3/sorometer/bin/sorometer")"

# Test 4: Unsupported OS/arch falls back to cargo install
DEST4="$TMPDIR_TEST/dest4"
: > "$CARGO_LOG"
PATH="$MOCK_BIN:$PATH" \
GITHUB_ACTION_PATH="$REPO_ROOT" \
RUNNER_TEMP="$DEST4" \
RUNNER_OS="FreeBSD" \
RUNNER_ARCH="RISCV64" \
SOROMETER_VERSION="$VER" \
SOROMETER_RELEASE_BASE_URL="file://$TMPDIR_TEST/releases" \
"$REPO_ROOT/scripts/install-sorometer.sh" >/dev/null

assert_eq "unsupported arch falls back to cargo install" "sorometer-cargo-fallback" "$("$DEST4/sorometer/bin/sorometer")"

echo ""
echo "SUMMARY: passed=$PASS failed=$FAIL"
[ "$FAIL" -eq 0 ]
