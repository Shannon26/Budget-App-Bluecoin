import { useEffect, useState } from "react";
import { api } from "../../shared/api";
import { formatMinor } from "../../shared/money";
import { useMemberContext } from "../../shared/MemberContext";
import type { Account, LedgerEntry, SaveReceipt, TransferRequestRecord } from "../../shared/types";
import { receiptCounts } from "./draft";

interface ReceiptProps {
  receipt: SaveReceipt;
  accounts: Account[];
  entries: LedgerEntry[];
  onViewLedger: () => void;
  onNewDraft: () => void;
  onOpenTransfers: () => void;
}

export default function Receipt({
  receipt,
  accounts,
  entries,
  onViewLedger,
  onNewDraft,
  onOpenTransfers,
}: ReceiptProps) {
  const [pending, setPending] = useState<TransferRequestRecord[]>([]);
  const [loadingPending, setLoadingPending] = useState(receipt.pending_request_ids.length > 0);
  const { currentMember } = useMemberContext();
  const counts = receiptCounts(receipt);

  useEffect(() => {
    let current = true;
    if (receipt.pending_request_ids.length === 0) {
      setPending([]);
      setLoadingPending(false);
      return () => {
        current = false;
      };
    }
    setLoadingPending(true);
    void (async () => {
      try {
        const result = await api.transferRequests();
        const all = [...result.incoming, ...result.outgoing];
        if (current) {
          setLoadingPending(false);
          setPending(
            receipt.pending_request_ids
              .map((id) => all.find((request) => request.id === id))
              .filter((request): request is TransferRequestRecord => Boolean(request)),
          );
        }
      } catch {
        if (current) setLoadingPending(false);
        // Pending ids still appear below even when their details cannot load.
      }
    })();
    return () => {
      current = false;
    };
  }, [receipt]);

  const accountNames = accounts
    .filter((account) => receipt.accounts_created.includes(account.id))
    .map((account) => account.name);
  const savedEntries = entries.filter((entry) => entry.source_batch_id === receipt.batch_id);

  return (
    <section className="cc-shell cc-receipt" data-testid="cc-receipt">
      <div className="cc-page-heading">
        <p className="section-kicker">Saved</p>
        <h1>Batch receipt</h1>
        <p className="cc-lede">This batch is in your ledger. Anything awaiting approval is listed separately.</p>
      </div>

      <div className="cc-card cc-receipt-summary">
        <h2 data-testid="cc-receipt-saved">
          Saved {counts.accounts} account{counts.accounts === 1 ? "" : "s"}, {counts.entries} entr
          {counts.entries === 1 ? "y" : "ies"}, {counts.transfers} transfer
          {counts.transfers === 1 ? "" : "s"}
        </h2>
        <p className="cc-field-hint">
          Batch {receipt.batch_id} · revision {receipt.revision} · {receipt.created_at.slice(0, 16)}
        </p>
        <p className="cc-field-hint" data-testid="cc-receipt-saver">
          Saved by {currentMember?.name ?? `Member ${receipt.member_id}`}
        </p>
        {accountNames.length > 0 && <p>New accounts: {accountNames.join(", ")}</p>}
        {(savedEntries.length > 0 ||
          receipt.entry_ids.length > 0 ||
          receipt.transfer_ids.length > 0) && (
          <div className="cc-receipt-items" data-testid="cc-receipt-items">
            {savedEntries.length > 0 ? (
              <ul>
                {savedEntries.map((entry) => (
                  <li key={entry.id}>
                    {entry.name || "Entry"} · {formatMinor(entry.amount_minor)}
                  </li>
                ))}
              </ul>
            ) : (
              receipt.entry_ids.length > 0 && (
                <p>Entries: {receipt.entry_ids.map((id) => `#${id}`).join(", ")}</p>
              )
            )}
            {receipt.transfer_ids.length > 0 && (
              <p>Transfers: {receipt.transfer_ids.map((id) => `#${id}`).join(", ")}</p>
            )}
          </div>
        )}
      </div>

      <div className="cc-card" data-testid="cc-receipt-pending">
        <h2>Waiting for approval</h2>
        {counts.pending === 0 ? (
          <p>No transfers were submitted for approval in this batch.</p>
        ) : loadingPending ? (
          <p role="status">Loading pending transfers…</p>
        ) : (
          <ul className="cc-pending-list">
            {receipt.pending_request_ids.map((id) => {
              const request = pending.find((candidate) => candidate.id === id);
              return (
                <li key={id}>
                  <strong>Request #{id}</strong>
                  <span>
                    {request
                      ? `${request.name || "Transfer"} · ${formatMinor(request.amount_minor)} · ${request.requested_date} · ${request.status}`
                      : "Submitted for the receiving member’s approval"}
                  </span>
                </li>
              );
            })}
          </ul>
        )}
        <button className="cc-button" type="button" onClick={onOpenTransfers}>
          Review transfers →
        </button>
      </div>

      <div className="cc-receipt-actions">
        <button className="primary-button" type="button" onClick={onViewLedger}>
          View in Ledger
        </button>
        <button className="cc-button" type="button" onClick={onNewDraft}>
          Start another request
        </button>
      </div>
    </section>
  );
}
