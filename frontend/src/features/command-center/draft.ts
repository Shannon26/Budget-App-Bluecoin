import { localDateValue } from "../../shared/date";
import { formatMinor, parseMinorUnits } from "../../shared/money";
import type {
  Account,
  AccountTypeDefinition,
  Category,
  DraftPrompt,
  DraftRow,
  DraftRowKind,
  SaveReceipt,
} from "../../shared/types";

export interface DateGroup {
  date: string;
  label: string;
  rows: DraftRow[];
}

/** A full row shape so every write sends the same fields the backend validates. */
export function blankDraftRow(
  kind: DraftRowKind,
  ordinal: number,
  localDate: string,
  rowId: string,
): DraftRow {
  return {
    row_id: rowId,
    ordinal,
    kind,
    name: "",
    amount_minor: null,
    date: localDate,
    account_id: null,
    account_name: null,
    to_account_id: null,
    to_account_name: null,
    to_proposed_row_id: null,
    category_id: null,
    note: "",
    status: "needs_input",
    issues: [],
    manual: true,
    source: "manual",
    proposed_row_id: null,
    account_type: kind === "new_account" ? "cash" : null,
    opening_balance_minor: null,
    current_balance_minor: null,
    opening_date: null,
    credit_limit_minor: null,
    cutoff_day: null,
    due_day: null,
    transfer_request: false,
  };
}

export function nextOrdinal(rows: DraftRow[]): number {
  return rows.reduce((largest, row) => Math.max(largest, row.ordinal), 0) + 1;
}

export function newLocalRowId(prefix = "local"): string {
  const random =
    typeof crypto !== "undefined" && typeof crypto.randomUUID === "function"
      ? crypto.randomUUID()
      : `${Date.now()}-${Math.random().toString(36).slice(2, 10)}`;
  return `${prefix}-${random}`;
}

export function formatGroupDate(date: string, today = localDateValue()): string {
  if (date === today) return "Today";
  const yesterday = new Date(`${today}T12:00:00`);
  yesterday.setDate(yesterday.getDate() - 1);
  if (date === localDateValue(yesterday)) return "Yesterday";
  const parsed = new Date(`${date}T12:00:00`);
  if (Number.isNaN(parsed.getTime())) return date;
  return parsed.toLocaleDateString(undefined, {
    weekday: "short",
    day: "numeric",
    month: "short",
    year: parsed.getFullYear() === new Date().getFullYear() ? undefined : "numeric",
  });
}

export function groupRowsByDate(rows: DraftRow[], fallbackDate: string): DateGroup[] {
  const grouped = new Map<string, DraftRow[]>();
  for (const row of rows) {
    const date = row.date ?? fallbackDate;
    const group = grouped.get(date);
    if (group) group.push(row);
    else grouped.set(date, [row]);
  }
  return [...grouped.entries()]
    .sort(([left], [right]) => left.localeCompare(right))
    .map(([date, groupRows]) => ({
      date,
      label: formatGroupDate(date),
      rows: [...groupRows].sort((left, right) => left.ordinal - right.ordinal),
    }));
}

/** Rows whose account endpoint is still unresolved can share one assignment. */
export function hasUnresolvedAccount(row: DraftRow): boolean {
  if (row.kind === "new_account") return false;
  // A name without a saved id still needs confirmation in review.
  const missingSource = row.account_id === null && row.proposed_row_id === null;
  const missingTarget =
    row.kind === "transfer" && row.to_account_id === null && row.to_proposed_row_id === null;
  return missingSource || missingTarget;
}

export function unresolvedAccountRowIds(rows: DraftRow[]): string[] {
  return rows.filter(hasUnresolvedAccount).map((row) => row.row_id);
}

