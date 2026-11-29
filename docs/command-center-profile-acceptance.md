# Paisa Command Center — Final P3.1 Acceptance Matrix

**Acceptance date:** 2026-11-29
**Implementation/test commits through:** `7fd175cb1399513191e8e1b5d66e988dab4ee25d`
**Audit source:** [`command-center-profile-audit.md`](command-center-profile-audit.md)

This matrix uses the audit's section names and original baseline line numbers. It does not infer,
renumber, or reassign the baseline numeric items.

## Evidence corrections made during P3.1

- The audit's 118 Rust / 22 frontend counts and audit-table statuses are a historical baseline, not
  final evidence. The README links here for the accepted result; the audit document itself is
  preserved byte-for-byte at baseline commit `4916ca7`.
- The former `34 passed / 10 failed` shared-database browser result is no longer accepted. The normal
  runner now gives every single-member spec a fresh disposable SQLite database, and the household
  runner gives every test a fresh disposable SQLite database. No production reset endpoint was added.
- A new browser API guard found a real clean-signin defect: Overview requested household member names
  before a profile was active, causing a silent `401 GET /api/household/members`. Commit `5456e39`
  gates that request on `currentMember`; the error was fixed rather than allowlisted.
- Supervisory review confirmed that user-selectable transfer labels belong to the Overview
  `TransferForm`, not Command Center draft rows. Commit `7fd175c` removes the overbroad `DraftRow`
  label field, Review picker, draft-specific persistence and draft-label-only test. Overview request
  labels, `labels_json` approval semantics and Transfer Review label chips remain intact.
- An earlier household Assignment Review acceptance test used response mocks. The final test in
  `7fd175c` seeds a real unassigned legacy account into the disposable SQLite database and exercises
  actual GET/propose/reload/confirm requests through the normal UI, including designated-only
  visibility and persisted ownership.
- Stale exact assertions (`Moving…`, broad Reconciled checkbox matching, and exact destination option
  text) were repaired without weakening the behavior checks.
- One sanctioned live OpenRouter smoke passed on 2026-11-29 through the normal browser UI. The
  exact parser accepted the dotenv-provided key, one Prepare click produced one proposal row, and
  reopened member usage retained the exact reported cost `0.00012084 USD`. Physical Android
  keyboard-open layout, 25-row Review/editor reachability, Save round trip, and the approved typed
  composer-to-Review handoff are verified. The user waived completing the dictation-to-Review check;
  OS dictation is not independently verified end to end.

## Label scope determination

The baseline audit contains no explicit Command Center draft-row label requirement:

- **D3, line 49:** “Submit cross-member transfers **directly as a pending request** via the shared
  pending-request write path (with a confirmation banner). Store sender-chosen `labels_json` on
  `transfer_requests` (applied on recipient approval) and hide/disable `Reconciled` for pending
  cross-member requests until posted.” The decision is explicitly scoped to `TransferForm`.
- **P2.2, line 195:** “When a cross-member destination is chosen, disable/hide the **Reconciled**
  checkbox with helper text (*"Reconciled status is set after approval"*) while keeping **Labels**
  enabled.” This is the Overview `TransferForm` bullet.
- **P2.2, line 196:** “Persist optional `labels_json` on `transfer_requests` (migration `014`) and
  apply those labels inside `decide` when approved (`reconciled: false`).”
- **P1.2, line 140:** “Compute `row.transfer_request` server-side on draft load/upsert/assign/proposal
  so cross-member transfers display `"Pending approval after save"` in Review.” This requires a
  pending-status preview, not a draft label picker.
- **P2.3, line 204:** The schema bullet adds `labels_json` to `transfer_requests`; it does not add a
  `DraftRow.labels` field or Review label UI.

Therefore the final tree keeps user-selectable labels on Overview direct requests and removes the
overbroad draft-label addition. Draft pending/amount/balance/receipt/reopen behavior remains covered.

## Matrix

