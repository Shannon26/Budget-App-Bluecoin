# Paisa Command Center — Profile Audit & Implementation Plan

**Audit date:** 2026-11-28  
**Scope:** Full Command Center profile/household behavior across all Command Center screens, shared navigation, dialogs/editors, existing app screens (`Overview`, `Ledger`, `Categories`, `Labels`, `Budgets`, `Reports`), and backend API/store boundaries.

---

## 1. Current State Summary

Command Center’s intended **household member profile** (a two-member household model where each member owns private drafts, prompt history, personal account nicknames, assistant cost history, and write-owned accounts, while sharing household read access and using approval-gated cross-member transfers) is **enforced on the backend for core Command Center, account, transaction, and transfer routes**, yet **inconsistently surfaced, defaulted off, and partially broken across the UI and non–Command Center endpoints**.

Out of the box (`backend/.env` configures `OPENROUTER_API_KEY` only; `PAISA_HOUSEHOLD_ENABLED` and `VITE_PAISA_HOUSEHOLD_ENABLED` are unset), all requests resolve to `default_member_id = 1` (`Member A`, designated), and the frontend provides **no active member badge, profile switcher, or token sign-in UI**—relying on a build-time flag plus manual `localStorage` entries (`paisa.memberId`, `paisa.memberToken`). Several profile features are incomplete end-to-end: personal nicknames (`member_aliases`) are written to SQLite but never read; `/api/state` omits current member identity, ownership, and `can_write` flags so **Overview**, **Ledger**, **Review**, and **EntryEditor** expose other members’ accounts and disallowed mutations; **Review** omits `transfer_request` preview labels and backward-reconciled current-balance previews; **Transfers to review** counts historical non-pending requests in its badge and exposes **Reverse this transfer** to the wrong member; and non–Command Center endpoints (categories, budgets, labels, filters, reports) bypass the `MemberId` authentication boundary.

---

## 2. Intended Behavior & Resolved Design Decisions

### Reference Specifications
- [command-center-plan.md](command-center-plan.md)
- [command-center-implementation-plan.md](command-center-implementation-plan.md)
- [command-center-api-contract.md](command-center-api-contract.md)
- [command-center-openrouter.md](command-center-openrouter.md)
- [README.md](../README.md)

### Shared Behavior Across the Command Center & App
- **Trusted server identity**: Every request resolves `MemberId(i64)` on the server (`backend/src/models/identity.rs`, `backend/src/app.rs`). When `PAISA_HOUSEHOLD_ENABLED` is enabled, requests require `x-paisa-member` and `x-paisa-member-token`.
- **Household-wide read visibility**: Both members (`Member A`, `Member B` seeded in `backend/migrations/010_household.sql`) can read all saved accounts, balances, ledger entries, reports, categories, labels, and budgets.
- **Owner-scoped writes**: Account creation assigns `owner_member_id` to the creator. Writes (account metadata edits, transactions, same-owner transfers, batch saves) are restricted to accounts owned by the active member across both Command Center and ordinary APIs.
- **Mobile-first + desktop parity**: Command Center is the default home screen; phone (`<= 720px`) and desktop share the same review order, accessible labels, non-color issue indicators, focus restoration, and pinned **Save** bar.
- **OpenRouter privacy & exact cost accounting**: Outbound prompts send only an explicit allowlist (never ledger history, balances, prompt history, or attribution headers). Assistant costs record exact OpenRouter `usage.cost` decimal USD strings per member.

### Role-, Screen-, and Feature-Specific Behavior
- **Private per-member state**: Active drafts, draft rows, prompt history, personal account nicknames (`member_aliases`), assistant usage history, and member UI preferences belong strictly to the active member.
- **Designated member (`Member A`, `is_designated = true`) vs. ordinary member (`Member B`, `is_designated = false`)**: Only the designated member can access **Assignment review** to propose and atomically confirm ownership of legacy unassigned accounts; confirmed ownership is immutable in v1.
- **Transfer sender vs. receiver**:
  - Sender (source account owner) creates cross-member requests and can **Cancel** while pending.
  - Receiver (destination account owner) sees pending incoming badge counts and can **Approve** or **Decline** as submitted.
  - Only the current owner of a posted cross-member transfer’s **destination** account (the reversal’s sending account) can initiate a **Reverse** request; at most one approved reversal may exist.
- **Accounts view**: **My accounts** is the default editable view; switching to the other member enters an explicit read-only view.

### Resolved Product & Design Decisions

All product, architecture, and edge-case branches were confirmed before implementation:

| # | Decision Area | Confirmed Resolution |
| --- | --- | --- |
| D1 | **Profile switching & runtime discovery** | Expose `household_enabled` in unauthenticated `GET /api/health`; remove silent Member 1 / build-env auto-fallback when household mode is enabled. Gate the in-app **Profile / Sign-in modal** on entering the household token first, then fetch `/api/household/members` so the user picks `Member A` or `Member B` (persisted in `paisa.memberId` and `paisa.memberToken`). |
| D2 | **Default scope across screens** | **Overview**, **Ledger**, and **Reports** show **household totals by default** with **owner badges** and a **"My accounts" / "All household"** toggle. **Budgets** stays household-wide (shared monthly limits against household spending). **Saved Filters** become private per member (`member_id`, owner-scoped CRUD). |
| D3 | **Manual cross-member transfers (`TransferForm`)** | Submit cross-member transfers **directly as a pending request** via the shared pending-request write path (with a confirmation banner). Store sender-chosen `labels_json` on `transfer_requests` (applied on recipient approval) and hide/disable `Reconciled` for pending cross-member requests until posted. |
| D4 | **Assistant context & personal nicknames (`member_aliases`)** | Include other members’ saved account names **labeled as receiving-only for transfers** in `draft_context`. Allow personal `member_aliases` for own accounts and (for transfer destinations only) other members’ accounts; resolve aliases locally in `apply_proposal` and `save_reviewed` without sending raw alias strings to OpenRouter, and add a personal alias management/clear list. |
| D5 | **New account `opening_date` default** | Leave `opening_date` **`null` unless explicitly provided** by the user; use `row.date` only for draft grouping and associated activity. |
| D6 | **Batch attribution & Receipt deep-linking** | Add **migration `014`** for `source_batch_id` and `saved_by_member_id` on `entries`, `transfers`, and `accounts` (plus `member_id` on `saved_filters` and `labels_json` on `transfer_requests`), and namespace UI `localStorage` preferences per member. **View in Ledger** filters Ledger by `source_batch_id` (with a `"Showing batch <id> · Back to full ledger"` banner), or opens account history / Accounts if a batch created only accounts. |
| D7 | **Accounts screen & Assignment Review** | Promote **Accounts** to main navigation; render **Assignment review** only to the designated member when unassigned accounts exist (locking/separating confirmed accounts once `0` unassigned remain), and hide household switcher/assignment clutter when `PAISA_HOUSEHOLD_ENABLED=false`. |

