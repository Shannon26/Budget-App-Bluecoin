import { useEffect, useMemo, useRef, useState } from "react";
import { api } from "../../shared/api";
import { formatMinor } from "../../shared/money";
import AccountTypeSelect from "../accounts/AccountTypeSelect";
import { isAccountSelectable } from "../accounts/accountClassification";
import type {
  Account,
  AccountTypeDefinition,
  BudgetState,
  Category,
  Draft,
  DraftRow,
  DraftRowKind,
} from "../../shared/types";
import DraftQuestionPanel from "./DraftQuestionPanel";
import {
  accountLabel,
  amountToInput,
  formatAmount,
  groupRowsByDate,
  hasUnresolvedAccount,
  isReadyToSave,
  isValidCalendarDate,
  newAccountBalanceLines,
  ownPrompts,
  parseAmountInput,
} from "./draft";

interface ReviewProps {
  draft: Draft;
  data: BudgetState;
  busy: boolean;
  error: string | null;
  notice: string | null;
  saveUncertain: boolean;
  onAssign: (rowIds: string[], accountId: number) => Promise<boolean>;
  onReplace: (rowId: string, row: DraftRow) => Promise<boolean>;
  onRemove: (rowId: string) => void;
  onSave: () => void;
  onAddDetails: (
    text: string,
    target?: { targetRowId?: string; questionSubmissionId?: string },
  ) => Promise<boolean>;
  onChooseTarget: (rowId: string) => void;
  onBack: () => void;
  onAddManual: () => void;
  onAddAccounts: () => void;
  onDiscard: () => void;
  onOpenTransfers: () => void;
}

const KIND_LABELS: Record<DraftRowKind, string> = {
  expense: "Expense",
  income: "Income",
  transfer: "Transfer",
  new_account: "New account",
};

const ACTIVITY_KINDS: DraftRowKind[] = ["expense", "income", "transfer"];

function accountSelectValue(row: DraftRow, destination = false): string {
  const proposed = destination ? row.to_proposed_row_id : row.proposed_row_id;
  const id = destination ? row.to_account_id : row.account_id;
  if (id !== null) return String(id);
  return proposed ? `proposed:${proposed}` : "";
}

function accountFields(value: string, destination: boolean): Partial<DraftRow> {
  if (destination) {
    if (!value) return { to_account_id: null, to_account_name: null, to_proposed_row_id: null };
    if (value.startsWith("proposed:")) {
      return {
        to_account_id: null,
        to_account_name: null,
        to_proposed_row_id: value.slice("proposed:".length),
      };
    }
    return { to_account_id: Number(value), to_account_name: null, to_proposed_row_id: null };
  }
  if (!value) {
    return { account_id: null, account_name: null, proposed_row_id: null };
  }
  if (value.startsWith("proposed:")) {
    return {
      account_id: null,
      account_name: null,
      proposed_row_id: value.slice("proposed:".length),
    };
  }
  return { account_id: Number(value), account_name: null, proposed_row_id: null };
}

interface RowEditorProps {
  row: DraftRow;
  accounts: Account[];
  categories: Category[];
  accountTypes: AccountTypeDefinition[];
  draftRows: DraftRow[];
  onSave: (row: DraftRow) => Promise<boolean>;
  onCancel: () => void;
}

