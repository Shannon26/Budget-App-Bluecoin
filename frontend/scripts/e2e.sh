#!/usr/bin/env bash
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
API_PID=""
WEB_PID=""
RUN_DIR=""
KEEP_RUN_DIR=0

cleanup() {
  if [[ -n "$WEB_PID" ]]; then kill "$WEB_PID" 2>/dev/null || true; fi
  if [[ -n "$API_PID" ]]; then kill "$API_PID" 2>/dev/null || true; fi
  if [[ -n "$WEB_PID" ]]; then wait "$WEB_PID" 2>/dev/null || true; fi
  if [[ -n "$API_PID" ]]; then wait "$API_PID" 2>/dev/null || true; fi
  if [[ -n "$RUN_DIR" && "$KEEP_RUN_DIR" == "0" ]]; then rm -rf "$RUN_DIR"; fi
}
trap cleanup EXIT

if curl -fsS http://127.0.0.1:3000/api/health >/dev/null 2>&1; then
  echo "Port 3000 is already serving Paisa; stop it before running the disposable browser suite." >&2
  exit 1
fi
if curl -fsS http://127.0.0.1:5173/ >/dev/null 2>&1; then
  echo "Port 5173 is already serving Paisa; stop it before running the disposable browser suite." >&2
  exit 1
fi

export PATH="$HOME/.cargo/bin:$PATH"
cargo build --manifest-path "$ROOT/backend/Cargo.toml"
cd "$ROOT/frontend"

SPECS=()
PLAYWRIGHT_ARGS=()
for arg in "$@"; do
  case "$arg" in
    *.spec.ts) SPECS+=("$arg") ;;
    *) PLAYWRIGHT_ARGS+=("$arg") ;;
  esac
done
if [[ ${#SPECS[@]} -eq 0 ]]; then
  while IFS= read -r spec; do SPECS+=("$spec"); done < <(
    find e2e -maxdepth 1 -name '*.spec.ts' ! -name 'household-profile.spec.ts' | sort
  )
fi

for spec in "${SPECS[@]}"; do
  RUN_DIR="$(mktemp -d /tmp/opencode/paisa-e2e.XXXXXX)"
  DB="$RUN_DIR/paisa.db"
  API_LOG="$RUN_DIR/api.log"
  WEB_LOG="$RUN_DIR/web.log"
  printf 'Running %s\n' "$spec"
  (
    cd "$RUN_DIR"
    exec env \
      -u OPENROUTER_API_KEY \
      -u OPENROUTER_MODEL \
      -u OPENROUTER_URL \
      DATABASE_URL="sqlite://$DB?mode=rwc" \
      PAISA_ASSISTANT_MODE=stub \
      PAISA_HOUSEHOLD_ENABLED=false \
      PAISA_DEFAULT_MEMBER_ID=1 \
      RUST_LOG=warn \
      "$ROOT/backend/target/debug/budget-backend"
  ) >"$API_LOG" 2>&1 &
  API_PID=$!
  (
    cd "$ROOT/frontend"
    exec ./node_modules/.bin/vite --host 127.0.0.1
  ) >"$WEB_LOG" 2>&1 &
  WEB_PID=$!

  curl -fsS --retry 30 --retry-connrefused --retry-delay 1 http://127.0.0.1:3000/api/health >/dev/null
  curl -fsS --retry 30 --retry-connrefused --retry-delay 1 http://127.0.0.1:5173/ >/dev/null

  if ! PAISA_E2E_DB="$DB" npx playwright test "$spec" "${PLAYWRIGHT_ARGS[@]}"; then
    KEEP_RUN_DIR=1
    printf 'API log:\n' >&2
    cat "$API_LOG" >&2
    printf 'Disposable failure artifacts: %s\n' "$RUN_DIR" >&2
    exit 1
  fi

  kill "$WEB_PID" "$API_PID" 2>/dev/null || true
  wait "$WEB_PID" "$API_PID" 2>/dev/null || true
  WEB_PID=""
  API_PID=""
  rm -rf "$RUN_DIR"
  RUN_DIR=""
done
