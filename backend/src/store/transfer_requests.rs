use super::Store;
use crate::date::{date_only, is_valid_calendar_date};
use crate::error::{AppError, AppResult};
use crate::models::*;
use chrono::Utc;
use sqlx::sqlite::SqliteRow;
use sqlx::{Executor, Row, Sqlite, SqliteConnection};
use std::collections::{HashMap, HashSet};

/// Module-level entry point used by the Command Center batch save, which
/// calls this helper by its module path inside its own transaction.
pub(super) async fn create_request_in(
    executor: &mut SqliteConnection,
    input: NewTransferRequest,
) -> AppResult<i64> {
    Store::create_request_in(executor, input).await
}

impl Store {
    /// Owner of an account, bound to the caller's executor so a batch or an
    /// approval validates the same state it writes. `None` means the account
    /// has not been assigned yet (legacy accounts remain writable here).
    async fn account_owner_in<'e, E>(executor: E, account_id: i64) -> AppResult<Option<i64>>
    where
        E: Executor<'e, Database = Sqlite>,
    {
        sqlx::query_scalar::<_, Option<i64>>("SELECT owner_member_id FROM accounts WHERE id = ?")
            .bind(account_id)
            .fetch_optional(executor)
            .await?
            .ok_or_else(|| AppError::NotFound(format!("account {account_id} was not found")))
    }

    fn ensure_endpoint_owner(owner: Option<i64>, expected: i64, endpoint: &str) -> AppResult<()> {
        match owner {
            Some(owner) if owner == expected => Ok(()),
            Some(_) => Err(AppError::Conflict(format!(
                "the {endpoint} account belongs to another household member"
            ))),
            None => Ok(()),
        }
    }

    fn record_from_row(row: &SqliteRow) -> AppResult<TransferRequestRecord> {
        let status: String = row.try_get("status")?;
        let status = match status.as_str() {
            "pending" => RequestStatus::Pending,
            "approved" => RequestStatus::Approved,
            "declined" => RequestStatus::Declined,
            "canceled" => RequestStatus::Canceled,
            _ => {
                return Err(AppError::Conflict(
                    "transfer request has an unknown status".to_string(),
                ))
            }
        };
        let labels_json: Option<String> = row.try_get("labels_json")?;
        let label_ids = labels_json
            .as_deref()
            .and_then(|value| serde_json::from_str::<Vec<i64>>(value).ok())
            .unwrap_or_default();
        Ok(TransferRequestRecord {
            id: row.try_get("id")?,
            source_account_id: row.try_get("source_account_id")?,
            source_account_name: row.try_get("source_account_name")?,
            destination_account_id: row.try_get("destination_account_id")?,
            destination_account_name: row.try_get("destination_account_name")?,
            amount_minor: row.try_get("amount_minor")?,
            name: row.try_get("name")?,
            note: row.try_get("note")?,
            requested_date: row.try_get("requested_date")?,
            sender_member_id: row.try_get("sender_member_id")?,
            recipient_member_id: row.try_get("recipient_member_id")?,
            status,
            source_batch_id: row.try_get("source_batch_id")?,
            original_transfer_id: row.try_get("original_transfer_id")?,
            created_at: row.try_get("created_at")?,
            decided_at: row.try_get("decided_at")?,
            decided_by_member_id: row.try_get("decided_by_member_id")?,
            posted_transfer_id: row.try_get("posted_transfer_id")?,
            can_reverse: false,
            already_reversed: false,
            is_legacy: false,
            labels: Vec::new(),
            label_ids,
        })
    }

    async fn attach_request_labels(&self, requests: &mut [TransferRequestRecord]) -> AppResult<()> {
        let labels = sqlx::query_as::<_, (i64, String)>("SELECT id, name FROM labels")
            .fetch_all(&self.pool)
            .await?
            .into_iter()
            .map(|(id, name)| (id, Label { id, name }))
            .collect::<HashMap<_, _>>();
        for request in requests {
            request.labels = request
                .label_ids
                .iter()
                .filter_map(|id| labels.get(id).cloned())
                .collect();
        }
        Ok(())
    }