---

## 3. Current Implementation Audit

### Verification Basis
> The counts and audit-table statuses below are the historical 2026-11-28 baseline, not the final acceptance result. The line-referenced final matrix is in [command-center-profile-acceptance.md](command-center-profile-acceptance.md).

- **Automated unit/integration tests run in this session**: `cargo test --locked` (**118 passed, 0 failed**) and `npm test` (**22 passed, 0 failed** across `accountClassification.test.ts`, `money.test.ts`, `draft.test.ts`).
- **Live running app verification**: Inspected in headless Chromium against disposable SQLite DBs in both **default mode** (`PAISA_ASSISTANT_MODE=stub`, `1280×800` desktop and `390×844` mobile) and **household mode** (`PAISA_HOUSEHOLD_ENABLED=true`, `PAISA_MEMBER_TOKEN=audit-token`, `VITE_PAISA_HOUSEHOLD_ENABLED=true`, `VITE_PAISA_MEMBER_TOKEN=audit-token`, `PAISA_ASSISTANT_MODE=stub`, testing unauthenticated load + Member 1 and Member 2 contexts).

### Audit Table

| Screen / Feature | What Users Should See or Do | Where Accessible Today & What Works | Status | Evidence (Live App vs. Code) | Specific Gap / Verification Blocker |
| --- | --- | --- | --- | --- | --- |
| **Shared Topbar & Member Identity / Switcher** (`frontend/src/App.tsx`, `shared/api.ts`, `backend/src/app.rs`) | See active member profile and role badge; sign in or switch profile when household mode is enabled; consistent server-side `MemberId` resolution. | Topbar shows only `"Paisa · a calmer money ledger"` and `"Local-first · SQLite"`. Header injection works only when `VITE_PAISA_HOUSEHOLD_ENABLED === "true"` via `localStorage` keys. | **Partially implemented** | **Live**: Topbar renders no member/role; unconfigured token causes `401` on `/api/state`, or silently uses Member 1 when `VITE_PAISA_MEMBER_TOKEN` is set. **Code**: `App.tsx:72-84`, `api.ts:39-55`, `app.rs:62-91`. | No active profile badge, sign-in modal, or switcher UI; `AccountsView.tsx:19-27` and `TransferReview.tsx:19-27` duplicate `currentMemberId()` ignoring `household_enabled` and `PAISA_DEFAULT_MEMBER_ID`; `CommandCenter.tsx:35` hardcodes `member_id: 1`; `/api/state` omits current member and household mode status. |
| **Main Navigation & Command Center Home** (`frontend/src/App.tsx`, `CommandCenter.tsx`) | Default home screen with **Log activity**, example placeholder, **Prepare**, **Add manually**, **Add accounts**, **Continue draft**, **Transfers to review** pending-incoming badge, collapsed **Prompt history**, collapsed **Assistant cost history**, and Overview/Accounts links. | Command Center is default tab (`aria-current="page"`). Prompt box, stub **Prepare**, **Add manually**, **Add accounts**, **Continue draft** (survives reload), collapsed **Prompt history**, and collapsed **Assistant cost history** work; `390×844` layout has `0px` horizontal overflow. | **Partially implemented** | **Live**: Verified default landing, placeholder, **Prepare** -> Review, **Continue draft**, `0 USD` cost history, `0px` mobile overflow, and Member 2 draft isolation. **Code**: `CommandCenter.tsx:30-533`, `transfer_requests.rs:234-243`. | **Transfers to review** badge uses `incoming_count`, which counts **all** incoming requests (approved/declined/canceled included), not only `pending` (observed live: remained `1` after Member 2 approved). `Accounts` is buried as a text link (`Accounts →`) instead of main navigation; `CommandCenter` and `App` can show duplicate error banners. |
| **Review Screen & Follow-up (`Add details`, `Prompt history`, `Discard`)** (`Review.tsx`, `draft.ts`, `backend/src/store/drafts.rs`, `backend/src/models/drafts.rs`) | Date-grouped rows with descriptions, amounts, endpoints, explicit non-color issues, multi-row account assignment, `Pending approval after save` labels, **Add details**, collapsed **Prompt history**, pinned **Save**, **Discard**, and focus return. | Date grouping, multi-row checkbox assignment, **Add details**, collapsed **Prompt history**, manual add/remove, **Discard**, pinned **Save**, and `focusRow` work. | **Partially implemented** | **Live**: Confirmed date groups (`Today 2026-11-28`), bulk assign, collapsed **Prompt history**, and cross-member transfer `Member A HDFC → Member B SBI`. **Code**: `Review.tsx:475-675`, `drafts.rs:333-359,489-496`, `models/drafts.rs:81-135`. | 1) Cross-member transfer rows never show `"Pending approval after save"` because `transfer_request` is never computed on draft rows (`Review.tsx:590`). 2) Bulk assign (`Review.tsx:485`, `drafts.rs:339`) includes other members’/unowned/hidden accounts and skips `ensure_account_write`. 3) `apply_proposal` (`drafts.rs:491-495`) wipes `issues` and sets `status = Ready` on untouched incomplete rows. 4) `DraftRow::refresh_issues()` (`models/drafts.rs:81-135`) and `isReadyToSave` (`draft.ts:152`) miss validations enforced on Save (calendar date validity / `date == None`, same-account transfer `account_id == to_account_id`, dangling `proposed_row_id`, invalid `account_type`, and category kind/archive mismatch). |
| **RowEditor Inline Editor** (`Review.tsx:84-362`) | Edit rows with valid kind choices, eligible account & matching category pickers, **Remember this nickname**, all 15 account types, and opening/current-balance preview (including backward calculation and projected post-approval balance). | Inline edit saves manual rows (`manual: true`), links expenses to `New: <account>`, and persists `opening_balance_minor` or `current_balance_minor`. | **Partially implemented** | **Live**: Observed only 6 of 15 account types; entering `current_balance=5000` rendered `"Amount needed"` + `"₹5,000.00 opening balance"` on the row card (though backend saved `opening_balance_minor=524000`); Member 1’s account pickers listed `Member B SBI` for expenses. **Code**: `Review.tsx:41-46,127-292,295-330,549-553`. | 1) **Unsupported/broken `Type` (`kind`) choice & transitions (`Review.tsx:41-46,193-205`)**: `Type` mixes `"New account"` (`new_account`) into the transaction-type dropdown; switching an activity row to `new_account` keeps stale `account_id`/`to_account_id`/`proposed_row_id` (`Review.tsx:161-162`) and hides the `Date` input (`Review.tsx:206`) even though `saveEditor()` (`Review.tsx:127`) still requires `date`; switching `new_account` to an activity kind breaks any dependent row’s `proposed_row_id`. 2) **Unfiltered `Category` dropdown (`Review.tsx:274-290`)**: lists all categories regardless of `kind` (`expense` vs. `income`) or `archived_at` and never clears `categoryValue` when `kind` switches, causing `400 Bad Request` on Save. 3) **Transfer same-account check missing (`Review.tsx:257-273`)**: allows selecting identical sending and receiving accounts (`400` on Save). 4) Account/sending pickers show all `data.accounts` (including other members’, unowned, and hidden accounts). 5) `new_account` card displays `"Amount needed"` (`formatAmount(row.amount_minor)`) and mislabels `current_balance_minor` as `"opening balance"` with no backward calculation or post-approval projected balance preview. 6) Only 6 of 15 `account_type` values shown (`Review.tsx:298-308`); missing credit-card metadata inputs (`credit_limit_minor`, `cutoff_day`, `due_day`); transfer `to_account` cannot target a `proposed_row_id`. |
| **Personal Account Nicknames (`Remember this nickname`)** (`Review.tsx:102-115`, `drafts.rs:363-397`) | After confirming an account match, member can save a personal nickname; remembered aliases resolve future prompts/drafts for that member only. | `POST /api/draft/remember-alias` writes to `member_aliases`; button renders in `RowEditor` when `row.account_name` is non-empty and an existing account is chosen. | **Partially implemented** | **Live**: Button absent on manual/stub rows without `account_name`. **Code**: `011_drafts.sql:43-51`, `drafts.rs:363-397`. | **`member_aliases` is write-only**: nothing in `draft_context`, `apply_proposal`, `save_reviewed`, or `load_draft` reads `member_aliases`. Also hidden for `proposed_row_id` accounts in `Review.tsx:104`, and `save_reviewed` never promotes `proposed_row_id` aliases to created `account_id`s. |
| **Atomic Batch Save & Receipt** (`Receipt.tsx`, `drafts.rs:574-931`) | Atomic commit of new accounts, entries, same-owner transfers, and pending cross-member requests; idempotent retry; receipt with counts, pending requests, **View in Ledger** link to saved activity, and **Start a new draft**. | Atomic `BEGIN IMMEDIATE` commit, backward current-balance calculation, idempotent `(member_id, revision)` replay, rollback on failure, and receipt summary work. | **Partially implemented** | **Live**: Verified `Saved 1 account, 1 entry, 0 transfers`, batch `1:5`, backward opening `₹5,240.00`, and separate `Request #1`; clicking **View in Ledger** opened unfiltered Ledger (`searchValue: ""`). **Tests**: `command_center.rs` passed. | 1) **View in Ledger** ignores `receipt.entry_ids[0]` (`App.tsx:224`) instead of navigating/filtering to saved entries/transfers/accounts. 2) `Receipt` has no loading indicator while fetching `api.transferRequests()`. 3) No `source_batch_id` / `saved_by_member_id` columns on `entries`/`transfers`/`accounts` and no endpoint to view past batch receipts. |
| **Transfers to Review & Cross-Member Reversals** (`TransferReview.tsx`, `transfer_requests.rs`) | Incoming/outgoing lists with sender/recipient, endpoints, amount, effective date, approval date, status; **Approve**/**Decline** (receiver only), **Cancel** (sender only), and **Reverse** (reversal sender only, max 1 approved reversal). | Incoming **Approve**/**Decline** and outgoing **Cancel** work atomically; approved transfer posts 2 legs under `requested_date`; backend enforces all role/status/reversal invariants. | **Partially implemented** | **Live**: Member 2 approved `Request #1` (balances updated `₹4,760` / `₹1,240`). **Bug observed live**: Member 1 (sender) still saw **Reverse this transfer** and clicking it returned `409 POST /api/transfers/1/reverse`. **Tests**: `transfer_requests.rs` passed. | 1) **Reverse this transfer** shown to original sender (always `409`) and remains visible after an approved reversal already exists. 2) Approval date (`decided_at`) omitted from UI (`TransferReview.tsx:202`). 3) Section headers `Incoming (N)` / badge count historical decided items. 4) Legacy transfers that became cross-member after assignment have no `transfer_requests` row and do not appear for reversal. |
| **Command Center Accounts & Assignment Review** (`AccountsView.tsx`, `household.rs`) | **My accounts** default (editable), explicit other-member switch (read-only), and designated-member **Assignment review** (propose + confirm unassigned legacy accounts; immutable once confirmed). | Switching `My accounts` vs. other member works; backend restricts `confirm_assignments` to designated member atomically and blocks reassigning owned accounts. | **Partially implemented** | **Live**: Member 2 saw `Member B SBI (EDITABLE)` by default and `Member A HDFC (READ-ONLY)` with banner on switch; no Assignment review shown to Member 2. **Bugs observed live**: Unauthenticated load fell back to `"Owner: Member A · designated member"`; Assignment review listed already-owned `Audit Cash` and stayed visible while viewing Member B. **Tests**: `household.rs` passed. | 1) `AccountsView` lists already-confirmed accounts in Assignment review with active controls (fails with `409` on confirm; `propose_assignments` lacks already-owned guard and `member_exists` 401 check). 2) Choosing `Unassigned` (`""`) maps to `owner_member_id: 0`. 3) On `401`, `fallbackView` fakes ownership/write flags from `/api/state`. 4) No **View history →** link from `AccountsView` cards. |
| **Assistant Cost History** (`CommandCenter.tsx:481-518`, `assistant_usage.rs`) | Collapsed section showing exact member-scoped all-time USD total and per-day reported/zero/missing counts from OpenRouter `usage.cost`. | `GET /api/assistant/usage` enforces `MemberId`, deduplicates submission/generation IDs, sums exact `Decimal` strings; UI renders collapsed summary and per-day breakdown. | **Implemented** (mock/stub verified; live OpenRouter **Unverified**) | **Live**: Observed collapsed `Assistant cost history` showing `0 USD`. **Tests**: `assistant_usage.rs` (6 tests) and `draft.test.ts` (`formatUsd`) passed. | Backend + UI matches spec in mock/stub tests; real OpenRouter `usage.cost` response parsing is unverified against live upstream network. |
| **OpenRouter Draft Assistant** (`assistant.rs`, `routes/drafts.rs:14-83`) | Pinned DeepSeek/Sail-Research JSON-schema call with strict allowlist, zero attribution headers, retry idempotency, follow-up preservation of manual edits, and graceful outage recovery. | `PAISA_ASSISTANT_MODE=stub` works live; mock HTTP tests verify pinned route, allowlist, header omission, cost capture, and outage fallback; failed prompt retains composer text. | **Partially implemented** (live OpenRouter **Unverified**) | **Live**: Stub prepared `Lunch` row; `command-center.spec.ts` covers failed-prompt retention. **Tests**: `assistant.rs` & `assistant_usage.rs` passed. **Code**: `drafts.rs:489-496,1016-1030`. | 1) `draft_context` hides other members’ account names in household mode (blocks natural-language cross-member transfer prompts). 2) `apply_proposal` wipes `issues` on untouched manual rows. 3) `member_aliases` unused. 4) **Unverified**: live OpenRouter API call with `OPENROUTER_API_KEY` (requires network run with synthetic prompts). |
| **Overview (`Accounts`, `AccountForm`, `AccountTypeEditor`, `TransactionForm`, `TransferForm`)** (`Overview.tsx`, `useOverviewForms.ts`) | Show household totals + owner badges + `"My accounts"`/`"All household"` toggle; scope edit/transaction/transfer-source controls to owned accounts; submit cross-member transfers as pending requests. | Backend `POST /api/accounts` sets `owner_member_id`; `PUT /api/accounts/:id`, `POST /api/transactions`, `POST /api/transfers` enforce ownership on server. | **Partially implemented** | **Live**: Member 2’s Overview displayed `Member A HDFC` with active **Edit account** button and listed `Member A HDFC · INR` in **Record income or expense** dropdown. **Code**: `Overview.tsx:126-221`, `TransactionForm.tsx:24`, `TransferForm.tsx:13`. | 1) No owner badges or `"My accounts"`/`"All household"` toggle. 2) Active **Edit account** shown on read-only/unowned accounts (fails `409` on save). 3) `TransactionForm` & `TransferForm` (`From`) allow picking unowned/other-member accounts. 4) Cross-member transfers in `TransferForm` fail with `409` instead of submitting a pending request. 5) `localStorage` preferences shared across profiles. |
| **Ledger & Entry Detail / `EntryEditor` Modal** (`Ledger.tsx`, `EntryEditor.tsx`) | Household-visible ledger with owner/batch attribution, scope toggle, read-only enforcement on non-owned/cross-member items, and **Reverse transfer** entry point on eligible posted cross-member transfers. | Backend enforces household membership on `/api/ledger`, `/api/ledger/export`, `/api/accounts/:id/history`, `/api/transactions/:id*`, `/api/transfers/:id*`. | **Partially implemented** | **Live**: Member 2 opened the cross-member transfer in Ledger and saw active **Edit**, **Duplicate**, **Mark reconciled**, and **Delete** buttons with no **Reverse** button. **Code**: `Ledger.tsx:850-863`, `EntryEditor.tsx:166-216`. | 1) No owner chip, scope toggle, or batch/member attribution on rows or detail modal. 2) Active **Edit / Duplicate / Mark reconciled / Delete** buttons shown on other members’ entries and posted cross-member transfers. 3) `EntryEditor` account dropdown includes non-owned accounts. 4) Missing **Reverse transfer** action in detail modal. |
| **Shared Catalogs, Budgets, Filters & Reports** (`budgets.rs`, `categories.rs`, `labels.rs`, `filters.rs`, `reports.rs`) | Household-authenticated access (`401` without verified member when `household_enabled = true`) and owner/scope-aware filtering where applicable. | All screens function normally for authenticated users. | **Partially implemented** | **Live**: With `PAISA_HOUSEHOLD_ENABLED=true`, unauthenticated `GET /api/category-budgets`, `GET /api/categories`, and `GET /api/reports/net-earnings` returned **HTTP 200** while `GET /api/state` returned **HTTP 401**. | Security boundary gap: `budgets.rs`, `categories.rs`, `labels.rs`, `filters.rs`, and `reports.rs` do not extract `MemberId` or check `member_exists`; `saved_filters` are global rather than member-scoped; Reports lack `"My accounts"`/`"All household"` filter toggle. |
| **Mobile Soft Keyboard & OS Dictation UX** (`responsive.css:115-254`) | Composer/Prepare usable with on-screen keyboard open; last Review row scrolls above pinned Save; dictation works. | `390×844` layout renders with `0px` overflow; `@media (max-height: 620px)` rules exist in CSS. | **Unverified** (layout verified; keyboard/dictation **Unverified**) | **Live**: Verified `390×844` bounding boxes and `0px` overflow in headless Chromium. **Code**: `responsive.css:241-253`. | Blocked in headless Chromium: requires testing on a physical phone or Android emulator with soft keyboard active (`max-height: 620px`) and OS keyboard dictation. |
| **Full Legacy E2E Regression Suite** (`frontend/scripts/e2e.sh`) | Existing non-CC browser tests continue passing without regressions. | `cargo test` (118) and `npm test` (22) passed; targeted live Playwright flows passed. | **Unverified** | **Code**: `README.md:430-434` notes 34 passed / 10 pre-existing shared-DB failures. | Full `./frontend/scripts/e2e.sh` run was not executed in this session (targeted Playwright verification scripts were run instead). Needs isolated per-spec DB or full `e2e.sh` run to confirm exact pass/fail baseline. |

