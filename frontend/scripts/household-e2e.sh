#!/usr/bin/env bash
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
TOKEN="paisa-household-e2e-token"
API_PID=""
WEB_PID=""
RUN_DIR=""
TEST_LIST=""
KEEP_RUN_DIR=0

cleanup() {
  if [[ -n "$WEB_PID" ]]; then kill "$WEB_PID" 2>/dev/null || true; fi
  if [[ -n "$API_PID" ]]; then kill "$API_PID" 2>/dev/null || true; fi
  if [[ -n "$WEB_PID" ]]; then wait "$WEB_PID" 2>/dev/null || true; fi
  if [[ -n "$API_PID" ]]; then wait "$API_PID" 2>/dev/null || true; fi
  if [[ -n "$RUN_DIR" && "$KEEP_RUN_DIR" == "0" ]]; then rm -rf "$RUN_DIR"; fi
  if [[ -n "$TEST_LIST" ]]; then rm -f "$TEST_LIST"; fi
}
trap cleanup EXIT

if curl -fsS http://127.0.0.1:3000/api/health >/dev/null 2>&1; then
  echo "Port 3000 is already serving Paisa; stop it before running the disposable household suite." >&2
  exit 1
fi
if curl -fsS http://127.0.0.1:5173/ >/dev/null 2>&1; then
  echo "Port 5173 is already serving Paisa; stop it before running the disposable household suite." >&2
  exit 1
fi

export PATH="$HOME/.cargo/bin:$PATH"
cargo build --manifest-path "$ROOT/backend/Cargo.toml"
cd "$ROOT/frontend"
TEST_LIST="$(mktemp /tmp/opencode/paisa-household-tests.XXXXXX.json)"
PAISA_E2E_HOUSEHOLD=1 npx playwright test e2e/household-profile.spec.ts --list --reporter=json >"$TEST_LIST"
mapfile -t TEST_TITLES < <(
  node --input-type=module -e '
    import { readFileSync } from "node:fs";
    const report = JSON.parse(readFileSync(process.argv[1], "utf8"));
    const filter = process.env.PAISA_E2E_HOUSEHOLD_GREP ?? "";
    const visit = (suite) => {
      for (const child of suite.suites ?? []) visit(child);
      for (const spec of suite.specs ?? []) {
        if (!filter || spec.title.includes(filter)) console.log(spec.title);
      }
    };
    for (const suite of report.suites) visit(suite);
  ' "$TEST_LIST"
)
if [[ ${#TEST_TITLES[@]} -eq 0 ]]; then
  echo "No household tests matched the requested filter." >&2
  exit 1
fi

for title in "${TEST_TITLES[@]}"; do
  RUN_DIR="$(mktemp -d /tmp/opencode/paisa-household-e2e.XXXXXX)"
  DB="$RUN_DIR/paisa.db"
  API_LOG="$RUN_DIR/api.log"
  WEB_LOG="$RUN_DIR/web.log"
  GREP="$(node -e 'const value = process.argv[1]; console.log(value.replace(/[.*+?^${}()|[\]\\]/g, "\\$&"))' "$title")"
  printf 'Running %s\n' "$title"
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

  if ! PAISA_E2E_HOUSEHOLD=1 PAISA_E2E_HOUSEHOLD_TOKEN="$TOKEN" PAISA_E2E_DB="$DB" \
    npx playwright test e2e/household-profile.spec.ts --grep "$GREP"; then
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
