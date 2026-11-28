import { useCallback, useEffect, useMemo, useRef, useState, type FormEvent } from "react";
import { api } from "../../shared/api";
import { dateTimeValue, localDateValue } from "../../shared/date";
import { parseMinorUnits } from "../../shared/money";
import type { Account, BudgetState, Member, TransactionKind } from "../../shared/types";
import { isAccountSelectable } from "../accounts/accountClassification";


interface SelectionState {
  initialized: boolean;
}

const UNNAMED_TRANSACTION_NAME_KEY = "paisa.unnamedTransactionName";
const TRANSACTION_CLEAR_FIELDS_KEY = "paisa.transactionClearAfterSave";
const TRANSACTION_CLEAR_FIELDS = [
  "name",
  "account",
  "category",
  "amount",
  "date",
  "note",
  "labels",
  "reconciled",
] as const;

type TransactionClearField = (typeof TRANSACTION_CLEAR_FIELDS)[number];

const DEFAULT_TRANSACTION_CLEAR_FIELDS: TransactionClearField[] = [
  "name",
  "amount",
  "note",
  "labels",
  "reconciled",
];

function readUnnamedTransactionName(key: string): string {
  try {
    return typeof window === "undefined"
      ? ""
      : window.localStorage.getItem(key) ?? "";
  } catch {
    return "";
  }
}

function readTransactionClearFields(key: string): TransactionClearField[] {
  try {
    if (typeof window === "undefined") return [...DEFAULT_TRANSACTION_CLEAR_FIELDS];
    const stored = window.localStorage.getItem(key);
    if (!stored) return [...DEFAULT_TRANSACTION_CLEAR_FIELDS];
    const parsed: unknown = JSON.parse(stored);
    if (!Array.isArray(parsed)) return [...DEFAULT_TRANSACTION_CLEAR_FIELDS];
    return TRANSACTION_CLEAR_FIELDS.filter((field) => parsed.includes(field));
  } catch {
    return [...DEFAULT_TRANSACTION_CLEAR_FIELDS];
  }
}

function resolveTransactionName(name: string, preferredName: string): string {
  if (name.trim()) return name;
  return preferredName.trim() ? preferredName : name;
}

function optionalDay(value: string, label: string): number | null {
  if (!value) return null;
  const day = Number(value);
  if (!Number.isInteger(day) || day < 1 || day > 31) {
    throw new Error(`${label} must be between 1 and 31`);
  }
  return day;
}