/** Inline editor: it uses the same field patterns as the rest of the app and stays on the row. */
function RowEditor({ row, accounts, categories, accountTypes, draftRows, onSave, onCancel }: RowEditorProps) {
  const [name, setName] = useState(row.name);
  const [kind, setKind] = useState<DraftRowKind>(row.kind);
  const [amountText, setAmountText] = useState(amountToInput(row.amount_minor));
  const [date, setDate] = useState(row.date ?? "");
  const [accountValue, setAccountValue] = useState(accountSelectValue(row));
  const [toAccountValue, setToAccountValue] = useState(accountSelectValue(row, true));
  const [categoryValue, setCategoryValue] = useState(
    row.category_id === null ? "" : String(row.category_id),
  );
  const [note, setNote] = useState(row.note);
  const [accountType, setAccountType] = useState(row.account_type ?? "cash");
  const [openingText, setOpeningText] = useState(amountToInput(row.opening_balance_minor));
  const [currentText, setCurrentText] = useState(amountToInput(row.current_balance_minor));
  const [openingDate, setOpeningDate] = useState(row.opening_date ?? "");
  const [creditLimitText, setCreditLimitText] = useState(amountToInput(row.credit_limit_minor));
  const [cutoffDay, setCutoffDay] = useState(row.cutoff_day === null ? "" : String(row.cutoff_day));
  const [dueDay, setDueDay] = useState(row.due_day === null ? "" : String(row.due_day));
  const [formError, setFormError] = useState<string | null>(null);
  const [saving, setSaving] = useState(false);
  const [aliasSaved, setAliasSaved] = useState(false);
  const [destinationAliasSaved, setDestinationAliasSaved] = useState(false);

  const rememberedName = row.account_name?.trim() ?? "";
  const rememberedDestinationName = row.to_account_name?.trim() ?? "";
  const canRememberAlias = rememberedName.length > 0 && accountValue.length > 0;
  const canRememberDestinationAlias =
    kind === "transfer" && rememberedDestinationName.length > 0 && toAccountValue.length > 0;

  async function rememberAlias() {
    if (!canRememberAlias) return;
    setFormError(null);
    try {
      if (accountValue.startsWith("proposed:")) {
        await api.rememberAlias(
          rememberedName,
          undefined,
          accountValue.slice("proposed:".length),
          "source",
        );
      } else {
        await api.rememberAlias(rememberedName, Number(accountValue), undefined, "source");
      }
      setAliasSaved(true);
    } catch (error) {
      setFormError(error instanceof Error ? error.message : "Could not remember that nickname.");
    }
  }

  async function rememberDestinationAlias() {
    if (!canRememberDestinationAlias) return;
    setFormError(null);
    try {
      if (toAccountValue.startsWith("proposed:")) {
        await api.rememberAlias(
          rememberedDestinationName,
          undefined,
          toAccountValue.slice("proposed:".length),
          "destination",
        );
      } else {
        await api.rememberAlias(
          rememberedDestinationName,
          Number(toAccountValue),
          undefined,
          "destination",
        );
      }
      setDestinationAliasSaved(true);
    } catch (error) {
      setFormError(error instanceof Error ? error.message : "Could not remember that nickname.");
    }
  }

  const proposedAccounts = draftRows.filter(
    (candidate) => candidate.kind === "new_account" && candidate.row_id !== row.row_id,
  );
  const writableAccounts = accounts.filter(
    (account) => account.can_write && isAccountSelectable(account),
  );
  const receivingAccounts = accounts.filter(isAccountSelectable);
  const matchingCategories = categories.filter(
    (category) =>
      category.archived_at === null &&
      (category.kind === "expense" || category.kind === "income") &&
      (kind === "expense" || kind === "income" ? category.kind === kind : true),
  );

  function changeKind(nextKind: DraftRowKind) {
    setKind(nextKind);
    if (nextKind !== "transfer") setToAccountValue("");
    setCategoryValue("");
  }

  async function saveEditor() {
    setFormError(null);
    if (!name.trim()) {
      setFormError("Add a description for this row.");
      return;
    }
    if (!isValidCalendarDate(date)) {
      setFormError("Choose a valid date.");
      return;
    }
    if (kind === "transfer" && accountValue && accountValue === toAccountValue) {
      setFormError("Choose two different transfer accounts.");
      return;
    }
    let amount: number | null = null;
    if (kind !== "new_account") {
      amount = parseAmountInput(amountText);
      if (amount === null || amount <= 0) {
        setFormError("Enter an amount greater than zero.");
        return;
      }
    }
    const opening = kind === "new_account" ? parseAmountInput(openingText) : null;
    const current = kind === "new_account" ? parseAmountInput(currentText) : null;
    let creditLimit: number | null = null;
    let cutoff: number | null = null;
    let due: number | null = null;
    if (kind === "new_account") {
      if (
        (openingText.trim() && opening === null) ||
        (currentText.trim() && current === null)
      ) {
        setFormError("Enter balances as rupees, for example 5000 or 5000.50.");
        return;
      }
      if (opening === null && current === null) {
        setFormError("Add an opening or current balance.");
        return;
      }
      if (openingDate && !isValidCalendarDate(openingDate)) {
        setFormError("Choose a valid opening date.");
        return;
      }
      if (accountType === "credit_card") {
        creditLimit = creditLimitText.trim() ? parseAmountInput(creditLimitText) : null;
        if (creditLimitText.trim() && creditLimit === null) {
          setFormError("Enter a valid credit limit.");
          return;
        }
        if (creditLimit !== null && creditLimit <= 0) {
          setFormError("Credit limit must be greater than zero.");
          return;
        }
        cutoff = cutoffDay ? Number(cutoffDay) : null;
        due = dueDay ? Number(dueDay) : null;
        if (
          (cutoff !== null && (!Number.isInteger(cutoff) || cutoff < 1 || cutoff > 31)) ||
          (due !== null && (!Number.isInteger(due) || due < 1 || due > 31))
        ) {
          setFormError("Card days must be between 1 and 31.");
          return;
        }
      }
    }

    const sourceFields =
      kind === "new_account"
        ? { account_id: null, account_name: null, proposed_row_id: null }
        : accountFields(accountValue, false);
    const destinationFields =
      kind === "transfer"
        ? accountFields(toAccountValue, true)
        : { to_account_id: null, to_account_name: null, to_proposed_row_id: null };
    const next: DraftRow = {
      ...row,
      name: name.trim(),
      kind,
      amount_minor: kind === "new_account" ? null : amount,
      date,
      ...sourceFields,
      ...destinationFields,
      category_id: kind === "new_account" || kind === "transfer" || !categoryValue ? null : Number(categoryValue),
      note,
      manual: true,
      account_type: kind === "new_account" ? accountType : null,
      opening_balance_minor: opening,
      current_balance_minor: current,
      opening_date: kind === "new_account" ? openingDate || null : null,
      credit_limit_minor: creditLimit,
      cutoff_day: cutoff,
      due_day: due,
      status: "needs_input",
      issues: [],
    };
    setSaving(true);
    try {
      const saved = await onSave(next);
      if (!saved) setFormError("This row was not updated. Correct it and try again.");
    } finally {
      setSaving(false);
    }
  }

  return (
    <div className="cc-row-editor">
      <div className="cc-editor-grid">
        <label className="cc-edit-field">
          Description
          <input
            data-testid="cc-edit-name"
            value={name}
            onChange={(event) => setName(event.target.value)}
          />
        </label>
        <label className="cc-edit-field">
          Type
          {kind === "new_account" ? (
            <select data-testid="cc-edit-kind" value="new_account" disabled>
              <option value="new_account">New account</option>
            </select>
          ) : (
            <select
              data-testid="cc-edit-kind"
              value={kind}
              onChange={(event) => changeKind(event.target.value as DraftRowKind)}
            >
              {ACTIVITY_KINDS.map((value) => (
                <option key={value} value={value}>
                  {KIND_LABELS[value]}
                </option>
              ))}
            </select>
          )}
        </label>
        {kind !== "new_account" && (
          <>
            <label className="cc-edit-field">
              Amount (₹)
              <input
                data-testid="cc-edit-amount"
                inputMode="decimal"
                value={amountText}
                placeholder="240"
                onChange={(event) => setAmountText(event.target.value)}
              />
            </label>
            <label className="cc-edit-field">
              Date
              <input
                type="date"
                data-testid="cc-edit-date"
                value={date}
                onChange={(event) => setDate(event.target.value)}
              />
            </label>
            <label className="cc-edit-field">
              {kind === "transfer" ? "Sending account" : "Account"}
              <select
                data-testid="cc-edit-account"
                value={accountValue}
                onChange={(event) => setAccountValue(event.target.value)}
              >
                <option value="">Choose an account</option>
                {writableAccounts.map((account) => (
                  <option key={account.id} value={account.id}>
                    {account.name}
                  </option>
                ))}
                {proposedAccounts.map((proposed) => (
                  <option key={proposed.row_id} value={`proposed:${proposed.row_id}`}>
                    New: {proposed.name || "account"}
                  </option>
                ))}
              </select>
            </label>
            {canRememberAlias && (
              <button
                className="cc-button cc-remember-alias"
                data-testid="cc-remember-alias"
                type="button"
                onClick={() => void rememberAlias()}
              >
                {aliasSaved ? `Remembered ${rememberedName}` : `Remember ${rememberedName} for this account`}
              </button>
            )}
            {kind === "transfer" && (
              <label className="cc-edit-field">
                Receiving account
                <select
                  data-testid="cc-edit-to-account"
                  value={toAccountValue}
                  onChange={(event) => setToAccountValue(event.target.value)}
                >
                  <option value="">Choose a receiving account</option>
                  {receivingAccounts.map((account) => (
                    <option key={account.id} value={account.id}>
                      {account.name}
                    </option>
                  ))}
                  {proposedAccounts.map((proposed) => (
                    <option key={proposed.row_id} value={`proposed:${proposed.row_id}`}>
                      New: {proposed.name || "account"}
                    </option>
                  ))}
                </select>
              </label>
            )}
            {canRememberDestinationAlias && (
              <button
                className="cc-button cc-remember-alias"
                data-testid="cc-remember-destination-alias"
                type="button"
                onClick={() => void rememberDestinationAlias()}
              >
                {destinationAliasSaved
                  ? `Remembered ${rememberedDestinationName}`
                  : `Remember ${rememberedDestinationName} for this receiving account`}
              </button>
            )}
            {kind !== "transfer" && (
              <label className="cc-edit-field">
                Category
                <select
                  data-testid="cc-edit-category"
                  value={categoryValue}
                  onChange={(event) => setCategoryValue(event.target.value)}
                >
                  <option value="">Uncategorized</option>
                  {matchingCategories.map((category) => (
                    <option key={category.id} value={category.id}>
                      {category.parent_name ? `${category.parent_name} / ` : ""}
                      {category.name}
                    </option>
                  ))}
                </select>
              </label>
            )}
          </>
        )}
        {kind === "new_account" && (
          <>
            <label className="cc-edit-field">
              Draft date
              <input
                type="date"
                data-testid="cc-edit-date"
                value={date}
                onChange={(event) => setDate(event.target.value)}
              />
              <small className="field-hint">Used for grouping; not saved as the account opening date.</small>
            </label>
            <AccountTypeSelect
              definitions={accountTypes}
              value={accountType}
              onChange={setAccountType}
              testId="cc-edit-account-type"
            />
            <label className="cc-edit-field">
              Opening date <span className="optional">optional</span>
              <input
                type="date"
                data-testid="cc-edit-opening-date"
                value={openingDate}
                onChange={(event) => setOpeningDate(event.target.value)}
              />
              <small className="field-hint">Leave blank to keep the account opening date unset.</small>
            </label>
            <label className="cc-edit-field">
              Opening balance (₹)
              <input
                data-testid="cc-edit-opening-balance"
                inputMode="decimal"
                value={openingText}
                placeholder="5000"
                onChange={(event) => setOpeningText(event.target.value)}
              />
            </label>
            <label className="cc-edit-field">
              Current balance (₹) <span className="optional">optional</span>
              <input
                data-testid="cc-edit-current-balance"
                inputMode="decimal"
                value={currentText}
                onChange={(event) => setCurrentText(event.target.value)}
              />
            </label>
            {accountType === "credit_card" && (
              <>
                <label className="cc-edit-field">
                  Credit limit (₹) <span className="optional">optional</span>
                  <input
                    data-testid="cc-edit-credit-limit"
                    inputMode="decimal"
                    value={creditLimitText}
                    onChange={(event) => setCreditLimitText(event.target.value)}
                  />
                </label>
                <label className="cc-edit-field">
                  Cutoff day <span className="optional">optional</span>
                  <input
                    data-testid="cc-edit-cutoff-day"
                    type="number"
                    min={1}
                    max={31}
                    value={cutoffDay}
                    onChange={(event) => setCutoffDay(event.target.value)}
                  />
                </label>
                <label className="cc-edit-field">
                  Due day <span className="optional">optional</span>
                  <input
                    data-testid="cc-edit-due-day"
                    type="number"
                    min={1}
                    max={31}
                    value={dueDay}
                    onChange={(event) => setDueDay(event.target.value)}
                  />
                </label>
              </>
            )}
          </>
        )}
        <label className="cc-edit-field cc-edit-note">
          Note <span className="optional">optional</span>
          <textarea
            data-testid="cc-edit-note"
            value={note}
            onChange={(event) => setNote(event.target.value)}
            rows={2}
          />
        </label>
      </div>
      {formError && (
        <p className="cc-inline-error cc-editor-error" role="alert">
          {formError}
        </p>
      )}
      <div className="cc-editor-actions">
        <button
          className="primary-button"
          data-testid="cc-edit-save"
          type="button"
          disabled={saving}
          onClick={() => void saveEditor()}
        >
          {saving ? "Saving…" : "Save row"}
        </button>
        <button className="cc-button" data-testid="cc-edit-cancel" type="button" onClick={onCancel}>
          Cancel
        </button>
      </div>
    </div>
  );
}