---

## 4. Prioritized Implementation Plan

### Phase 0 — Shared Foundations (Resolves Cross-Screen Profile Gaps)

#### P0.1: Shared Member Context & Enriched State/Ledger Contracts
- **Change required**:
  - Backend: Add `current_member: Member`, `household_enabled: bool`, and `pending_incoming_requests: usize` to `StateResponse` (and/or `GET /api/household/me`). Add `owner_member_id: Option<i64>` and `can_write: bool` to `AccountWithBalance`, and `can_write: bool`, `is_cross_member: bool`, `can_reverse: bool`, and `already_reversed: bool` (plus optional `source_batch_id` / `saved_by_member_id` from P2.3) to `LedgerEntry`.
  - Frontend: Add a shared `MemberContext` / state in `App.tsx` driven by the server response; remove duplicated `currentMemberId()` functions in `AccountsView.tsx` and `TransferReview.tsx` and the hardcoded `member_id: 1` in `CommandCenter.tsx`.
- **Files**: `backend/src/models/{state.rs,accounts.rs,ledger.rs}`, `backend/src/store/{mod.rs,ledger.rs,household.rs}`, `backend/src/routes/system.rs`, `frontend/src/{App.tsx,shared/types.ts,shared/api.ts}`, `frontend/src/features/command-center/{CommandCenter.tsx,AccountsView.tsx,TransferReview.tsx}`.
- **Dependencies**: None.
- **Acceptance criteria**:
  - Changing `PAISA_DEFAULT_MEMBER_ID=2` (household off) or `x-paisa-member: 2` (household on) immediately causes all screens to reflect `Member B` without reading `localStorage` directly.
  - `AccountWithBalance.can_write` matches `Store::ensure_account_write` across owned, other-member, and unassigned accounts.