export function accountLabel(
  row: DraftRow,
  accounts: Account[],
  draftRows: DraftRow[],
  destination = false,
): string {
  const id = destination ? row.to_account_id : row.account_id;
  const name = destination ? row.to_account_name : row.account_name;
  const proposedId = destination ? row.to_proposed_row_id : row.proposed_row_id;
  if (id !== null) {
    const match = accounts.find((account) => account.id === id);
    if (match) return match.name;
    return name || `Account ${id}`;
  }
  if (proposedId) {
    const proposed = draftRows.find((candidate) => candidate.row_id === proposedId);
    return `New: ${proposed?.name?.trim() || "account"}`;
  }
  if (name) return `${name} (needs confirmation)`;
  return destination ? "Choose a receiving account" : "Choose an account";
}

export function amountToInput(minor: number | null): string {
  return minor === null ? "" : (minor / 100).toFixed(2);
}

/** Returns null for empty or invalid input; the editor shows an inline error. */
export function parseAmountInput(raw: string): number | null {
  if (!raw.trim()) return null;
  return parseMinorUnits(raw);
}

export function formatAmount(minor: number | null): string {
  return minor === null ? "Amount needed" : formatMinor(minor);
}

/** The transcript shown in review belongs to the draft owner only. */
export function ownPrompts(prompts: DraftPrompt[]): DraftPrompt[] {
  return prompts.filter((prompt) => prompt.role === "user" || prompt.role === "member");
}

/** Return the model thinking recorded for a specific submission, if any. */
export function assistantThinkingForSubmission(
  prompts: DraftPrompt[],
  submissionId: string,
): string | null {
  const match = prompts.find(
    (prompt) =>
      prompt.submission_id === submissionId &&
      prompt.role === "assistant" &&
      Boolean(prompt.thinking?.trim()),
  );
  return match?.thinking?.trim() || null;
}

/** Return the latest assistant thinking text recorded in the active draft. */
export function latestAssistantThinking(prompts: DraftPrompt[]): string | null {
  for (let index = prompts.length - 1; index >= 0; index -= 1) {
    const prompt = prompts[index];
    if (prompt.role === "assistant" && prompt.thinking?.trim()) {
      return prompt.thinking.trim();
    }
  }
  return null;
}

export function isValidCalendarDate(value: string | null): value is string {
  if (!value || !/^\d{4}-\d{2}-\d{2}$/.test(value)) return false;
  const [year, month, day] = value.split("-").map(Number);
  const date = new Date(Date.UTC(year, month - 1, day));
  return (
    date.getUTCFullYear() === year &&
    date.getUTCMonth() === month - 1 &&
    date.getUTCDate() === day
  );
}

function sameDraftEndpoint(
  leftId: number | null,
  leftProposed: string | null,
  leftName: string | null,
  rightId: number | null,
  rightProposed: string | null,
  rightName: string | null,
): boolean {
  if (leftId !== null && rightId !== null) return leftId === rightId;
  if (leftProposed !== null && rightProposed !== null) return leftProposed === rightProposed;
  return Boolean(
    leftName?.trim() &&
      rightName?.trim() &&
      leftName.trim().toLowerCase() === rightName.trim().toLowerCase(),
  );
}

/** Derived from field values and server catalogs, matching the save validator. */
export function isReadyToSave(
  rows: DraftRow[],
  categories: Category[],
  accountTypes: AccountTypeDefinition[],
): boolean {
  if (rows.length === 0) return false;
  const proposedIds = new Set(
    rows.filter((row) => row.kind === "new_account").map((row) => row.row_id),
  );
  return rows.every((row) => {
    if (!row.name.trim() || !isValidCalendarDate(row.date)) return false;
    if (hasUnresolvedAccount(row)) return false;
    if (row.proposed_row_id && !proposedIds.has(row.proposed_row_id)) return false;
    if (row.kind === "new_account") {
      if (row.opening_balance_minor === null && row.current_balance_minor === null) return false;
      if (row.opening_date !== null && !isValidCalendarDate(row.opening_date)) return false;
      if (
        row.account_type &&
        !accountTypes.some((definition) => definition.value === row.account_type)
      ) return false;
      const hasCardMetadata =
        row.credit_limit_minor !== null || row.cutoff_day !== null || row.due_day !== null;
      if (row.account_type !== "credit_card" && hasCardMetadata) return false;
      if (row.credit_limit_minor !== null && row.credit_limit_minor <= 0) return false;
      if (
        (row.cutoff_day !== null && (row.cutoff_day < 1 || row.cutoff_day > 31)) ||
        (row.due_day !== null && (row.due_day < 1 || row.due_day > 31))
      ) return false;
      return true;
    }
    if (row.amount_minor === null || row.amount_minor <= 0) return false;
    if (row.kind === "transfer") {
      if (row.to_proposed_row_id && !proposedIds.has(row.to_proposed_row_id)) return false;
      if (
        sameDraftEndpoint(
          row.account_id,
          row.proposed_row_id,
          row.account_name,
          row.to_account_id,
          row.to_proposed_row_id,
          row.to_account_name,
        )
      ) return false;
      return true;
    }
    if (row.category_id === null) return true;
    return categories.some(
      (category) =>
        category.id === row.category_id &&
        category.kind === row.kind &&
        category.archived_at === null,
    );
  });
}