export default function Review({
  draft,
  data,
  busy,
  error,
  notice,
  saveUncertain,
  onAssign,
  onReplace,
  onRemove,
  onSave,
  onAddDetails,
  onChooseTarget,
  onBack,
  onAddManual,
  onAddAccounts,
  onDiscard,
  onOpenTransfers,
}: ReviewProps) {
  const [selected, setSelected] = useState<string[]>([]);
  const [accountChoice, setAccountChoice] = useState("");
  const [details, setDetails] = useState("");
  const [detailsBusy, setDetailsBusy] = useState(false);
  const [editingRowId, setEditingRowId] = useState<string | null>(null);
  const detailsRef = useRef<HTMLTextAreaElement | null>(null);
  const rowRefs = useRef<Record<string, HTMLElement | null>>({});
  const question = draft.question;

  const groups = useMemo(
    () => groupRowsByDate(draft.rows, draft.local_date),
    [draft.rows, draft.local_date],
  );
  const assignableRows = useMemo(
    () => draft.rows.filter(hasUnresolvedAccount),
    [draft.rows],
  );
  const prompts = useMemo(() => ownPrompts(draft.prompts), [draft.prompts]);
  const assignableAccounts = useMemo(
    () => data.accounts.filter((account) => account.can_write && isAccountSelectable(account)),
    [data.accounts],
  );
  const canSave =
    !question &&
    !busy &&
    isReadyToSave(draft.rows, data.categories, data.account_types);

  useEffect(() => {
    setSelected((current) =>
      current.filter((rowId) => assignableRows.some((row) => row.row_id === rowId)),
    );
  }, [assignableRows]);

  useEffect(() => {
    if (!accountChoice && assignableAccounts.length > 0) {
      setAccountChoice(String(assignableAccounts[0].id));
    }
  }, [accountChoice, assignableAccounts]);

  useEffect(() => {
    setDetails("");
  }, [question?.submission_id]);

  function focusRow(rowId: string) {
    requestAnimationFrame(() => rowRefs.current[rowId]?.focus());
  }

  function toggleSelected(rowId: string) {
    setSelected((current) =>
      current.includes(rowId)
        ? current.filter((value) => value !== rowId)
        : [...current, rowId],
    );
  }

  async function assignSelected() {
    if (!accountChoice || selected.length === 0) return;
    const ok = await onAssign(selected, Number(accountChoice));
    if (ok) setSelected([]);
  }

  async function submitDetails() {
    if (!details.trim() || detailsBusy) return;
    setDetailsBusy(true);
    try {
      const ok = await onAddDetails(details, {
        targetRowId: question?.kind === "required_field" ? question.row_id : undefined,
        questionSubmissionId: question?.submission_id,
      });
      if (ok) setDetails("");
    } finally {
      setDetailsBusy(false);
    }
  }

  function correctLastRequest() {
    const latest = prompts[prompts.length - 1];
    if (!latest) return;
    setDetails(latest.text);
    requestAnimationFrame(() => {
      detailsRef.current?.focus();
      detailsRef.current?.select();
    });
  }

  return (
    <section
      className={`cc-shell cc-review${question ? " cc-review-has-question" : ""}`}
      data-testid="cc-review"
    >
      <div className="cc-page-heading cc-review-heading">
        <button className="cc-back text-button" type="button" onClick={onBack}>
          ← Command Center
        </button>
        <h1>Review entries</h1>
        <p className="cc-lede">
          Check every row before saving. Dates are shown in your local calendar.
        </p>
      </div>

      <div className="cc-draft-status" data-testid="cc-draft-status">
        <div>
          <strong>Draft only · Not posted to Ledger</strong>
          <span>
            {question
              ? "Answer or choose an item, or edit/assign a row manually."
              : canSave
                ? `Ready to post ${draft.rows.length} row${draft.rows.length === 1 ? "" : "s"} to Ledger.`
                : "Resolve the highlighted rows, then save to Ledger."}
          </span>
        </div>
        {!question && prompts.length > 0 && (
          <button
            className="text-button"
            data-testid="cc-correct-request"
            type="button"
            onClick={correctLastRequest}
          >
            Correct last request
          </button>
        )}
      </div>

      {error && (
        <div className="cc-inline-error" role="alert">
          {error}
        </div>
      )}
      {notice && !question && (
        <div className="cc-inline-notice" role="status">
          {notice}
        </div>
      )}

      {question && (
        <DraftQuestionPanel
          question={question}
          draft={draft}
          accounts={data.accounts}
          value={details}
          onChange={setDetails}
          onSubmit={() => void submitDetails()}
          onChooseTarget={onChooseTarget}
          onAddAccounts={onAddAccounts}
          busy={busy || detailsBusy}
          inputTestId="cc-add-details"
          submitTestId="cc-add-details-submit"
        />
      )}

      <div className="cc-review-toolbar">
        <button className="cc-button" type="button" data-testid="cc-review-add-manually" onClick={onAddManual}>
          Add manually
        </button>
        <button className="cc-button" type="button" data-testid="cc-review-add-accounts" onClick={onAddAccounts}>
          Add accounts
        </button>
        <button className="cc-button" type="button" onClick={onOpenTransfers}>
          Transfers to review
        </button>
      </div>

      <div className="cc-assign-bar">
        <p className="cc-assign-title">Assign selected rows to an account</p>
        <div className="cc-assign-controls">
          <select
            data-testid="cc-assign-account"
            aria-label="Account for selected rows"
            value={accountChoice}
            onChange={(event) => setAccountChoice(event.target.value)}
          >
            <option value="">Choose an account</option>
            {assignableAccounts.map((account) => (
              <option key={account.id} value={account.id}>
                {account.name}
              </option>
            ))}
          </select>
          <button
            className="cc-button"
            type="button"
            disabled={busy || selected.length === 0 || !accountChoice}
            onClick={() => void assignSelected()}
          >
            Assign to account
          </button>
        </div>
        <p className="cc-field-hint">
          {selected.length === 0
            ? `${assignableRows.length} row${assignableRows.length === 1 ? "" : "s"} ${assignableRows.length === 1 ? "needs" : "need"} an account.`
            : `${selected.length} selected.`}
        </p>
      </div>

      <div className="cc-review-list">
        {groups.length === 0 && (
          <div className="empty-state">
            <span className="empty-icon">◌</span>
            <h3>No rows to review</h3>
            <p>Add a row manually or go back and describe your activity.</p>
          </div>
        )}
        {groups.map((group) => (
          <section className="cc-date-group" key={group.date}>
            <h2 className="cc-date-heading">
              {group.label} <time dateTime={`${group.date}T12:00:00`}>{group.date}</time>
            </h2>
            {group.rows.map((row) => {
              const unresolved = hasUnresolvedAccount(row);
              const isEditing = editingRowId === row.row_id;
              return (
                <article
                  className={`cc-review-row${unresolved ? " cc-row-unresolved" : ""}`}
                  data-testid="cc-review-row"
                  data-kind={row.kind}
                  key={row.row_id}
                  ref={(node) => {
                    rowRefs.current[row.row_id] = node;
                  }}
                  tabIndex={-1}
                >
                  <div className="cc-row-top">
                    {unresolved && (
                      <label className="cc-row-check">
                        <input
                          type="checkbox"
                          data-testid="cc-row-select"
                          aria-label={`Select ${row.name || "row"} for account assignment`}
                          checked={selected.includes(row.row_id)}
                          onChange={() => toggleSelected(row.row_id)}
                        />
                        <span>Select</span>
                      </label>
                    )}
                    <div className="cc-row-info">
                      <strong>{row.name || "Untitled row"}</strong>
                      <span className="cc-row-amount">
                        {row.kind === "new_account"
                          ? newAccountBalanceLines(row, draft.rows).join(" · ")
                          : formatAmount(row.amount_minor)}
                      </span>
                      <span className="cc-row-accounts">
                        {row.kind === "new_account"
                          ? row.account_type ?? "Account type needed"
                          : row.kind === "transfer"
                            ? `${accountLabel(row, data.accounts, draft.rows)} → ${accountLabel(row, data.accounts, draft.rows, true)}`
                            : accountLabel(row, data.accounts, draft.rows)}
                      </span>
                    </div>
                    <div className="cc-row-actions">
                      <button
                        className="cc-button"
                        data-testid="cc-row-edit"
                        type="button"
                        aria-label={`Edit ${row.name || "row"}`}
                        onClick={() => setEditingRowId(row.row_id)}
                      >
                        Edit
                      </button>
                      <button
                        className="cc-button cc-remove"
                        type="button"
                        aria-label={`Remove ${row.name || "row"}`}
                        disabled={busy}
                        onClick={() => onRemove(row.row_id)}
                      >
                        Remove
                      </button>
                    </div>
                  </div>
                  <p className="cc-row-meta">
                    {KIND_LABELS[row.kind]} · {row.status === "ready" ? "Ready" : "Needs input"}
                    {row.manual ? " · Manually edited" : ""}
                  </p>
                  {(row.issues.length > 0 || row.transfer_request) && (
                    <ul className="cc-row-issues">
                      {row.issues.map((issue, index) => (
                        <li data-testid="cc-row-issue" key={`${issue}-${index}`}>
                          Needs attention: {issue}
                        </li>
                      ))}
                      {row.transfer_request && (
                        <li data-testid="cc-row-issue">Pending approval after save</li>
                      )}
                    </ul>
                  )}
                  {isEditing && (
                    <RowEditor
                      key={row.row_id}
                      row={row}
                      accounts={data.accounts}
                      categories={data.categories}
                      accountTypes={data.account_types}
                      draftRows={draft.rows}
                      onSave={async (updated) => {
                        const ok = await onReplace(row.row_id, updated);
                        if (ok) {
                          setEditingRowId(null);
                          focusRow(row.row_id);
                        }
                        return ok;
                      }}
                      onCancel={() => {
                        setEditingRowId(null);
                        focusRow(row.row_id);
                      }}
                    />
                  )}
                </article>
              );
            })}
          </section>
        ))}
      </div>

      {!question && (
        <div className="cc-followup">
          <div className="cc-followup-heading">
            <label className="cc-field-label" htmlFor="cc-add-details-input">
              Add details or correct the draft
            </label>
          </div>
          <textarea
            id="cc-add-details-input"
            ref={detailsRef}
            data-testid="cc-add-details"
            placeholder="For example: the coffee was from the HDFC card."
            value={details}
            rows={3}
            onChange={(event) => setDetails(event.target.value)}
          />
          <button
            className="primary-button cc-followup-submit"
            data-testid="cc-add-details-submit"
            type="button"
            disabled={busy || detailsBusy || !details.trim()}
            onClick={() => void submitDetails()}
          >
            {busy || detailsBusy ? "Updating…" : "Update draft"}
          </button>
          <details className="cc-history" data-testid="cc-prompt-history">
            <summary>Prompt history</summary>
            {prompts.length === 0 ? (
              <p>No prompts in this draft yet.</p>
            ) : (
              <ol>
                {prompts.map((prompt) => (
                  <li key={`${prompt.submission_id}-${prompt.seq}`}>
                    <span>{prompt.text}</span>
                    <time dateTime={prompt.created_at}>{prompt.created_at.slice(0, 10)}</time>
                  </li>
                ))}
              </ol>
            )}
          </details>
        </div>
      )}

      <div className="cc-save-bar">
        <button
          className="primary-button cc-save"
          data-testid="cc-save"
          type="button"
          disabled={!canSave}
          onClick={onSave}
        >
          {busy
            ? "Saving…"
            : question
              ? "Save unavailable · answer question"
              : saveUncertain
                ? "Retry Save to Ledger"
                : `Save to Ledger${draft.rows.length > 0 ? ` · ${draft.rows.length} row${draft.rows.length === 1 ? "" : "s"}` : ""}`}
        </button>
        <button className="cc-button cc-discard" type="button" onClick={onDiscard}>
          Discard draft
        </button>
      </div>
    </section>
  );
}
