#!/usr/bin/env bash
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
RUN_DIR="$(mktemp -d /tmp/opencode/paisa-household-e2e.XXXXXX)"
DB="$RUN_DIR/paisa.db"
API_LOG="/tmp/opencode/paisa-household-e2e-api.log"
WEB_LOG="/tmp/opencode/paisa-household-e2e-web.log"
TOKEN="paisa-household-e2e-token"
API_PID=""
WEB_PID=""

cleanup() {
  if [[ -n "$API_PID" ]]; then kill "$API_PID" 2>/dev/null || true; fi
  if [[ -n "$WEB_PID" ]]; then kill "$WEB_PID" 2>/dev/null || true; fi
  if [[ -n "$API_PID" ]]; then wait "$API_PID" 2>/dev/null || true; fi
  if [[ -n "$WEB_PID" ]]; then wait "$WEB_PID" 2>/dev/null || true; fi
  rm -rf "$RUN_DIR"
  rm -f "$API_LOG" "$WEB_LOG"
}
trap cleanup EXIT

if curl -fsS http://127.0.0.1:3000/api/health >/dev/null 2>&1; then
  echo "Port 3000 is already serving Paisa; stop it before running the disposable household suite." >&2
  exit 1
fi

export PATH="$HOME/.cargo/bin:$PATH"
cargo build --manifest-path "$ROOT/backend/Cargo.toml"
(
  cd "$RUN_DIR"
  exec env \
    -u OPENROUTER_API_KEY \
    -u OPENROUTER_MODEL \
    -u OPENROUTER_URL \
    -u PAISA_DEFAULT_MEMBER_ID \
    DATABASE_URL="sqlite://$DB?mode=rwc" \
    PAISA_PORT=3000 \
    PAISA_HOUSEHOLD_ENABLED=true \
    PAISA_MEMBER_TOKEN="$TOKEN" \
    PAISA_ASSISTANT_MODE=stub \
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

cd "$ROOT/frontend"
PAISA_E2E_HOUSEHOLD=1 PAISA_E2E_HOUSEHOLD_TOKEN="$TOKEN" npx playwright test e2e/household-profile.spec.ts