#### P0.2: Enforce `MemberId` Across All Remaining Backend Routes
- **Change required**: Add `member: MemberId` extraction and `member_exists` validation (when `household_enabled == true`) to all handlers in `budgets.rs`, `categories.rs`, `labels.rs`, `filters.rs`, and `reports.rs`, plus `member_exists` `401` check in `propose_assignments` / `confirm_assignments`.
- **Files**: `backend/src/routes/{budgets.rs,categories.rs,labels.rs,filters.rs,reports.rs,household.rs}`, `backend/src/tests/household.rs`.
- **Dependencies**: None.
- **Acceptance criteria**:
  - With `PAISA_HOUSEHOLD_ENABLED=true`, unauthenticated requests to `/api/categories`, `/api/category-budgets`, `/api/overall-budget`, `/api/labels`, `/api/filters`, `/api/reports/*`, and `/api/household/assignments/*` return `401 Unauthorized`.

#### P0.3: Topbar Profile Badge & Runtime Token-First Sign-In / Switcher Modal (D1)
- **Change required**:
  - Backend: Extend unauthenticated `GET /api/health` ([system.rs](../backend/src/routes/system.rs)) to return `{ "status": "ok", "household_enabled": bool }` so the frontend detects household mode at runtime without relying on build-time `VITE_PAISA_HOUSEHOLD_ENABLED`. Allow `/api/household/members` to validate the shared token for profile discovery during sign-in.
  - Frontend: Display active member name (and `Designated` badge when `is_designated`) in `App.tsx` topbar, with a **Switch profile** action when `household_enabled` is true.
  - Remove silent fallback to `memberId = "1"` and `VITE_PAISA_MEMBER_TOKEN` in `shared/api.ts` when `localStorage` lacks credentials in household mode.
  - On missing credentials or `401 Unauthorized`, present a two-step **Sign in / Select profile** modal: (1) enter/verify the shared household token against `/api/household/members`, then (2) select `Member A` or `Member B` (persisted to `paisa.memberId` / `paisa.memberToken`) and refresh `/api/state`, `/api/draft`, `/api/transfer-requests`, and `/api/assistant/usage`.
