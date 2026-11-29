# Command Center API contract (implementation reference)

This document pins the shapes that backend and frontend implementation must agree on. It is an
implementation detail of the [implementation plan](command-center-implementation-plan.md).

## Member identity (trusted boundary)

- `AppState` gains `identity: IdentityConfig` and `assistant: AssistantClient`.
- `IdentityConfig { household_enabled: bool, shared_token: Option<String>, default_member_id: i64 }`.
- `MemberId(i64)` is an axum `FromRequestParts<AppState>` extractor.
- When `household_enabled == false` (default, including all legacy tests), every request resolves
  to `default_member_id` and legacy permission checks stay permissive for unowned accounts.
- When enabled, data requests must send `x-paisa-member: <id>` and
  `x-paisa-member-token: <PAISA_MEMBER_TOKEN>`. A missing/invalid token or unknown member is `401`.
- Unauthenticated `GET /api/health` reports `{ status: "ok", household_enabled: bool }`.
- `GET /api/household/members` accepts the shared token without a member id for token-first profile
  discovery. The token alone never grants access to ledger data.
- The shared token remains a deployment-supplied trusted boundary; the frontend provides the
  token-entry and profile-selection flow without embedding build-time credentials.

## Shared DTOs (Rust `models/*`, mirrored in TS `shared/types.ts`)

### Draft

```
DraftRowKind   = "expense" | "income" | "transfer" | "new_account"
DraftRowStatus = "ready" | "needs_input"
DraftSource    = "manual" | "assistant"

DraftRow {
  row_id: string, ordinal: number, kind: DraftRowKind,
  name: string, amount_minor: number | null, date: string | null,       // YYYY-MM-DD
  account_id: number | null, account_name: string | null,
  to_account_id: number | null, to_account_name: string | null,
  to_proposed_row_id: string | null,
  category_id: number | null, note: string,
  status: DraftRowStatus, issues: string[], manual: boolean, source: DraftSource,
  proposed_row_id: string | null,                                       // -> new_account row
  account_type: string | null,
  opening_balance_minor: number | null, current_balance_minor: number | null,
  opening_date: string | null, credit_limit_minor: number | null,
  cutoff_day: number | null, due_day: number | null,
  transfer_request: boolean                                             // server-derived cross-member hint
}

Draft { member_id, revision, local_date, updated_at, rows: DraftRow[], prompts: DraftPrompt[],
        question?: DraftQuestion }
DraftPrompt { submission_id, seq, role, text, created_at }
DraftQuestionKind = "required_field" | "target" | "clarification"
DraftQuestionField = "account" | "amount" | "date" | "description" | "balance"
DraftQuestionTarget { row_id, label, amount_minor?, account_name? }
DraftQuestion { submission_id, kind, field?, text, context?, row_id?, targets: DraftQuestionTarget[],
                pending_text? }

PromptRequest { text, client_prompt_id, local_date?: string, target_row_id?: string,
                question_submission_id?: string }
SaveRequest { revision: number }
AssignAccountRequest { row_ids: string[], account_id: number }
AliasRequest { alias: string, account_id?: number, proposed_row_id?: string,
               target_role?: "source" | "destination" }
MemberAliasView { alias, account_id?, account_name?, proposed_row_id?, owner_member_id? }
DraftResponse { draft, message?: string, clarification?: string, question?: DraftQuestion }
SaveReceipt { batch_id, member_id, revision, accounts_created: number[], entry_ids: number[],
              transfer_ids: number[], pending_request_ids: number[], created_at }
OkResponse { ok: true }
```

### Assistant

```
AssistantRequest { text, local_date, rows: DraftRow[],
                   account_names: {id,name,owner_name?,read_only}[],
                   category_names: {id,name,kind}[] }
AssistantProposal { rows: DraftRow[], edits: {row_id, row: DraftRow}[], message, clarification? }

AssistantUsageDay { date, total_cost_usd, completed_count, reported_count,
                    zero_cost_count, missing_cost_count }
AssistantUsageSummary { member_id, total_cost_usd, completed_count, reported_count,
                        zero_cost_count, missing_cost_count, days: AssistantUsageDay[] }
```

All usage cost fields are exact decimal strings in USD. `reported_count` includes explicit zero;
`missing_cost_count` counts completed responses without a usable reported cost. See
[`command-center-openrouter.md`](command-center-openrouter.md) for routing and accounting rules.

### Transfer requests

```
RequestStatus = "pending" | "approved" | "declined" | "canceled"
TransferRequestRecord { id, source_account_id, source_account_name, destination_account_id,
  destination_account_name, amount_minor, name, note, requested_date, sender_member_id,
  recipient_member_id, status, source_batch_id?, original_transfer_id?, created_at,
  decided_at?, decided_by_member_id?, posted_transfer_id?,
  can_reverse, already_reversed, is_legacy, labels: Label[] }
TransferRequestsResponse { incoming, outgoing, incoming_count, outgoing_count,
                           legacy_posted_transfers }
DecisionResponse { request, posted_transfer_id?: number }
NewTransferRequest (internal) { source_account_id, destination_account_id, amount_minor, name,
  note, requested_date, sender_member_id, recipient_member_id, source_batch_id?, original_transfer_id? }
```

