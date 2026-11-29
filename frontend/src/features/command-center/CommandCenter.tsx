import { useCallback, useEffect, useState } from "react";
import { ApiError, api } from "../../shared/api";
import { localDateValue } from "../../shared/date";
import { useMemberContext } from "../../shared/MemberContext";
import type {
  AssistantUsageSummary,
  BudgetState,
  Draft,
  DraftRow,
  DraftRowKind,
  SaveReceipt,
} from "../../shared/types";
import AccountsView from "./AccountsView";
import DraftQuestionPanel from "./DraftQuestionPanel";
import Receipt from "./Receipt";
import Review from "./Review";
import TransferReview from "./TransferReview";
import { blankDraftRow, formatUsd, newLocalRowId, nextOrdinal, ownPrompts } from "./draft";

export type CommandScreen = "command-center" | "review" | "transfer-review" | "accounts";

interface CommandCenterProps {
  screen: CommandScreen;
  onScreen: (screen: CommandScreen) => void;
  data: BudgetState;
  refresh: () => Promise<void>;
  onMessage: (message: string, error?: boolean) => void;
  onOpenLedger: (entryId?: number, batchId?: string) => void;
  onOpenAccountHistory: (accountId: number) => void;
  onOpenOverview: () => void;
}

interface PendingPrompt {
  text: string;
  id: string;
  targetRowId?: string;
  questionSubmissionId?: string;
}

const EXAMPLE_PROMPT =
  "Yesterday I paid ₹240 for lunch from HDFC and ₹80 for coffee in cash.";

function emptyDraft(memberId: number): Draft {
  return {
    member_id: memberId,
    revision: 0,
    local_date: localDateValue(),
    updated_at: "",
    rows: [],
    prompts: [],
  };
}

function reasonText(reason: unknown, fallback: string): string {
  return reason instanceof Error && reason.message ? reason.message : fallback;
}