- **Files**: `backend/src/routes/{system.rs,household.rs}`, `frontend/src/App.tsx`, `frontend/src/shared/{api.ts,Modal.tsx,types.ts}`, `frontend/src/styles/base.css`.
- **Dependencies**: P0.1.
- **Acceptance criteria**:
  - Opening the app in household mode in a clean browser detects `household_enabled: true` from `/api/health`, opens the token-first profile sign-in modal, fetches member names after valid token entry, and loads the selected member’s draft, badge, and permissions cleanly.

---

### Phase 1 — Command Center Core Fixes

#### P1.1: Fix Pending Transfer Badge, Reversal Role Guard & Legacy Cross-Member Reversals
- **Change required**:
  - Backend (`list_requests` in `backend/src/store/transfer_requests.rs`): Count only `status = 'pending'` in `incoming_count` / `outgoing_count` (or add explicit `pending_incoming_count` / `pending_outgoing_count` fields); include `can_reverse` / `already_reversed` flags and surface legacy posted cross-member transfers (not originating from `transfer_requests`) so they can also be reversed per spec.
  - Frontend (`TransferReview.tsx`): Show **Reverse this transfer** only when `request.recipient_member_id === currentMember.id` (current owner of reversal’s source account) and not already reversed; display `decided_at` (approval/decision date) alongside `decided_by_member_id`; label counts accurately (`Incoming · X pending`).