| Audit reference | Actionable behavior | Verified behavior / check | Commit(s) | Result |
| --- | --- | --- | --- | --- |
| §2 lines 26–28; P0.1 lines 91–97 | Server-resolved identity, household reads, owner-scoped writes, enriched permissions | `tests::household::{single_member_default_identity_comes_from_the_server,writes_are_owner_scoped_and_reads_are_household_scoped,state_exposes_member_permissions_and_pending_counts_for_each_viewer}`; household read-only E2E | `68ff42b` | Verified |
| P0.2 lines 100–104 | Verified member required on catalogs, budgets, labels, filters, reports and assignments | `tests::household::every_catalog_budget_filter_report_and_assignment_route_requires_a_member` | `68ff42b` | Verified |
| D1 line 47; P0.3 lines 108–115 | Runtime health discovery, token-first sign-in, profile selection, persisted session, no silent member fallback | `tests::household::runtime_health_and_token_only_discovery_do_not_require_a_member_id`; household clean-browser, expired-session and stale-profile tests | `1cf547e`, `5456e39` | Verified |
| §2 lines 33–34 | Private drafts/prompts/aliases/usage/preferences; designated-only assignment review | `tests::command_center::prompts_and_discard_are_private_and_scoped_to_one_member`; `tests::aliases::*`; `tests::assistant_usage::household_usage_is_member_scoped_and_read_only`; household switch/reload tests | `247488a`, `63afecd`, `fbd85bb`, `ae54637` | Verified |
| §2 lines 35–38; P1.1 lines 123–130 | Sender cancel, receiver approve/decline, pending counts, destination-owner reversal, one approved reversal, legacy reversals | Six `tests::transfer_requests` tests; household pending-count, approval-date, reversal and reopen tests | `85318c3`, `c2130ca`, `ae54637` | Verified |
| §2 line 39; D7 line 53; P1.3 lines 154–165 | Accounts in main navigation, My accounts default, explicit read-only other-member view, designated assignment review, history links | `tests::household::{assignment_requires_designated_member_and_is_atomic,assignment_proposals_validate_existence_ownership_and_viewer}`; real local household GET/propose/reload/confirm E2E with disposable legacy fixture; single-member clutter E2E | `63afecd`, `7fd175c` | Verified |
| Audit table line 68 | Command Center home, pending badge, collapsed histories, Accounts navigation, one error surface | Command Center E2E; household badge tests; `tests::command_center::*`; authoritative error regression | `36d3955`, `63afecd`, `85318c3` | Verified |
| P1.2 line 134 | Member-private aliases resolve locally, including proposed/receiving-only accounts, and can be cleared | `tests::aliases::{aliases_are_private_normalized_and_role_scoped,proposed_aliases_promote_to_created_accounts_and_resolve_future_rows,household_assistant_context_labels_other_accounts_receiving_only}`; household reload/clear/privacy E2E | `247488a`, `ae54637` | Verified |
| P1.2 line 135 | Other-member accounts are receiving-only in assistant context | `tests::aliases::household_assistant_context_labels_other_accounts_receiving_only`; assistant allowlist tests | `247488a` | Verified |
| P1.2 line 137 | Activity kind choices exclude New account; kind changes clear incompatible fields; new-account date remains fixable | `frontend/src/features/command-center/draft.test.ts`; Command Center new-account and draft-transfer browser tests | `ac90f34` | Verified |
| P1.2 line 138 | Date, same-account, category, proposed-link and account-type validation agrees with Save | `tests::command_center::{invalid_dates_categories_proposed_links_and_same_accounts_block_ready_and_save,unresolved_rows_and_stale_revisions_cannot_save}`; draft validation unit/E2E tests | `ac90f34` | Verified |
| P1.2 line 139 | Review assignment and source pickers are writable/selectable; destination picker can receive | Backend assignment-permission test; household My-accounts from/to eligibility and Review E2E | `ac90f34`, `ae54637` | Verified |
| P1.2 line 140 | Cross-member draft rows show Pending approval after save | `tests::command_center::transfer_hints_and_assignment_permissions_match_the_save_path`; combined household batch E2E | `ac90f34`, `ae54637` | Verified |
| P1.2 line 141 | Follow-up proposal preserves issues on untouched incomplete rows | `tests::assistant::follow_up_preserves_issues_on_untouched_incomplete_rows` | `247488a` | Verified |
| P1.2 line 142; D5 line 51 | Current balance reconciles backward to opening balance; projected approval balance; no Amount needed; opening date stays null unless set | `tests::command_center::{current_balance_is_reconciled_backwards_to_an_opening_balance,proposed_destinations_card_metadata_and_null_opening_date_survive_batch_save}`; new-account editor E2E | `ac90f34` | Verified |
| P1.2 line 143 | All account types and card metadata are editable in Review | Command Center new-account editor E2E; proposed/card/null-opening-date backend test | `ac90f34` | Verified |
| P1.4 line 169; D6 line 52 | Receipt View in Ledger filters by durable batch ID, survives reload, has Back to full ledger; account-only receipts open history | `tests::attribution::standalone_and_batch_writes_persist_saver_and_batch_attribution`; single-member and household filtered/account-only receipt E2E | `ee27d05`, `ae54637` | Verified |
| P1.4 line 170 | Receipt shows saver and pending-request loading state | Command Center receipt E2E; combined household receipt E2E | `ee27d05`, `ae54637` | Verified |
| P2.1 line 182; D2 line 48 | Household-default/My-accounts scope on Overview, Ledger and six reports; Budgets stays household-wide | `tests::scoping::{state_ledger_and_reports_scope_values_to_the_selected_member,card_scope_is_enforced_and_budgets_remain_household_wide}`; household distinct report values and Budgets E2E | `fbd85bb`, `ae54637` | Verified |
| P2.1 line 183 | Owner badges and disabled unowned account editing | Household Overview/read-only E2E; `AccountTypeEditor.can_write` guard | `fbd85bb` | Verified |
| P2.1 line 184 | Transaction and transfer-source controls are writable-only, including while Overview shows My accounts | Household E2E asserts transaction/from exclude Member A and to retains approval-required Member A in both scopes | `fbd85bb`, `ae54637` | Verified |
| P2.1 line 185; D6 line 52 | Member-namespaced browser preferences and private saved-filter CRUD | `tests::attribution::saved_filters_are_private_and_cross_member_crud_is_not_found`; household switch/reload preference/filter E2E | `141ca4e`, `fbd85bb`, `ae54637` | Verified |
| P2.2 line 195; D3 line 49 | Other-member To option is approval-labeled; Reconciled is hidden with helper; Labels remain enabled | Household direct-transfer E2E | `c2130ca` | Verified |
| P2.2 line 196; D3 line 49 | Overview direct cross-member requests persist sender-selected labels, do not change balances before approval, and approve atomically as unreconciled labeled legs | `tests::transfer_requests::overview_cross_member_transfer_is_pending_and_approval_applies_labels`; direct household E2E; Transfer Review label chips | `141ca4e`, `c2130ca`, `5456e39` | Verified |
| P1.2 line 140; P2.2 line 196 | Reviewed draft cross-member requests persist amount and pending status, leave balances unchanged before approval, produce a receipt, and survive reopen | `tests::command_center::transfer_hints_and_assignment_permissions_match_the_save_path`; combined household draft/receipt/reopen E2E. Draft rows have no user-selectable label field because the audit does not require one. | `ac90f34`, `ae54637`, `7fd175c` | Verified |
| P2.3 line 204; D6 line 52 | Migration 014 adds saver/batch/filter-owner/request-label fields and Ledger batch filtering | Four `tests::attribution` tests, including legacy migration preservation | `141ca4e` | Verified |
| P2.3 line 205 | Ledger detail displays Saved by member and batch | Single-member and household filtered-receipt Ledger E2E | `ee27d05`, `fbd85bb` | Verified |
| P2.3 line 206 | Non-owned/cross-member details hide Edit/Duplicate/Reconcile/Delete; eligible recipient sees Reverse transfer | `tests::scoping::state_ledger_and_reports_scope_values_to_the_selected_member`; household Ledger and TransferReview reversal E2E | `fbd85bb`, `ae54637` | Verified |
| P2.3 line 207 | EntryEditor account pickers are writable-only | `EntryEditor.tsx` filter plus household read-only/edit E2E | `fbd85bb` | Verified |
| Audit table lines 69–74 | Review, RowEditor, aliases, atomic receipt, transfer review and Accounts baseline gaps | Mapped in the P1.1–P1.4 and P2 rows above; Rust and isolated browser suites pass | `85318c3`–`ae54637` | Verified |
| Audit table lines 75–79 | Exact member usage, assistant privacy/outage behavior, Overview, Ledger, shared catalogs/reports | `tests::assistant::*`, `tests::assistant_usage::*`, `tests::household::*`, `tests::scoping::*`; isolated browser suites; one sanctioned live UI smoke | `68ff42b`–`ae54637` | Verified; Android dictation-to-Review waived |
| §2 line 29 | Mobile/desktop parity, accessible keyboard/focus behavior | Existing keyboard/focus/navigation Playwright tests; physical Chrome keyboard-open composer/Prepare, 25-row Review/Save, and typed handoff evidence below | `36d3955`, `ae54637` | Verified for real soft-keyboard layout and approved typed scope; OS dictation end-to-end unverified |
| §2 line 30 | OpenRouter allowlist/privacy and exact decimal member cost accounting | `tests::assistant::assistant_context_is_an_explicit_allowlist_without_private_transcript`; six `tests::assistant_usage` tests; `formatUsd` unit test; one live UI smoke with exact persisted/API/UI cost `0.00012084 USD` | `4916ca7`, `247488a` | Verified |
| P3.1 line 220 | Integrated two-member token/profile, private state, direct/draft requests, approval/reversal, scope, Budgets, filters/preferences, real assignment review and read-only controls | `./frontend/scripts/household-e2e.sh` — 12/12; `./frontend/scripts/e2e.sh` — 48/48 | `ae54637`, `7fd175c` | Verified |
| P3.1 line 221 | One sanctioned live synthetic OpenRouter UI call and exact usage cost after reopen | One normal UI Prepare click; one provider POST; one accepted proposal row; generation present; pinned model/provider; exact reopened cost `0.00012084 USD`; Member B usage remained zero | — | Verified |
| P3.1 line 222; audit line 80 | Real keyboard visibility, last-row scroll and OS dictation on phone/emulator | Physical Chrome: visualViewport `423.53×843.14` → `423.53×532.16`; Prepare visible at `y=471.40–521.40`; 25-row Review reached the last editor with Save row `y=523.71–568.71` above pinned Save `y=781.14–833.14`; row PUT and draft POST returned 200 and the receipt showed 25 entries. Approved typed handoff used real Android input for `tea Rs 25`; Prepare returned HTTP 200 and one ₹25.00 Review row. | — | Keyboard/layout/Save and typed handoff verified within approved scope; OS dictation end-to-end unverified |
| P3.1 line 226 | Locked Rust, fmt, frontend tests/build, isolated Playwright, zero unexpected API failures | Exact commands and results below; live OpenRouter smoke passed; physical Android layout/Save and typed handoff passed with zero unexpected API 4xx/5xx responses | `5456e39`, `ae54637`, `7fd175c` | Local/live-provider/Android approved-scope criteria pass; OS dictation end-to-end waived/unverified |