function rowUsesAccount(
  row: DraftRow,
  account: DraftRow,
  destination: boolean,
): boolean {
  const proposed = destination ? row.to_proposed_row_id : row.proposed_row_id;
  const name = destination ? row.to_account_name : row.account_name;
  return (
    proposed === account.row_id ||
    Boolean(name?.trim() && name.trim().toLowerCase() === account.name.trim().toLowerCase())
  );
}

/** Integer-paise preview using the same signs and pending-transfer exclusion as Save. */
export function newAccountBalanceLines(row: DraftRow, rows: DraftRow[]): string[] {
  let signedEffect = 0;
  let pendingEffect = 0;
  for (const activity of rows) {
    if (activity.row_id === row.row_id || activity.kind === "new_account") continue;
    const amount = activity.amount_minor ?? 0;
    let effect = 0;
    if (activity.kind === "expense" && rowUsesAccount(activity, row, false)) effect -= amount;
    if (activity.kind === "income" && rowUsesAccount(activity, row, false)) effect += amount;
    if (activity.kind === "transfer") {
      if (rowUsesAccount(activity, row, false)) effect -= amount;
      if (rowUsesAccount(activity, row, true)) effect += amount;
    }
    if (activity.transfer_request) pendingEffect += effect;
    else signedEffect += effect;
  }
  const opening =
    row.opening_balance_minor ??
    (row.current_balance_minor === null ? null : row.current_balance_minor - signedEffect);
  const balanceWhenSaved = opening === null ? null : opening + signedEffect;
  const lines: string[] = [];
  if (row.current_balance_minor !== null && row.opening_balance_minor === null && opening !== null) {
    lines.push(`Current ${formatMinor(row.current_balance_minor)} → Opening ${formatMinor(opening)}`);
  } else if (row.opening_balance_minor !== null && row.current_balance_minor !== null) {
    lines.push(
      `Opening ${formatMinor(row.opening_balance_minor)} · Current ${formatMinor(row.current_balance_minor)}`,
    );
  } else if (opening !== null) {
    lines.push(`Opening ${formatMinor(opening)}`);
  }
  if (balanceWhenSaved !== null && (signedEffect !== 0 || pendingEffect !== 0)) {
    lines.push(`Balance when saved ${formatMinor(balanceWhenSaved)}`);
  }
  if (balanceWhenSaved !== null && pendingEffect !== 0) {
    lines.push(
      `Projected after approval ${formatMinor(balanceWhenSaved + pendingEffect)}`,
    );
  }
  return lines;
}

export function receiptCounts(receipt: SaveReceipt) {
  return {
    accounts: receipt.accounts_created.length,
    entries: receipt.entry_ids.length,
    transfers: receipt.transfer_ids.length,
    pending: receipt.pending_request_ids.length,
  };
}

/** Preserve every reported USD decimal digit; never round through Number. */
export function formatUsd(value: string): string {
  if (!/^\d+(?:\.\d+)?$/.test(value)) return "Unavailable";
  const [whole, fraction = ""] = value.split(".");
  const significant = fraction.replace(/0+$/, "");
  return significant ? `${whole}.${significant}` : whole;
}