export default function CommandCenter({
  screen,
  onScreen,
  data,
  refresh,
  onMessage,
  onOpenLedger,
  onOpenAccountHistory,
  onOpenOverview,
}: CommandCenterProps) {
  const { currentMember, pendingIncomingRequests } = useMemberContext();
  const memberId = currentMember?.id ?? 0;
  const onChildMessage = useCallback(
    (message: string, isError = false) => {
      if (!isError) onMessage(message);
    },
    [onMessage],
  );
  const [draft, setDraft] = useState<Draft>(() => emptyDraft(memberId));
  const [loadingDraft, setLoadingDraft] = useState(true);
  const [draftUnavailable, setDraftUnavailable] = useState(false);
  const [composer, setComposer] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [notice, setNotice] = useState<string | null>(null);
  const [failedPrompt, setFailedPrompt] = useState<PendingPrompt | null>(null);
  const [saveUncertain, setSaveUncertain] = useState(false);
  const [receipt, setReceipt] = useState<SaveReceipt | null>(null);
  const [showReceipt, setShowReceipt] = useState(false);
  const [incomingCount, setIncomingCount] = useState(pendingIncomingRequests);
  const [usage, setUsage] = useState<AssistantUsageSummary | null>(null);
  const [usageUnavailable, setUsageUnavailable] = useState(false);

  useEffect(() => {
    let current = true;
    void (async () => {
      try {
        const loaded = await api.draft();
        if (!current) return;
        setDraft(loaded);
        setDraftUnavailable(false);
      } catch (reason) {
        if (!current) return;
        setDraftUnavailable(true);
        setError(reasonText(reason, "Could not load your draft"));
      } finally {
        if (current) setLoadingDraft(false);
      }
    })();
    return () => {
      current = false;
    };
  }, [memberId]);

  useEffect(() => {
    setIncomingCount(pendingIncomingRequests);
  }, [pendingIncomingRequests]);

  const loadUsage = useCallback(async () => {
    try {
      setUsage(await api.assistantUsage());
      setUsageUnavailable(false);
    } catch {
      setUsageUnavailable(true);
    }
  }, []);

  useEffect(() => {
    void loadUsage();
  }, [loadUsage]);

  const loadRequestCount = useCallback(async () => {
    try {
      const result = await api.transferRequests();
      setIncomingCount(result.incoming_count ?? result.incoming.length);
    } catch {
      setIncomingCount(0);
    }
  }, []);

  useEffect(() => {
    void loadRequestCount();
  }, [loadRequestCount]);

  // A nav click always leaves the receipt behind and returns to that screen.
  useEffect(() => {
    setShowReceipt(false);
    setError(null);
    setNotice(null);
  }, [screen]);

  const applyDraft = useCallback((next: Draft) => {
    setDraft(next);
    setDraftUnavailable(false);
    setError(null);
    setNotice(null);
    setFailedPrompt(null);
    setSaveUncertain(false);
  }, []);

  const submitPrompt = useCallback(
    async (
      text: string,
      navigateOnRows = true,
      target?: { targetRowId?: string; questionSubmissionId?: string },
    ): Promise<boolean> => {
      const trimmed = text.trim();
      if (!trimmed || busy) return false;
      const retry =
        failedPrompt?.text === trimmed &&
        failedPrompt.targetRowId === target?.targetRowId &&
        failedPrompt.questionSubmissionId === target?.questionSubmissionId
          ? failedPrompt
          : null;
      const clientPromptId = retry?.id ?? newLocalRowId("prompt");
      setBusy(true);
      setError(null);
      setNotice(null);
      try {
        const response = await api.appendPrompt(trimmed, clientPromptId, draft.local_date, {
          targetRowId: target?.targetRowId,
          questionSubmissionId: target?.questionSubmissionId,
        });
        applyDraft(response.draft);
        const feedback = response.clarification ?? response.message;
        if (feedback && !response.question) setNotice(feedback);
        if (navigateOnRows) setComposer("");
        if (navigateOnRows && response.draft.rows.length > 0) onScreen("review");
        return true;
      } catch (reason) {
        const message =
          reason instanceof ApiError
            ? reason.message
            : "Could not reach Paisa. Your request is still here—retry.";
        setError(message);
        setFailedPrompt({
          text: trimmed,
          id: clientPromptId,
          targetRowId: target?.targetRowId,
          questionSubmissionId: target?.questionSubmissionId,
        });
        return false;
      } finally {
        setBusy(false);
        void loadUsage();
      }
    },
    [applyDraft, busy, draft.local_date, failedPrompt, loadUsage, onScreen],
  );

  const addRow = useCallback(
    (kind: DraftRowKind) => {
      const newRow = blankDraftRow(
        kind,
        nextOrdinal(draft.rows),
        draft.local_date,
        newLocalRowId("row"),
      );
      setError(null);
      void (async () => {
        try {
          applyDraft(await api.addDraftRow(newRow));
        } catch (reason) {
          // Keep the row in view so the member can still work through a failed API.
          const message = reasonText(reason, "Could not add the row");
          setError(message);
          applyDraft({ ...draft, rows: [...draft.rows, newRow] });
        }
        onScreen("review");
      })();
    },
    [applyDraft, draft, onMessage, onScreen],
  );

  const assignAccount = useCallback(
    async (rowIds: string[], accountId: number): Promise<boolean> => {
      if (rowIds.length === 0) return false;
      setBusy(true);
      setError(null);
      try {
        applyDraft(await api.assignDraftAccount(rowIds, accountId));
        setNotice(`Account assigned to ${rowIds.length} row${rowIds.length === 1 ? "" : "s"}.`);
        return true;
      } catch (reason) {
        const message = reasonText(reason, "Could not assign the account");
        setError(message);
        return false;
      } finally {
        setBusy(false);
      }
    },
    [applyDraft, onMessage],
  );

  const replaceRow = useCallback(
    async (rowId: string, row: DraftRow): Promise<boolean> => {
      setBusy(true);
      setError(null);
      try {
        applyDraft(await api.replaceDraftRow(rowId, row));
        return true;
      } catch (reason) {
        const message = reasonText(reason, "Could not save that row");
        setError(message);
        return false;
      } finally {
        setBusy(false);
      }
    },
    [applyDraft, onMessage],
  );

  const removeRow = useCallback(
    (rowId: string) => {
      setError(null);
      void (async () => {
        try {
          applyDraft(await api.removeDraftRow(rowId));
        } catch (reason) {
          const message = reasonText(reason, "Could not remove that row");
          setError(message);
          applyDraft({ ...draft, rows: draft.rows.filter((row) => row.row_id !== rowId) });
        }
      })();
    },
    [applyDraft, draft, onMessage],
  );

  const save = useCallback(() => {
    setBusy(true);
    setError(null);
    void (async () => {
      try {
        const saved = await api.saveDraft(draft.revision);
        setReceipt(saved);
        setDraft(emptyDraft(memberId));
        setComposer("");
        setFailedPrompt(null);
        setSaveUncertain(false);
        setNotice(null);
        setShowReceipt(true);
        onMessage("Draft saved to your ledger.");
        try {
          await refresh();
          await loadRequestCount();
        } catch {
          // The receipt still reflects the committed batch.
        }
      } catch (reason) {
        if (reason instanceof ApiError && reason.status === 400) {
          setSaveUncertain(false);
          setError(`Could not save: ${reason.message}`);
        } else if (reason instanceof ApiError && reason.status === 401) {
          setSaveUncertain(true);
          setError(
            "Save is unconfirmed because your session expired. Sign in again and check Ledger before retrying.",
          );
        } else {
          setSaveUncertain(true);
          setError(
            "Save is unconfirmed. Check Ledger or retry the same draft; Paisa will not post it twice.",
          );
        }
      } finally {
        setBusy(false);
      }
    })();
  }, [draft.revision, loadRequestCount, memberId, onMessage, refresh]);

  const discard = useCallback(() => {
    setError(null);
    setNotice(null);
    void (async () => {
      try {
        await api.discardDraft();
        onMessage("Draft discarded.");
      } catch (reason) {
        setError(reasonText(reason, "Could not discard the draft"));
      }
      setDraft(emptyDraft(memberId));
      setComposer("");
      setFailedPrompt(null);
      setSaveUncertain(false);
      setReceipt(null);
      setShowReceipt(false);
      onScreen("command-center");
    })();
  }, [memberId, onMessage, onScreen]);

  const startNewDraft = useCallback(() => {
    onMessage("");
    setShowReceipt(false);
    setReceipt(null);
    setComposer("");
    setFailedPrompt(null);
    setSaveUncertain(false);
    setError(null);
    setNotice(null);
    setDraft(emptyDraft(memberId));
    onScreen("command-center");
    void (async () => {
      try {
        applyDraft(await api.draft());
      } catch {
        // A fresh local draft is already in place.
      }
    })();
  }, [applyDraft, memberId, onMessage, onScreen]);

  const chooseQuestionTarget = useCallback(
    (rowId: string) => {
      const question = draft.question;
      if (!question) return;
      void submitPrompt(question.pending_text ?? "Selected item", true, {
        targetRowId: rowId,
        questionSubmissionId: question.submission_id,
      });
    },
    [draft.question, submitPrompt],
  );

  const prompts = ownPrompts(draft.prompts);
  const question = draft.question;

  if (receipt && showReceipt) {
    return (
      <Receipt
        receipt={receipt}
        accounts={data.accounts}
        entries={data.entries}
        onViewLedger={() => {
          if (
            receipt.entry_ids.length === 0 &&
            receipt.transfer_ids.length === 0 &&
            receipt.accounts_created.length > 0
          ) {
            onOpenAccountHistory(receipt.accounts_created[0]);
          } else {
            onOpenLedger(undefined, receipt.batch_id);
          }
        }}
        onNewDraft={startNewDraft}
        onOpenTransfers={() => onScreen("transfer-review")}
      />
    );
  }

  if (screen === "review") {
    return (
      <Review
        draft={draft}
        data={data}
        busy={busy}
        error={error}
        notice={notice}
        saveUncertain={saveUncertain}
        onAssign={assignAccount}
        onReplace={replaceRow}
        onRemove={removeRow}
        onSave={save}
        onAddDetails={(text, target) => submitPrompt(text, false, target)}
        onChooseTarget={chooseQuestionTarget}
        onBack={() => onScreen("command-center")}
        onAddManual={() => addRow("expense")}
        onAddAccounts={() => addRow("new_account")}
        onDiscard={discard}
        onOpenTransfers={() => onScreen("transfer-review")}
      />
    );
  }

  if (screen === "transfer-review") {
    return (
      <TransferReview
        onBack={() => onScreen("command-center")}
        onMessage={onChildMessage}
        onChanged={() => {
          void loadRequestCount();
          return refresh();
        }}
      />
    );
  }

  if (screen === "accounts") {
    return (
      <AccountsView
        accounts={data.accounts}
        onBack={() => onScreen("command-center")}
        onMessage={onChildMessage}
        refresh={refresh}
        onAccountHistory={onOpenAccountHistory}
      />
    );
  }

  return (
    <section className="cc-shell cc-composer" data-testid="cc-composer-screen">
      <div className="cc-page-heading">
        <p className="section-kicker">Command Center</p>
        <h1>Log activity</h1>
        <p className="cc-lede">
          Describe a day’s activity in your own words, or build it row by row. Review everything
          before it reaches your ledger.
        </p>
        <p className="cc-ledger-status" data-testid="cc-ledger-status">
          Draft only · Nothing is posted to Ledger until you review and save.
        </p>
      </div>

      {question ? (
        <DraftQuestionPanel
          question={question}
          draft={draft}
          accounts={data.accounts}
          value={composer}
          onChange={(value) => {
            setComposer(value);
            setError(null);
            setNotice(null);
            onMessage("");
            if (failedPrompt && failedPrompt.text !== value.trim()) setFailedPrompt(null);
          }}
          onSubmit={() => {
            void submitPrompt(composer, true, {
              targetRowId: question.kind === "required_field" ? question.row_id : undefined,
              questionSubmissionId: question.submission_id,
            });
          }}
          onChooseTarget={chooseQuestionTarget}
          onAddAccounts={() => addRow("new_account")}
          busy={busy}
          inputTestId="cc-composer"
          submitTestId="cc-prepare"
          retrying={failedPrompt?.text === composer.trim()}
        />
      ) : (
        <div className="cc-card cc-compose-card">
          <label className="cc-field-label" htmlFor="cc-composer-input">
            What happened?
          </label>
          <textarea
            id="cc-composer-input"
            data-testid="cc-composer"
            className="cc-composer-input"
            placeholder={EXAMPLE_PROMPT}
            value={composer}
            onChange={(event) => {
              setComposer(event.target.value);
              setError(null);
              setNotice(null);
              onMessage("");
              if (failedPrompt && failedPrompt.text !== event.target.value.trim()) {
                setFailedPrompt(null);
              }
            }}
            rows={4}
          />
          <p className="cc-field-hint">Type or use your phone’s dictation. One prompt can cover a whole day.</p>
          <button
            className="primary-button cc-prepare"
            data-testid="cc-prepare"
            type="button"
            disabled={busy || composer.trim().length === 0}
            onClick={() => {
              void submitPrompt(composer);
            }}
          >
            {busy
              ? "Preparing…"
              : failedPrompt?.text === composer.trim()
                ? "Retry Prepare draft"
                : "Prepare draft"}
          </button>
        </div>
      )}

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

      {error && (
        <div className="cc-inline-error" role="alert">
          {error}
        </div>
      )}
      {notice && (
        <div className="cc-inline-notice" role="status">
          {notice}
        </div>
      )}

      <div className="cc-entry-points">
        <button
          className="cc-action-card"
          data-testid="cc-add-manually"
          type="button"
          onClick={() => addRow("expense")}
        >
          <strong>Add manually</strong>
          <span>Start with a blank entry</span>
        </button>
        <button
          className="cc-action-card"
          data-testid="cc-add-accounts"
          type="button"
          onClick={() => addRow("new_account")}
        >
          <strong>Add accounts</strong>
          <span>Set up a bank or cash account</span>
        </button>
        {(draft.rows.length > 0 || draft.prompts.length > 0) && (
          <button
            className="cc-action-card cc-resume"
            data-testid="cc-continue-draft"
            type="button"
            onClick={() => onScreen("review")}
          >
            <strong>Continue draft</strong>
            <span>
              {draft.rows.length} row{draft.rows.length === 1 ? "" : "s"} · {prompts.length} prompt
              {prompts.length === 1 ? "" : "s"}
            </span>
          </button>
        )}
        <button
          className="cc-action-card cc-transfer-entry"
          data-testid="cc-transfer-badge"
          type="button"
          onClick={() => onScreen("transfer-review")}
        >
          <strong>Transfers to review</strong>
          <span className="cc-count" aria-label={`${incomingCount} incoming requests`}>
            {incomingCount}
          </span>
        </button>
      </div>

      {loadingDraft && <p className="cc-field-hint">Loading your draft…</p>}
      {draftUnavailable && (
        <p className="cc-field-hint">Saved drafts are unavailable; you can still add rows manually.</p>
      )}

      <details className="cc-cost-history" data-testid="cc-cost-history">
        <summary>
          <span>Assistant cost history</span>
          <strong data-testid="cc-cost-total">
            {usage ? `${formatUsd(usage.total_cost_usd)} USD` : "—"}
          </strong>
        </summary>
        <div className="cc-cost-history-body">
          {usageUnavailable ? (
            <p>Cost history is unavailable.</p>
          ) : !usage ? (
            <p>Loading reported assistant cost…</p>
          ) : usage.completed_count === 0 ? (
            <p>No reported assistant usage yet.</p>
          ) : (
            <>
              <p>
                {usage.completed_count} response{usage.completed_count === 1 ? "" : "s"} ·{" "}
                {usage.reported_count} cost{usage.reported_count === 1 ? "" : "s"} reported ·{" "}
                {usage.zero_cost_count} zero-cost · {usage.missing_cost_count} missing
              </p>
              <ul>
                {[...usage.days].reverse().map((day) => (
                  <li key={day.date}>
                    <time dateTime={day.date}>{day.date}</time>
                    <span>{formatUsd(day.total_cost_usd)} USD</span>
                    <small>
                      {day.reported_count} reported · {day.zero_cost_count} zero ·{" "}
                      {day.missing_cost_count} missing
                    </small>
                  </li>
                ))}
              </ul>
              <p>Actual cost reported by OpenRouter. Missing costs are never estimated.</p>
            </>
          )}
        </div>
      </details>

      <div className="cc-secondary-links">
        <button type="button" className="text-button" onClick={() => onScreen("accounts")}>
          Accounts →
        </button>
        <button type="button" className="text-button" onClick={onOpenOverview}>
          Overview →
        </button>
        <button type="button" className="text-button" onClick={() => onOpenLedger()}>
          Ledger →
        </button>
      </div>
    </section>
  );
}