### Household and shared state

```
Health { status: "ok", household_enabled: boolean }
Member { id, name, is_designated }
StateResponse { current_member: Member, household_enabled: boolean,
                pending_incoming_requests: number, accounts, account_types, totals,
                categories, category_totals, saved_filters, labels, entries }
AccountWithBalance { ...Account, balance_minor, owner_member_id: number | null, can_write }
LedgerEntry { ...ledger fields, can_write, is_cross_member,
              saved_by_member_id?, saved_by_member_name?, source_batch_id? }
HouseholdAccountView { owner: Member, accounts: HouseholdAccount[], read_only: boolean }
HouseholdAccount { id, name, account_type, currency, opening_balance_minor, balance_minor,
                   owner_member_id?, can_write }
AssignmentView { can_assign, accounts: AssignmentRow[] }
AssignmentRow { account_id, account_name, current_owner_member_id?, proposed_owner_member_id?,
                confirmed_owner_member_id? }
AssignmentProposals/Confirmations { proposals|assignments: {account_id, owner_member_id}[] }
```

## Endpoints (all under `/api`)

| Method | Path | Response |
| --- | --- | --- |
| GET | `/health` | `Health` (unauthenticated runtime discovery) |
| GET | `/state` | `StateResponse` (saved filters are current-member only) |
| GET | `/ledger?batch_id=` | `LedgerPage` filtered to a durable source batch |
| GET | `/draft` | `Draft` |
| GET | `/assistant/usage` | `AssistantUsageSummary` (resolved member only; read-only) |
| POST | `/draft/prompt` | `DraftResponse` |
| POST | `/draft/rows` | `Draft` |
| PUT | `/draft/rows/:row_id` | `Draft` |
| DELETE | `/draft/rows/:row_id` | `Draft` |
| POST | `/draft/rows/assign-account` | `Draft` |
| POST | `/draft/remember-alias` | `OkResponse` |
| GET | `/draft/aliases` | `MemberAliasView[]` (current member only) |
| DELETE | `/draft/aliases?alias=` | `OkResponse` |
| POST | `/draft/discard` | `OkResponse` |
| POST | `/draft/save` | `SaveReceipt` (idempotent per member+revision) |
| GET | `/transfer-requests` | `TransferRequestsResponse` |
| POST | `/transfer-requests/:id/approve` | `DecisionResponse` |
| POST | `/transfer-requests/:id/decline` | `DecisionResponse` |
| POST | `/transfer-requests/:id/cancel` | `DecisionResponse` |
| POST | `/transfers/:id/reverse` | `TransferRequestRecord` |
| GET | `/household/members` | `Member[]` (shared-token-only bootstrap allowed) |
| GET | `/household/accounts?member_id=` | `HouseholdAccountView` |
| GET | `/household/assignments` | `AssignmentView` |
| POST | `/household/assignments/propose` | `AssignmentView` |
| POST | `/household/assignments/confirm` | `OkResponse` |

Frontend detects household mode from `/api/health`, verifies the token against
`/api/household/members`, then persists the selected `paisa.memberId` / `paisa.memberToken` session.
Data requests send both headers only after a session exists; there is no Member 1 or build-env
fallback. Personal aliases resolve locally before provider serialization; raw nickname catalog
strings are redacted from provider input. Other-member accounts are marked `read_only` and may be
used only as transfer destinations. Batch/saver attribution remains deferred to P2.3.

## Draft follow-up semantics

- Safe account answers and amount corrections are resolved locally before optional provider work and
  reuse `AssistantProposal.edits` keyed by the existing stable `row_id`. They do not create a second
  row, post to the ledger, or create assistant-usage records.
- A correction with multiple plausible items returns a persisted `target` question and changes no
  row. The client can answer naturally or send the returned `target_row_id` together with the
  question's `submission_id`; `pending_text` retains the correction or account answer until that
  safe choice is made.
- A single unresolved item returns a `required_field` question with its stable `row_id`, short
  `text`, and row `context`. `GET /api/draft` returns the same question after reload.
- Explicit additions and unrelated batch proposals continue through the existing assistant path.
  Existing submission idempotency and reviewed-save revision checks remain authoritative.

## Save semantics

- One `BEGIN IMMEDIATE` transaction: validate reviewed revision, insert new accounts, resolve
  account references, write expenses/income/same-owner transfers, add pending cross-member
  requests, persist receipt, clear draft rows/prompts, bump revision. Any failure rolls back.
- A repeated Save with the same member + revision returns the stored receipt and posts nothing.
- Pending requests carry no transfer effect. Approval posts exactly two legs in one transaction
  using the existing `Store::write_transfer` executor-bound helper.