## Final local gate

| Command | Expected | Observed |
| --- | --- | --- |
| `cargo fmt --all -- --check` | No formatting drift | Passed |
| `cargo test --locked` | All Rust tests pass | **140 passed, 0 failed** |
| `npm test` | All frontend unit tests pass | **24 passed** |
| `npm run build` | TypeScript and production build pass | Passed |
| `./frontend/scripts/e2e.sh` | Every single-member spec passes in isolation | **48 passed** across 8 specs |
| `./frontend/scripts/household-e2e.sh` | Every household scenario passes in isolation | **12 passed** |
| Physical Android Chrome keyboard/Review/Save and typed handoff | Real device, disposable SQLite, synthetic data, stub assistant | Passed; 25-row receipt; typed `tea Rs 25` produced one ₹25.00 Review row via HTTP 200; zero unexpected API 4xx/5xx responses |
| `git diff --check` | No whitespace errors | Passed |

The Playwright auto fixture records browser API responses with status `>=400`. Tests explicitly mark
deliberately exercised failures through `allowApiError`; the final runs reported **zero unexpected
API 4xx/5xx responses**. Direct API fixture assertions separately require successful responses.

## Real Android mobile evidence

Sanitized observations from the physical-device run through the normal Paisa Chrome entry:

- The run used a disposable new tab, a fresh local SQLite database, synthetic account/draft data and
  `PAISA_ASSISTANT_MODE=stub`. No provider request was made.