- **Files**: `backend/src/store/transfer_requests.rs`, `backend/src/models/transfer_requests.rs`, `backend/src/tests/transfer_requests.rs`, `frontend/src/features/command-center/{CommandCenter.tsx,TransferReview.tsx}`, `frontend/src/shared/types.ts`.
- **Dependencies**: P0.1.
- **Acceptance criteria**:
  - Approving or declining the only pending incoming request updates the Command Center **Transfers to review** badge to `0`.
  - Original sender (`Member A`) sees approved transfer details and approval date with no **Reverse this transfer** button; receiver (`Member B`) sees **Reverse this transfer** until one reversal is approved.
  - Legacy cross-member transfers assigned via Ownership Review appear as reversible by the destination owner.

#### P1.2: Wire `member_aliases`, Receiving-Only Assistant Context (D4), & Fix `Review` / `RowEditor` (D5)
- **Change required**:
  - **Personal nicknames (`member_aliases`)**: Load `member_aliases` for `member_id` in `apply_proposal` and `save_reviewed`; resolve matching aliases locally without sending raw alias strings to OpenRouter. Allow aliases for own accounts (all row kinds) and other members’ accounts (transfer destination `to_account` only), and resolve `proposed_row_id` aliases to the newly created `account_id` inside `save_reviewed`. Enable **Remember this nickname** for `proposed_row_id` in `Review.tsx`, and add a personal alias management/clear list (`GET` / `DELETE /api/draft/aliases`) on `Accounts` or `Review`.
  - **Receiving-only assistant context (D4)**: In `draft_context`, include other members’ account names clearly annotated as receiving-only transfer targets (`owner_name` / `read_only` metadata) so OpenRouter can propose cross-member transfers while never assigning them as expense/income/sending accounts.
  - **Review & RowEditor fixes**:
    - **Separate `new_account` from activity `Type` choices & clean kind switching (`Review.tsx:193-205`)**: Do not offer `"New account"` inside the `Type` `<select>` for `expense`/`income`/`transfer` rows (users add accounts via **Add accounts**), and lock `kind` to `"New account"` when editing a `new_account` row (or block switching away while other rows reference its `proposed_row_id`, cleanly clearing incompatible fields on `expense` ↔ `income` ↔ `transfer` switches). Ensure `new_account` rows explicitly clear `account_id`/`to_account_id`/`proposed_row_id`/`category_id` and surface/allow editing `date` (or default/validate cleanly without hiding an unfixable `date` error).
    - **Category, transfer & backend `refresh_issues` validation**: Filter `RowEditor` `Category` dropdown (`Review.tsx:274-290`) to active (`archived_at === null`) categories matching `category.kind === kind`, and reset `categoryValue` when switching between `expense` and `income`. Reject identical sending/receiving accounts on `transfer` rows in `RowEditor` and `DraftRow::refresh_issues()` (`models/drafts.rs`). Update `DraftRow::refresh_issues()` and `draft.ts` `isReadyToSave` to check `date` presence/validity, dangling `proposed_row_id`, `account_type` validity against `ACCOUNT_TYPES`, and `category_id` compatibility so rows never appear `Ready` and then fail on Save.
    - Filter `Review` bulk assign and `RowEditor` `Account` / `Sending account` dropdowns to `can_write && isAccountSelectable` (+ `proposedAccounts`), and enforce `ensure_account_write` in `store::assign_account`.
    - Compute `row.transfer_request` server-side on draft load/upsert/assign/proposal so cross-member transfers display `"Pending approval after save"` in Review.
    - Fix `apply_proposal` (`drafts.rs:491-495`) to call `row.refresh_issues()` instead of clearing issues on unedited incomplete rows.
    - Fix `new_account` card rendering (`Review.tsx:549-553`): omit `"Amount needed"`, show stated `opening_balance_minor` vs. stated `current_balance_minor` with live backward-reconciled opening balance preview and (when affected by a pending cross-member transfer) separate **balance when saved** and **projected balance after approval**.
    - Populate `RowEditor` account types from `data.account_types` (all 15 types via `AccountTypeSelect`), add credit-card metadata inputs (`credit_limit_minor`, `cutoff_day`, `due_day`), and keep `opening_date` **`null` unless explicitly provided** (D5) in `save_reviewed`.