export function useOverviewForms(
  data: BudgetState,
  refresh: () => Promise<void>,
  onMessage: (message: string, error?: boolean) => void,
  currentMember: Member | null,
  householdEnabled: boolean,
) {
  const memberSuffix = householdEnabled && currentMember ? `.${currentMember.id}` : "";
  const unnamedNameKey = `${UNNAMED_TRANSACTION_NAME_KEY}${memberSuffix}`;
  const clearFieldsKey = `${TRANSACTION_CLEAR_FIELDS_KEY}${memberSuffix}`;
  const [submitting, setSubmitting] = useState(false);
  const transactionSubmission = useRef(false);
  const [members, setMembers] = useState<Member[]>([]);

  useEffect(() => {
    if (!householdEnabled || !currentMember) {
      setMembers([]);
      return;
    }
    let current = true;
    void api.householdMembers()
      .then((next) => {
        if (current) setMembers(next);
      })
      .catch(() => {
        if (current) setMembers([]);
      });
    return () => {
      current = false;
    };
  }, [currentMember?.id, householdEnabled]);

  const [accountName, setAccountName] = useState("");
  const [accountType, setAccountType] = useState("unclassified");
  const [accountNote, setAccountNote] = useState("");
  const [accountOpeningDate, setAccountOpeningDate] = useState("");
  const [accountHideFromSelection, setAccountHideFromSelection] = useState(false);
  const [accountHideFromReports, setAccountHideFromReports] = useState(false);
  const [accountCreditLimit, setAccountCreditLimit] = useState("");
  const [accountCutoffDay, setAccountCutoffDay] = useState("");
  const [accountDueDay, setAccountDueDay] = useState("");
  const [openingBalance, setOpeningBalance] = useState("");

  const [transactionKind, setTransactionKind] = useState<TransactionKind>("expense");
  const [transactionName, setTransactionName] = useState("");
  const [unnamedTransactionName, setUnnamedTransactionNameState] = useState(
    () => readUnnamedTransactionName(unnamedNameKey),
  );
  const setUnnamedTransactionName = useCallback((value: string) => {
    setUnnamedTransactionNameState(value);
    try {
      if (value) {
        window.localStorage.setItem(unnamedNameKey, value);
      } else {
        window.localStorage.removeItem(unnamedNameKey);
      }
    } catch {
      // The controlled in-session preference remains usable when storage is unavailable.
    }
  }, [unnamedNameKey]);
  const [transactionClearFields, setTransactionClearFieldsState] = useState(
    () => readTransactionClearFields(clearFieldsKey),
  );
  const setTransactionClearFields = useCallback((fields: TransactionClearField[]) => {
    const normalized = TRANSACTION_CLEAR_FIELDS.filter((field) => fields.includes(field));
    setTransactionClearFieldsState(normalized);
    try {
      window.localStorage.setItem(clearFieldsKey, JSON.stringify(normalized));
    } catch {
      // The controlled in-session settings remain usable when storage is unavailable.
    }
  }, [clearFieldsKey]);
  useEffect(() => {
    setUnnamedTransactionNameState(readUnnamedTransactionName(unnamedNameKey));
    setTransactionClearFieldsState(readTransactionClearFields(clearFieldsKey));
  }, [clearFieldsKey, unnamedNameKey]);
  const resetTransactionClearFields = useCallback(() => {
    setTransactionClearFields([...DEFAULT_TRANSACTION_CLEAR_FIELDS]);
  }, [setTransactionClearFields]);
  const [transactionAccountId, setTransactionAccountIdState] = useState("");
  const transactionAccountSelection = useRef<SelectionState>({ initialized: false });
  const setTransactionAccountId = useCallback((value: string) => {
    transactionAccountSelection.current.initialized = true;
    setTransactionAccountIdState(value);
  }, []);
  const [transactionCategoryId, setTransactionCategoryId] = useState("");
  const [transactionAmount, setTransactionAmount] = useState("");
  const [transactionNote, setTransactionNote] = useState("");
  const [transactionDate, setTransactionDate] = useState(localDateValue());
  const [transactionReconciled, setTransactionReconciled] = useState(false);
  const [transactionLabelIds, setTransactionLabelIds] = useState<number[]>([]);

  const [transferName, setTransferName] = useState("");
  const [transferFrom, setTransferFromState] = useState("");
  const transferFromSelection = useRef<SelectionState>({ initialized: false });
  const setTransferFrom = useCallback((value: string) => {
    transferFromSelection.current.initialized = true;
    setTransferFromState(value);
  }, []);
  const [transferTo, setTransferToState] = useState("");
  const transferToSelection = useRef<SelectionState>({ initialized: false });
  const setTransferTo = useCallback((value: string) => {
    transferToSelection.current.initialized = true;
    setTransferToState(value);
  }, []);
  const [transferAmount, setTransferAmount] = useState("");
  const [transferNote, setTransferNote] = useState("");
  const [transferDate, setTransferDate] = useState(localDateValue());
  const [transferReconciled, setTransferReconciled] = useState(false);
  const [transferLabelIds, setTransferLabelIds] = useState<number[]>([]);

  const selectableAccounts = useMemo(
    () => data.accounts.filter(isAccountSelectable),
    [data.accounts],
  );
  const writableAccounts = useMemo(
    () => data.accounts.filter((account) => account.can_write && isAccountSelectable(account)),
    [data.accounts],
  );
  const transferDestination = data.accounts.find(
    (account) => `${account.id}` === transferTo,
  );
  const transferRequiresApproval = Boolean(
    householdEnabled &&
      transferDestination?.owner_member_id != null &&
      transferDestination.owner_member_id !== currentMember?.id,
  );
  const accountOwnerName = useCallback(
    (account: Account): string => {
      if (account.owner_member_id === null) return "Unassigned";
      return members.find((member) => member.id === account.owner_member_id)?.name ??
        `Member ${account.owner_member_id}`;
    },
    [members],
  );
  const transferApprovalOwnerName = transferDestination
    ? accountOwnerName(transferDestination)
    : "the recipient";
  const canSwapTransferAccounts =
    !submitting &&
    Boolean(transferFrom && transferTo && transferFrom !== transferTo) &&
    writableAccounts.some((account) => `${account.id}` === transferFrom) &&
    writableAccounts.some((account) => `${account.id}` === transferTo);
  const swapTransferAccounts = useCallback(() => {
    if (!canSwapTransferAccounts) return;
    setTransferFrom(transferTo);
    setTransferTo(transferFrom);
  }, [canSwapTransferAccounts, setTransferFrom, setTransferTo, transferFrom, transferTo]);

  useEffect(() => {
    if (transferRequiresApproval) setTransferReconciled(false);
  }, [transferRequiresApproval]);

  useEffect(() => {
    if (transactionAccountId) {
      transactionAccountSelection.current.initialized = true;
      if (!writableAccounts.some((account) => `${account.id}` === transactionAccountId)) {
        setTransactionAccountIdState("");
      }
      return;
    }
    if (transactionAccountSelection.current.initialized || writableAccounts.length === 0) return;
    transactionAccountSelection.current.initialized = true;
    setTransactionAccountIdState(`${writableAccounts[0].id}`);
  }, [transactionAccountId, writableAccounts]);

  useEffect(() => {
    if (transferFrom) {
      transferFromSelection.current.initialized = true;
      if (!writableAccounts.some((account) => `${account.id}` === transferFrom)) {
        setTransferFromState("");
      }
      return;
    }
    if (transferFromSelection.current.initialized || writableAccounts.length === 0) return;
    transferFromSelection.current.initialized = true;
    setTransferFromState(`${writableAccounts[0].id}`);
  }, [transferFrom, writableAccounts]);

  useEffect(() => {
    if (transferTo) {
      transferToSelection.current.initialized = true;
      if (!selectableAccounts.some((account) => `${account.id}` === transferTo)) {
        setTransferToState("");
        return;
      }
      return;
    } else if (transferToSelection.current.initialized || !transferFrom) {
      return;
    }

    const alternative = selectableAccounts.find(
      (account) => `${account.id}` !== transferFrom,
    );
    if (!alternative) return;
    transferToSelection.current.initialized = true;
    setTransferToState(`${alternative.id}`);
  }, [selectableAccounts, transferFrom, transferTo]);

  useEffect(() => {
    setTransactionLabelIds((current) =>
      current.filter((id) => data.labels.some((label) => label.id === id)),
    );
    setTransferLabelIds((current) =>
      current.filter((id) => data.labels.some((label) => label.id === id)),
    );
  }, [data.labels]);

  const transactionCategories = useMemo(
    () =>
      data.categories.filter(
        (category) =>
          category.kind === transactionKind && category.archived_at === null,
      ),
    [data.categories, transactionKind],
  );

  async function handleCreateAccount(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    setSubmitting(true);
    onMessage("", true);
    try {
      const openingMinor = parseMinorUnits(openingBalance || "0", true);
      if (openingMinor === null) throw new Error("Enter a valid opening balance");
      const cardMetadata: {
        credit_limit_minor?: number | null;
        cutoff_day?: number | null;
        due_day?: number | null;
      } = {};
      if (accountType === "credit_card") {
        const creditLimit = accountCreditLimit.trim()
          ? parseMinorUnits(accountCreditLimit)
          : null;
        if (creditLimit !== null && creditLimit <= 0) {
          throw new Error("Credit limit must be greater than zero");
        }
        if (accountCreditLimit.trim() && creditLimit === null) {
          throw new Error("Enter a valid credit limit");
        }
        cardMetadata.credit_limit_minor = creditLimit;
        cardMetadata.cutoff_day = optionalDay(accountCutoffDay, "Cutoff day");
        cardMetadata.due_day = optionalDay(accountDueDay, "Due day");
      }
      await api.createAccount({
        name: accountName,
        currency: "INR",
        opening_balance_minor: openingMinor,
        account_type: accountType,
        note: accountNote.trim() ? accountNote : null,
        opening_date: accountOpeningDate || null,
        hide_from_selection: accountHideFromSelection || accountHideFromReports,
        hide_from_reports: accountHideFromReports,
        ...cardMetadata,
      });
      setAccountName("");
      setAccountType("unclassified");
      setAccountNote("");
      setAccountOpeningDate("");
      setAccountHideFromSelection(false);
      setAccountHideFromReports(false);
      setAccountCreditLimit("");
      setAccountCutoffDay("");
      setAccountDueDay("");
      setOpeningBalance("");
      onMessage("Account created. Its opening balance is now part of the ledger.");
      await refresh();
    } catch (reason) {
      onMessage(reason instanceof Error ? reason.message : "Could not create account", true);
    } finally {
      setSubmitting(false);
    }
  }

  function resetTransactionFields(fields: TransactionClearField[]) {
    if (fields.includes("name")) setTransactionName("");
    if (fields.includes("account")) {
      transactionAccountSelection.current.initialized = writableAccounts.length > 0;
      setTransactionAccountIdState(
        writableAccounts[0] ? `${writableAccounts[0].id}` : "",
      );
    }
    if (fields.includes("category")) setTransactionCategoryId("");
    if (fields.includes("amount")) setTransactionAmount("");
    if (fields.includes("date")) setTransactionDate(localDateValue());
    if (fields.includes("note")) setTransactionNote("");
    if (fields.includes("labels")) setTransactionLabelIds([]);
    if (fields.includes("reconciled")) setTransactionReconciled(false);
  }

  async function saveTransaction(addAnother: boolean) {
    if (transactionSubmission.current) return;
    transactionSubmission.current = true;
    setSubmitting(true);
    onMessage("", true);
    try {
      const amountMinor = parseMinorUnits(transactionAmount);
      if (amountMinor === null || amountMinor <= 0) {
        throw new Error("Enter an amount greater than zero, with at most two decimal places");
      }
      if (!transactionAccountId) throw new Error("Choose an account");
      await api.createTransaction({
        kind: transactionKind,
        account_id: Number(transactionAccountId),
        amount_minor: amountMinor,
        name: resolveTransactionName(transactionName, unnamedTransactionName),
        category_id: transactionCategoryId ? Number(transactionCategoryId) : null,
        reconciled: transactionReconciled,
        note: transactionNote,
        occurred_at: dateTimeValue(transactionDate),
        labels: transactionLabelIds,
      });
      resetTransactionFields(
        addAnother ? transactionClearFields : DEFAULT_TRANSACTION_CLEAR_FIELDS,
      );
      const label = transactionKind === "income" ? "Income" : "Expense";
      onMessage(addAnother ? `${label} recorded. Ready for another.` : `${label} recorded.`);
      await refresh();
    } catch (reason) {
      onMessage(reason instanceof Error ? reason.message : "Could not record transaction", true);
    } finally {
      transactionSubmission.current = false;
      setSubmitting(false);
    }
  }

  function handleTransaction(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    void saveTransaction(false);
  }

  function handleTransactionAndAddAnother() {
    void saveTransaction(true);
  }

  async function handleTransfer(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    setSubmitting(true);
    onMessage("", true);
    try {
      const amountMinor = parseMinorUnits(transferAmount);
      if (amountMinor === null || amountMinor <= 0) {
        throw new Error("Enter a transfer amount greater than zero");
      }
      if (!transferFrom || !transferTo) throw new Error("Choose both accounts");
      if (transferFrom === transferTo) throw new Error("Choose two different accounts");
      const result = await api.createTransfer({
        from_account_id: Number(transferFrom),
        to_account_id: Number(transferTo),
        amount_minor: amountMinor,
        name: transferName,
        reconciled: transferRequiresApproval ? false : transferReconciled,
        note: transferNote,
        occurred_at: dateTimeValue(transferDate),
        labels: transferLabelIds,
      });
      setTransferName("");
      setTransferAmount("");
      setTransferNote("");
      setTransferReconciled(false);
      setTransferLabelIds([]);
      if (result.status === "pending") {
        setTransferFrom("");
        setTransferTo("");
        setTransferDate(localDateValue());
        onMessage(`Transfer request #${result.pending_request_id} submitted for ${transferApprovalOwnerName}'s approval.`);
      } else {
        onMessage("Transfer complete. Both balances updated; income and expenses did not change.");
      }
      await refresh();
    } catch (reason) {
      onMessage(reason instanceof Error ? reason.message : "Could not complete transfer", true);
    } finally {
      setSubmitting(false);
    }
  }

  return {
    submitting,
    accountName,
    setAccountName,
    accountType,
    setAccountType,
    accountTypes: data.account_types,
    accountNote,
    setAccountNote,
    accountOpeningDate,
    setAccountOpeningDate,
    accountHideFromSelection,
    setAccountHideFromSelection,
    accountHideFromReports,
    setAccountHideFromReports,
    accountCreditLimit,
    setAccountCreditLimit,
    accountCutoffDay,
    setAccountCutoffDay,
    accountDueDay,
    setAccountDueDay,
    openingBalance,
    setOpeningBalance,
    handleCreateAccount,
    transactionKind,
    setTransactionKind,
    transactionName,
    setTransactionName,
    unnamedTransactionName,
    setUnnamedTransactionName,
    transactionClearFields,
    setTransactionClearFields,
    resetTransactionClearFields,
    transactionAccountId,
    setTransactionAccountId,
    transactionCategoryId,
    setTransactionCategoryId,
    transactionAmount,
    setTransactionAmount,
    transactionNote,
    setTransactionNote,
    transactionDate,
    setTransactionDate,
    transactionReconciled,
    setTransactionReconciled,
    transactionLabelIds,
    setTransactionLabelIds,
    transactionCategories,
    handleTransaction,
    handleTransactionAndAddAnother,
    transferName,
    setTransferName,
    transferFrom,
    setTransferFrom,
    transferTo,
    setTransferTo,
    transferRequiresApproval,
    transferApprovalOwnerName,
    accountOwnerName,
    canSwapTransferAccounts,
    swapTransferAccounts,
    transferAmount,
    setTransferAmount,
    transferNote,
    setTransferNote,
    transferDate,
    setTransferDate,
    transferReconciled,
    setTransferReconciled,
    transferLabelIds,
    setTransferLabelIds,
    handleTransfer,
  };
}

export type OverviewForms = ReturnType<typeof useOverviewForms>;