- The native keyboard reduced visualViewport height from `843.14` to `532.16` CSS pixels at width
  `423.53`. The composer occupied `y=305.16–427.92`; Prepare occupied `y=471.40–521.40` and remained
  visible and tappable. Android input entered the synthetic prompt and Prepare returned HTTP 200
  with one reviewed stub row.
- Chrome resized only the visualViewport, so the CSS `max-height: 620px` media query remained false;
  the required keyboard-open behavior was verified directly rather than inferred from that query.
- A 25-row Review list reached the last inline editor with the keyboard open. At visualViewport
  `offsetTop=310.98`, the row Save control occupied `y=523.71–568.71` and the pinned draft Save
  occupied `y=781.14–833.14`; both were visible and non-overlapping. The last-row update returned
  HTTP 200, draft Save returned HTTP 200, and the receipt showed **25 entries**.
- The browser API guard observed zero unexpected API 4xx/5xx responses. A Chrome-generated
  `/favicon.ico` 404 was observed and is explicitly classified as **non-API**.
- OS dictation is **not independently verified end to end**. The existing Gboard microphone entered
  “Speak now”, but offline acoustic attempts produced no transcript. A later human native-mic step
  produced a non-empty three-token composer value with recognition drift; the stub returned HTTP
  200 but zero proposal rows. The user explicitly waived completing the dictation-to-Review check
  and approved finishing with typed input.