- **Files**: `backend/src/store/drafts.rs`, `backend/src/routes/drafts.rs`, `backend/src/models/{drafts.rs,assistant.rs}`, `backend/src/assistant.rs`, `backend/src/tests/{command_center.rs,assistant.rs}`, `frontend/src/features/command-center/{Review.tsx,AccountsView.tsx,draft.ts,draft.test.ts}`.
- **Dependencies**: P0.1.
- **Acceptance criteria**:
  - Personal nicknames saved by Member A (including for a `proposed_row_id` or receiving-only cross-member account) resolve future prompts/saves for Member A only, never leak to OpenRouter, and can be cleared/removed by Member A.
  - Activity rows in `RowEditor` only offer `Expense` / `Income` / `Transfer` (never `New account`), filter `Category` to active matching-kind categories, reject same-account transfers inline, and validate all Save invariants before **Save** is enabled.
  - Natural-language cross-member transfers resolve recipient account names and show `"Pending approval after save"` in Review before Save.
  - `new_account` rows with `current_balance = ₹5,000` and a ₹200 expense preview `"Current ₹5,000.00 → Opening ₹5,200.00"` with no `"Amount needed"` text, use all 15 `ACCOUNT_TYPES`, and save with `opening_date: null` unless explicitly set.

#### P1.3: Promote `Accounts` & Fix Assignment Review Edge Cases (D7)
- **Change required**:
  - Backend (`household.rs`): Reject `propose_assignments` for already-owned accounts (`409 Conflict`), validate account existence (`404 NotFound`), and pass `state.identity.household_enabled` into `self.assignments(viewer, enforce)`.
  - Frontend (`AccountsView.tsx` & `App.tsx`):
    - Promote **Accounts** to main navigation in `App.tsx`.
    - When `household_enabled === false`, hide the other-member dropdown and **Assignment review** UI so single-member installs stay uncluttered.
    - Remove fake `fallbackView` on API failure and display an explicit error/sign-in notice.
    - Render **Assignment review** only to the designated member on **My accounts** when unassigned accounts exist (`accounts.some(a => a.confirmed_owner_member_id == null)`), locking confirmed accounts into a read-only summary once confirmed; fix `Unassigned` (`""`) selection so it does not emit `owner_member_id: 0`; add **View history →** on account cards.
- **Files**: `backend/src/store/household.rs`, `backend/src/routes/household.rs`, `backend/src/tests/household.rs`, `frontend/src/features/command-center/AccountsView.tsx`, `frontend/src/App.tsx`.
- **Dependencies**: P0.1, P0.2, P0.3.
- **Acceptance criteria**:
  - **Accounts** is directly reachable from the main nav; single-member installs (`household_enabled: false`) show no Member B / Assignment review clutter.
  - Confirmed accounts cannot be proposed or re-selected in Assignment review, and Assignment review hides/collapses once 0 unassigned accounts remain.
  - Viewing Member B’s accounts shows only Member B’s read-only cards and allows jumping to account history.

#### P1.4: `Receipt` Batch-Filtered Deep-Linking & Pending Load State (D6)
- **Change required**:
  - Wire **View in Ledger** in `Receipt.tsx` -> `CommandCenter.tsx` -> `App.tsx` -> `Ledger.tsx` to filter Ledger by `source_batch_id = receipt.batch_id` (showing a `"Showing batch <id> · Back to full ledger"` banner). If a batch created only accounts (`entry_ids.length === 0 && transfer_ids.length === 0 && accounts_created.length > 0`), navigate to the first created account’s history (or `Accounts`).
  - Add a loading indicator in `Receipt.tsx` while fetching `api.transferRequests()` and display the saver’s member name.
- **Files**: `frontend/src/App.tsx`, `frontend/src/features/command-center/{CommandCenter.tsx,Receipt.tsx}`, `frontend/src/features/ledger/Ledger.tsx`.
- **Dependencies**: P0.1, P2.3 (`source_batch_id` filter support).
- **Acceptance criteria**:
  - Clicking **View in Ledger** after saving entries/transfers opens Ledger filtered to `source_batch_id` with a clear `"Back to full ledger"` exit; account-only batches open the new account’s history/Accounts view.

---

### Phase 2 — Legacy Screens Integration & Batch Attribution

#### P2.1: Owner Badges, `"My accounts"` / `"All household"` Scope Toggle, & Member-Scoped Preferences (D2, D6)
- **Change required**:
  - Add a shared **Scope toggle** (`All household` default / `My accounts`) in `Overview.tsx`, `Ledger.tsx`, and Report screens (`NetEarnings`, `ItemsSummary`, `LabelReport`, `BalanceSheet`, `CashFlowTrend`, `CreditCardSummary`), backed by `scope=mine|household` query filtering; keep **Budgets** household-wide.
  - Display owner badges on `Overview` account cards and `Ledger` rows; hide/disable **Edit account** (`AccountTypeEditor.tsx`) when `!account.can_write`.
  - Filter `TransactionForm` and `TransferForm` (`From`) account dropdowns to `isAccountSelectable(a) && a.can_write`.
  - Namespace `useOverviewForms.ts` `localStorage` preferences (`paisa.unnamedTransactionName`, `paisa.transactionClearAfterSave`) by member ID when household mode is enabled; scope `saved_filters` to `member_id` via migration `014` with owner-scoped CRUD.