    /// Read a request (with account names) on any executor, including the
    /// approval transaction.
    pub(super) async fn request_row<'e, E>(executor: E, id: i64) -> AppResult<TransferRequestRecord>
    where
        E: Executor<'e, Database = Sqlite>,
    {
        sqlx::query(
            "SELECT tr.id, tr.source_account_id, src.name AS source_account_name,
                    tr.destination_account_id, dst.name AS destination_account_name,
                    tr.amount_minor, tr.name, tr.note, tr.requested_date,
                    tr.sender_member_id, tr.recipient_member_id, tr.status,
                    tr.source_batch_id, tr.original_transfer_id, tr.created_at,
                    tr.decided_at, tr.decided_by_member_id, tr.posted_transfer_id, tr.labels_json
             FROM transfer_requests tr
             JOIN accounts src ON src.id = tr.source_account_id
             JOIN accounts dst ON dst.id = tr.destination_account_id
             WHERE tr.id = ?",
        )
        .bind(id)
        .fetch_optional(executor)
        .await?
        .map(|row| Self::record_from_row(&row))
        .transpose()?
        .ok_or_else(|| AppError::NotFound(format!("transfer request {id} was not found")))
    }

    async fn pending_request_row<'e, E>(
        executor: E,
        id: i64,
    ) -> AppResult<Option<TransferRequestRecord>>
    where
        E: Executor<'e, Database = Sqlite>,
    {
        sqlx::query(
            "SELECT tr.id, tr.source_account_id, src.name AS source_account_name,
                    tr.destination_account_id, dst.name AS destination_account_name,
                    tr.amount_minor, tr.name, tr.note, tr.requested_date,
                    tr.sender_member_id, tr.recipient_member_id, tr.status,
                    tr.source_batch_id, tr.original_transfer_id, tr.created_at,
                    tr.decided_at, tr.decided_by_member_id, tr.posted_transfer_id, tr.labels_json
             FROM transfer_requests tr
             JOIN accounts src ON src.id = tr.source_account_id
             JOIN accounts dst ON dst.id = tr.destination_account_id
             WHERE tr.id = ? AND tr.status = 'pending'",
        )
        .bind(id)
        .fetch_optional(executor)
        .await?
        .map(|row| Self::record_from_row(&row))
        .transpose()
    }

    /// Executor-bound insert shared with the Command Center batch save. The
    /// request is stored with no ledger effect until it is approved.
    pub(super) async fn create_request_in(
        executor: &mut SqliteConnection,
        input: NewTransferRequest,
    ) -> AppResult<i64> {
        Store::validate_amount(input.amount_minor)?;
        if input.source_account_id == input.destination_account_id {
            return Err(AppError::BadRequest(
                "source and destination accounts must be different".to_string(),
            ));
        }
        if input.sender_member_id == input.recipient_member_id {
            return Err(AppError::BadRequest(
                "sender and recipient must be different members".to_string(),
            ));
        }
        if !is_valid_calendar_date(&input.requested_date) {
            return Err(AppError::BadRequest(
                "requested_date must be a valid YYYY-MM-DD calendar date".to_string(),
            ));
        }
        let note = Store::clean_note(Some(input.note))?;
        let name = Store::clean_name(input.name, &note, "Transfer")?;

        let source = Store::load_account(&mut *executor, input.source_account_id).await?;
        let destination = Store::load_account(&mut *executor, input.destination_account_id).await?;
        if source.currency != destination.currency {
            return Err(AppError::Conflict(
                "cross-currency transfers are not supported in this milestone".to_string(),
            ));
        }

        // The batch path does not know whether household enforcement is on, so
        // validate ownership whenever an account has an assigned owner.
        let source_owner = Self::account_owner_in(&mut *executor, input.source_account_id).await?;
        let destination_owner =
            Self::account_owner_in(&mut *executor, input.destination_account_id).await?;
        Self::ensure_endpoint_owner(source_owner, input.sender_member_id, "source")?;
        Self::ensure_endpoint_owner(destination_owner, input.recipient_member_id, "destination")?;

        for member_id in [input.sender_member_id, input.recipient_member_id] {
            let exists = sqlx::query_scalar::<_, i64>("SELECT COUNT(*) FROM members WHERE id = ?")
                .bind(member_id)
                .fetch_one(&mut *executor)
                .await?;
            if exists == 0 {
                return Err(AppError::BadRequest(format!(
                    "member {member_id} was not found"
                )));
            }
        }

        let label_ids = Store::validate_label_ids(&mut *executor, input.labels).await?;
        let labels_json = serde_json::to_string(&label_ids)
            .map_err(|error| AppError::BadRequest(error.to_string()))?;
        let created_at = Utc::now().to_rfc3339();
        let id = sqlx::query_scalar::<_, i64>(
            "INSERT INTO transfer_requests
                (source_account_id, destination_account_id, amount_minor, name, note,
                 requested_date, sender_member_id, recipient_member_id, status,
                 source_batch_id, original_transfer_id, created_at, labels_json)
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, 'pending', ?, ?, ?, ?)
             RETURNING id",
        )
        .bind(input.source_account_id)
        .bind(input.destination_account_id)
        .bind(input.amount_minor)
        .bind(&name)
        .bind(&note)
        .bind(&input.requested_date)
        .bind(input.sender_member_id)
        .bind(input.recipient_member_id)
        .bind(input.source_batch_id)
        .bind(input.original_transfer_id)
        .bind(&created_at)
        .bind(labels_json)
        .fetch_one(&mut *executor)
        .await?;
        Ok(id)
    }

    async fn requests_for(
        &self,
        member_id: i64,
        incoming: bool,
    ) -> AppResult<Vec<TransferRequestRecord>> {
        let member_column = if incoming {
            "tr.recipient_member_id"
        } else {
            "tr.sender_member_id"
        };
        let sql = format!(
            "SELECT tr.id, tr.source_account_id, src.name AS source_account_name,
                    tr.destination_account_id, dst.name AS destination_account_name,
                    tr.amount_minor, tr.name, tr.note, tr.requested_date,
                    tr.sender_member_id, tr.recipient_member_id, tr.status,
                    tr.source_batch_id, tr.original_transfer_id, tr.created_at,
                    tr.decided_at, tr.decided_by_member_id, tr.posted_transfer_id, tr.labels_json
             FROM transfer_requests tr
             JOIN accounts src ON src.id = tr.source_account_id
             JOIN accounts dst ON dst.id = tr.destination_account_id
             WHERE {member_column} = ?
             ORDER BY tr.created_at DESC, tr.id DESC"
        );
        let rows = sqlx::query(&sql)
            .bind(member_id)
            .fetch_all(&self.pool)
            .await?;
        rows.iter().map(Self::record_from_row).collect()
    }

    pub async fn pending_incoming_count(&self, member_id: i64) -> AppResult<usize> {
        let count = sqlx::query_scalar::<_, i64>(
            "SELECT COUNT(*) FROM transfer_requests
             WHERE recipient_member_id = ? AND status = 'pending'",
        )
        .bind(member_id)
        .fetch_one(&self.pool)
        .await?;
        usize::try_from(count)
            .map_err(|_| AppError::Conflict("pending request count is too large".to_string()))
    }

    fn annotate_reversal_eligibility(
        request: &mut TransferRequestRecord,
        member_id: i64,
        reversed_transfer_ids: &HashSet<i64>,
    ) {
        request.already_reversed = request
            .posted_transfer_id
            .is_some_and(|id| reversed_transfer_ids.contains(&id));
        request.can_reverse = request.status == RequestStatus::Approved
            && request.original_transfer_id.is_none()
            && request.posted_transfer_id.is_some()
            && request.recipient_member_id == member_id
            && !request.already_reversed;
    }

    async fn legacy_posted_transfers(&self) -> AppResult<Vec<TransferRequestRecord>> {
        let rows = sqlx::query(
            "SELECT t.id, t.from_account_id, src.name AS source_account_name,
                    t.to_account_id, dst.name AS destination_account_name,
                    t.amount_minor, t.name, t.note, t.occurred_at,
                    src.owner_member_id AS source_owner_member_id,
                    dst.owner_member_id AS destination_owner_member_id
             FROM transfers t
             JOIN accounts src ON src.id = t.from_account_id
             JOIN accounts dst ON dst.id = t.to_account_id
             WHERE src.owner_member_id IS NOT NULL
               AND dst.owner_member_id IS NOT NULL
               AND src.owner_member_id <> dst.owner_member_id
               AND NOT EXISTS (
                   SELECT 1 FROM transfer_requests tr WHERE tr.posted_transfer_id = t.id
               )
             ORDER BY t.occurred_at DESC, t.id DESC",
        )
        .fetch_all(&self.pool)
        .await?;
        rows.iter()
            .map(|row| {
                let source_owner: i64 = row.try_get("source_owner_member_id")?;
                let destination_owner: i64 = row.try_get("destination_owner_member_id")?;
                let occurred_at: String = row.try_get("occurred_at")?;
                let transfer_id: i64 = row.try_get("id")?;
                Ok(TransferRequestRecord {
                    id: transfer_id,
                    source_account_id: row.try_get("from_account_id")?,
                    source_account_name: row.try_get("source_account_name")?,
                    destination_account_id: row.try_get("to_account_id")?,
                    destination_account_name: row.try_get("destination_account_name")?,
                    amount_minor: row.try_get("amount_minor")?,
                    name: row.try_get("name")?,
                    note: row.try_get("note")?,
                    requested_date: date_only(&occurred_at).unwrap_or(occurred_at.clone()),
                    sender_member_id: source_owner,
                    recipient_member_id: destination_owner,
                    status: RequestStatus::Approved,
                    source_batch_id: None,
                    original_transfer_id: None,
                    created_at: occurred_at,
                    decided_at: None,
                    decided_by_member_id: None,
                    posted_transfer_id: Some(transfer_id),
                    can_reverse: false,
                    already_reversed: false,
                    is_legacy: true,
                    labels: Vec::new(),
                    label_ids: Vec::new(),
                })
            })
            .collect::<AppResult<Vec<_>>>()
    }

    /// Incoming and outgoing requests for a member, newest first. Counts include
    /// pending requests only; historical decisions remain visible in the lists.
    pub async fn list_requests(&self, member_id: i64) -> AppResult<TransferRequestsResponse> {
        let mut incoming = self.requests_for(member_id, true).await?;
        let mut outgoing = self.requests_for(member_id, false).await?;
        let mut legacy_posted_transfers = self.legacy_posted_transfers().await?;
        let reversed_transfer_ids = sqlx::query_scalar::<_, i64>(
            "SELECT original_transfer_id FROM transfer_requests
             WHERE status = 'approved' AND original_transfer_id IS NOT NULL",
        )
        .fetch_all(&self.pool)
        .await?
        .into_iter()
        .collect::<HashSet<_>>();
        for request in incoming
            .iter_mut()
            .chain(outgoing.iter_mut())
            .chain(legacy_posted_transfers.iter_mut())
        {
            Self::annotate_reversal_eligibility(request, member_id, &reversed_transfer_ids);
        }
        self.attach_request_labels(&mut incoming).await?;
        self.attach_request_labels(&mut outgoing).await?;
        self.attach_request_labels(&mut legacy_posted_transfers)
            .await?;
        Ok(TransferRequestsResponse {
            incoming_count: incoming
                .iter()
                .filter(|request| request.status == RequestStatus::Pending)
                .count(),
            outgoing_count: outgoing
                .iter()
                .filter(|request| request.status == RequestStatus::Pending)
                .count(),
            incoming,
            outgoing,
            legacy_posted_transfers,
        })
    }

    /// Only the sender or the recipient may read a request.
    pub async fn request_detail(
        &self,
        member_id: i64,
        id: i64,
    ) -> AppResult<TransferRequestRecord> {
        let mut request = sqlx::query(
            "SELECT tr.id, tr.source_account_id, src.name AS source_account_name,
                    tr.destination_account_id, dst.name AS destination_account_name,
                    tr.amount_minor, tr.name, tr.note, tr.requested_date,
                    tr.sender_member_id, tr.recipient_member_id, tr.status,
                    tr.source_batch_id, tr.original_transfer_id, tr.created_at,
                    tr.decided_at, tr.decided_by_member_id, tr.posted_transfer_id, tr.labels_json
             FROM transfer_requests tr
             JOIN accounts src ON src.id = tr.source_account_id
             JOIN accounts dst ON dst.id = tr.destination_account_id
             WHERE tr.id = ? AND (tr.sender_member_id = ? OR tr.recipient_member_id = ?)",
        )
        .bind(id)
        .bind(member_id)
        .bind(member_id)
        .fetch_optional(&self.pool)
        .await?
        .map(|row| Self::record_from_row(&row))
        .transpose()?
        .ok_or_else(|| AppError::NotFound(format!("transfer request {id} was not found")))?;
        self.attach_request_labels(std::slice::from_mut(&mut request))
            .await?;
        Ok(request)
    }

    /// Approve, decline, or cancel a pending request. The whole read/validate/
    /// post/decide sequence is serialized so only one terminal decision and at
    /// most one posted transfer can result.
    pub async fn decide(
        &self,
        member_id: i64,
        id: i64,
        decision: &str,
    ) -> AppResult<DecisionResponse> {
        let status = match decision {
            "approve" => "approved",
            "decline" => "declined",
            "cancel" => "canceled",
            _ => {
                return Err(AppError::BadRequest(
                    "decision must be approve, decline, or cancel".to_string(),
                ))
            }
        };
        let approving = decision == "approve";

        let mut transaction = self.pool.begin_with("BEGIN IMMEDIATE").await?;
        let pending = Self::pending_request_row(&mut *transaction, id).await?;
        let Some(pending) = pending else {
            // Distinguish an unknown request from one already decided by a
            // competing action: the latter is a conflict, never a 500.
            Self::request_row(&mut *transaction, id).await?;
            return Err(AppError::Conflict(format!(
                "transfer request {id} is no longer pending"
            )));
        };

        if approving || decision == "decline" {
            if pending.recipient_member_id != member_id {
                return Err(AppError::Conflict(
                    "only the receiving member can approve or decline this request".to_string(),
                ));
            }
        } else if pending.sender_member_id != member_id {
            return Err(AppError::Conflict(
                "only the sending member can cancel this request".to_string(),
            ));
        }

        let posted_transfer_id = if approving {
            Store::load_account(&mut *transaction, pending.source_account_id).await?;
            Store::load_account(&mut *transaction, pending.destination_account_id).await?;
            let source_owner =
                Self::account_owner_in(&mut *transaction, pending.source_account_id).await?;
            let destination_owner =
                Self::account_owner_in(&mut *transaction, pending.destination_account_id).await?;
            Self::ensure_endpoint_owner(source_owner, pending.sender_member_id, "source")?;
            Self::ensure_endpoint_owner(
                destination_owner,
                pending.recipient_member_id,
                "destination",
            )?;

            if let Some(original_transfer_id) = pending.original_transfer_id {
                let approved_reversals = sqlx::query_scalar::<_, i64>(
                    "SELECT COUNT(*) FROM transfer_requests
                     WHERE original_transfer_id = ? AND status = 'approved'",
                )
                .bind(original_transfer_id)
                .fetch_one(&mut *transaction)
                .await?;
                if approved_reversals > 0 {
                    return Err(AppError::Conflict(
                        "an approved reversal already exists for this transfer".to_string(),
                    ));
                }
            }

            Some(
                Store::write_transfer(
                    &mut *transaction,
                    TransferRequest {
                        from_account_id: pending.source_account_id,
                        to_account_id: pending.destination_account_id,
                        amount_minor: pending.amount_minor,
                        name: pending.name.clone(),
                        note: Some(pending.note.clone()),
                        reconciled: false,
                        occurred_at: Some(format!("{}T12:00:00", pending.requested_date)),
                        labels: Some(pending.label_ids.clone()),
                    },
                    Some(member_id),
                    pending.source_batch_id.as_deref(),
                )
                .await?,
            )
        } else {
            None
        };

        let decided_at = Utc::now().to_rfc3339();
        let updated = sqlx::query(
            "UPDATE transfer_requests
             SET status = ?, decided_at = ?, decided_by_member_id = ?, posted_transfer_id = ?
             WHERE id = ? AND status = 'pending'",
        )
        .bind(status)
        .bind(&decided_at)
        .bind(member_id)
        .bind(posted_transfer_id)
        .bind(id)
        .execute(&mut *transaction)
        .await?;
        if updated.rows_affected() == 0 {
            return Err(AppError::Conflict(format!(
                "transfer request {id} is no longer pending"
            )));
        }
        transaction.commit().await?;

        let request = self.request_detail(member_id, id).await?;
        Ok(DecisionResponse {
            request,
            posted_transfer_id,
        })
    }

    /// Submit an approved reversal of a posted transfer. The direction is
    /// swapped: the reversal's source is the original destination, so its
    /// current owner initiates it, and the original source's current owner is
    /// the recipient.
    pub async fn reverse_transfer(
        &self,
        member_id: i64,
        transfer_id: i64,
    ) -> AppResult<TransferRequestRecord> {
        let mut transaction = self.pool.begin_with("BEGIN IMMEDIATE").await?;
        let original = sqlx::query(
            "SELECT t.from_account_id, t.to_account_id, t.amount_minor, t.name, t.note,
                    t.occurred_at, src.owner_member_id AS source_owner_member_id,
                    dst.owner_member_id AS destination_owner_member_id
             FROM transfers t
             JOIN accounts src ON src.id = t.from_account_id
             JOIN accounts dst ON dst.id = t.to_account_id
             WHERE t.id = ?",
        )
        .bind(transfer_id)
        .fetch_optional(&mut *transaction)
        .await?
        .ok_or_else(|| AppError::NotFound(format!("transfer {transfer_id} was not found")))?;

        let is_reversal = sqlx::query_scalar::<_, i64>(
            "SELECT COUNT(*) FROM transfer_requests
             WHERE posted_transfer_id = ? AND original_transfer_id IS NOT NULL",
        )
        .bind(transfer_id)
        .fetch_one(&mut *transaction)
        .await?;
        if is_reversal > 0 {
            return Err(AppError::Conflict(
                "a reversal transfer cannot itself be reversed".to_string(),
            ));
        }

        let from_account_id: i64 = original.try_get("from_account_id")?;
        let to_account_id: i64 = original.try_get("to_account_id")?;
        let amount_minor: i64 = original.try_get("amount_minor")?;
        let name: String = original.try_get("name")?;
        let note: String = original.try_get("note")?;
        let occurred_at: String = original.try_get("occurred_at")?;
        let source_owner: Option<i64> = original.try_get("source_owner_member_id")?;
        let destination_owner: Option<i64> = original.try_get("destination_owner_member_id")?;

        let requested_date = date_only(&occurred_at).ok_or_else(|| {
            AppError::BadRequest("the original transfer has no valid calendar date".to_string())
        })?;

        // The initiator must currently control the account the reversal sends
        // from. Unowned legacy accounts stay eligible (default member when
        // household enforcement is off).
        Self::ensure_endpoint_owner(destination_owner, member_id, "reversal source")?;
        // The reversal's destination needs an assigned recipient owner.
        let recipient_member_id = source_owner.ok_or_else(|| {
            AppError::Conflict(
                "the receiving account has no assigned owner; assign ownership first".to_string(),
            )
        })?;

        let approved_reversals = sqlx::query_scalar::<_, i64>(
            "SELECT COUNT(*) FROM transfer_requests
             WHERE original_transfer_id = ? AND status = 'approved'",
        )
        .bind(transfer_id)
        .fetch_one(&mut *transaction)
        .await?;
        if approved_reversals > 0 {
            return Err(AppError::Conflict(
                "an approved reversal already exists for this transfer".to_string(),
            ));
        }

        let id = Self::create_request_in(
            &mut transaction,
            NewTransferRequest {
                source_account_id: to_account_id,
                destination_account_id: from_account_id,
                amount_minor,
                name,
                note,
                requested_date,
                sender_member_id: member_id,
                recipient_member_id,
                source_batch_id: None,
                original_transfer_id: Some(transfer_id),
                labels: None,
            },
        )
        .await?;
        transaction.commit().await?;
        self.request_detail(member_id, id).await
    }
}