- Approved typed handoff: the known composer was focused with the native keyboard visible
  (`visualViewport` height `532.16`), its previous synthetic value was replaced using real Android
  `input text`, and the exact stub-valid value `tea Rs 25` matched in memory without printing the
  prior value. Prepare was enabled and reachable, activated once via trusted Chrome touch, and
  `POST /api/draft/prompt` returned HTTP 200 with one observed ₹25.00 Review row. No unexpected API
  statuses were recorded.
- After verification, only the task-created synthetic tab, temporary ADB mappings, disposable host
  processes and temporary artifacts were removed; no personal tab, setting or permission was
  changed.

## Live OpenRouter smoke evidence

Sanitized observations from the single authorized run:

- Exact parser preflight: supported key present after normal backend dotenv parsing; mode `openrouter`;
  pinned model `deepseek/deepseek-v4.1-flash-1017`; default OpenRouter endpoint.
- Normal browser entry point: token/profile sign-in, synthetic household account, one composer Prepare
  click, one `/api/draft/prompt` request, one provider POST, no retry and no provider fallback.
- Acceptance: one reviewed proposal row.
- Persisted metadata: one completed attempt, generation identifier present, pinned model/provider,
  reported cost `0.00012084`.
- Reopened Member A UI and read-only API both showed exact cost `0.00012084 USD`, one completed
  response and one reported cost. A second Member A reopen matched. Member B showed `0 USD` and no
  reported usage.
- Browser API guard: no unexpected 4xx/5xx responses.

No raw provider payload, authorization header, credential value, generation identifier, trace, or
unrelated local data was printed or retained. No second billable request or provider metadata lookup
was made. The exact string above is the app's persisted provider-reported cost matched across
SQLite/API/UI; an independent provider-side metadata comparison was not performed because it was not
needed to close the authorized one-call smoke and could require additional access or requests.

## Assignment Review browser attestation

The final household test `assignment review uses real local GET, propose, reload, and confirm` does
not mock assignment endpoints. It seeds one unassigned legacy account directly into that test's
disposable SQLite database, then uses the normal Accounts UI to verify:

- Member B cannot see Assignment Review;
- designated Member A sees the real GET result and cannot propose member zero;
- propose sends the actual local request and persists the proposed owner;
- reload performs a fresh GET and restores the proposed/selected state;
- confirm sends the actual local request, removes the now-empty review, and persists `owner_member_id`;
- the designated member's switched Member B view lists the account read-only.

The earlier response-mock version was replaced by commit `7fd175c`.

## External prerequisite evidence

Presence-only checks were used; no credential values, `.env` contents, device serials or user data
were read or printed.

| Check | Command | Observed |
| --- | --- | --- |
| Android tools | Authorized adb binary and direct ADB shell | Present; one physical device; no serial printed or retained |
| REA | Not used for this final mobile check | Separate configuration; no REA configuration staged |
| Test-only OpenRouter injection | Exact backend parser/mode probe, presence-only | Process environment key absent; `backend/.env` present; exact parser accepted a non-empty supported key and selected `openrouter` with the pinned model/default endpoint |
| Live OpenRouter smoke | Normal browser UI, one Prepare click, read-only persisted/API/UI checks | One provider POST, one accepted proposal row, generation present, exact reopened cost `0.00012084 USD`, Member B usage zero, no unexpected API errors |

The Android soft-keyboard/layout/Save and approved typed-handoff gate is closed. OS dictation is
not independently verified end to end because the user explicitly waived that remaining check and
approved typed input. The live provider smoke used one authorized request and no retry.