- **Files**: `backend/migrations/014_attribution_and_preferences.sql`, `backend/src/store/{filters.rs,reports.rs,ledger.rs}`, `frontend/src/features/overview/{Overview.tsx,useOverviewForms.ts}`, `frontend/src/features/accounts/AccountTypeEditor.tsx`, `frontend/src/features/ledger/TransactionForm.tsx`, `frontend/src/features/reports/*.tsx`.
- **Dependencies**: P0.1, P0.2, P2.3.
- **Acceptance criteria**:
  - Toggling **My accounts** vs. **All household** updates Overview, Ledger, and Report totals consistently while Budgets remains household-wide.
  - Saved filters and browser form preferences are isolated per member.
  - Member B never sees an active **Edit account** button on Member A’s account and cannot pick Member A’s account in `TransactionForm`.

#### P2.2: Direct Pending Cross-Member Transfers from Overview `TransferForm` (D3)
- **Change required**:
  - Allow `TransferForm` (`To` dropdown) to select other members’ selectable accounts (labeled `Name (Owner · requires approval)`). When a cross-member destination is chosen, disable/hide the **Reconciled** checkbox with helper text (*"Reconciled status is set after approval"*) while keeping **Labels** enabled.
  - Backend (`routes/transfers.rs` / `store/transfers.rs` + `transfer_requests.rs`): Persist optional `labels_json` on `transfer_requests` (migration `014`) and apply those labels inside `decide` when approved (`reconciled: false`). When `POST /api/transfers` targets another member’s owned account, create a pending `transfer_request` inside `Store::create_request_in` and return `{ pending_request_id, status: "pending" }` instead of `409 Conflict`; `TransferForm` clears inputs, refreshes request badge counts, and announces *"Transfer request #N submitted for <Owner>'s approval."*
- **Files**: `backend/migrations/014_attribution_and_preferences.sql`, `backend/src/routes/transfers.rs`, `backend/src/store/{transfers.rs,transfer_requests.rs}`, `backend/src/models/transfers.rs`, `backend/src/tests/transfer_requests.rs`, `frontend/src/features/transfers/TransferForm.tsx`, `frontend/src/features/overview/useOverviewForms.ts`, `frontend/src/shared/api.ts`.
- **Dependencies**: P0.1, P1.1, P2.3.
- **Acceptance criteria**:
  - Submitting a cross-member transfer with labels in Overview creates a pending `transfer_request` (with Reconciled disabled, zero balance change) and applies the selected labels when the recipient approves it.

#### P2.3: Batch Attribution Schema & Ledger Read-Only / Reversal Controls (D6)
- **Change required**:
  - Add migration `014_attribution_and_preferences.sql` adding nullable `saved_by_member_id` and `source_batch_id` to `entries`, `transfers`, and `accounts` (plus `member_id` on `saved_filters` and `labels_json` on `transfer_requests`), populated by `save_reviewed` and standalone create routes; support `batch_id` filter on `/api/ledger`.
  - Surface `"Saved by <Member> (Batch <id>)"` in `Ledger.tsx` Entry Details modal.
  - In `Ledger.tsx` Entry Details modal, disable/hide **Edit**, **Duplicate**, **Mark reconciled**, and **Delete** when `!selected.can_write` or `selected.is_cross_member`, and render **Reverse transfer** when `selected.can_reverse` is true.
  - Filter `EntryEditor.tsx` account dropdowns to `can_write` accounts only.
- **Files**: `backend/migrations/014_attribution_and_preferences.sql`, `backend/src/store/{drafts.rs,accounts.rs,transactions.rs,transfers.rs,ledger.rs}`, `backend/src/models/ledger.rs`, `frontend/src/features/ledger/{Ledger.tsx,EntryEditor.tsx}`.
- **Dependencies**: P0.1, P1.1.
- **Acceptance criteria**:
  - Saved Command Center entries display their batch ID and saving member in Ledger details and can be filtered by `batch_id`.
  - Member B opening a posted cross-member transfer in Ledger sees **Reverse transfer** (and disabled/hidden Edit/Delete/Reconcile/Duplicate), and clicking **Reverse transfer** submits a pending reversal request.

---

### Phase 3 — Verification & Hardening

#### P3.1: Multi-Member E2E, Live OpenRouter, & Mobile Device Verification
- **Change required**:
  - Expand `frontend/e2e/command-center.spec.ts` (and isolate DB per spec in `frontend/scripts/e2e.sh`) to test two-member household mode end-to-end: `401` sign-in modal, Member A vs. Member B private drafts/nicknames, cross-member transfer from both Command Center and Overview `TransferForm`, approval, single reversal from both `TransferReview` and `Ledger`, `My accounts` vs. `All household` toggle, and read-only enforcement.
  - Run a live OpenRouter smoke check (backend with `OPENROUTER_API_KEY` from `backend/.env` and `PAISA_ASSISTANT_MODE` unset) using synthetic prompts and verify `Assistant cost history` updates with exact `usage.cost`.
  - Verify `@media (max-height: 620px)` keyboard-open layout and OS dictation on a real phone or Android emulator.
- **Files**: `frontend/e2e/command-center.spec.ts`, `frontend/scripts/e2e.sh`, `backend/src/tests/*`.
- **Dependencies**: Phases 0–2.
- **Acceptance criteria**:
  - `cargo test --locked`, `npm test`, `npm run build`, and isolated Playwright E2E suites pass 100% with zero unexpected `4xx`/`5xx` responses; live OpenRouter smoke test and mobile soft-keyboard check pass and are recorded.

---

## 5. Final P3.1 Acceptance Matrix

See [command-center-profile-acceptance.md](command-center-profile-acceptance.md) for the
line-referenced behavior/check/commit matrix, exact final commands, evidence corrections, and the
two external gates that remain unverified. Baseline numeric item assignments are intentionally not
renumbered or inferred in that matrix.
