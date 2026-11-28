use super::Store;
use crate::error::{AppError, AppResult};
use crate::models::*;
use chrono::Utc;
use sqlx::SqliteConnection;

impl Store {
    pub(super) async fn write_transfer(
        transaction: &mut SqliteConnection,
        request: TransferRequest,
        saved_by_member_id: Option<i64>,
        source_batch_id: Option<&str>,
    ) -> AppResult<i64> {
        Store::validate_amount(request.amount_minor)?;
        if request.from_account_id == request.to_account_id {
            return Err(AppError::BadRequest(
                "from and to accounts must be different".to_string(),
            ));
        }
        let note = Store::clean_note(request.note)?;
        let name = Store::clean_name(request.name, &note, "Transfer")?;
        let occurred_at = Store::clean_timestamp(request.occurred_at)?;
        let label_ids = Store::validate_label_ids(&mut *transaction, request.labels).await?;
        let created_at = Utc::now().to_rfc3339();

        let from_account = Store::load_account(&mut *transaction, request.from_account_id).await?;
        let to_account = Store::load_account(&mut *transaction, request.to_account_id).await?;
        if from_account.currency != to_account.currency {
            return Err(AppError::Conflict(
                "cross-currency transfers are not supported in this milestone".to_string(),
            ));
        }

        let transfer_id = sqlx::query_scalar::<_, i64>(
            "INSERT INTO transfers
                (from_account_id, to_account_id, amount_minor, name, reconciled, note, occurred_at, created_at, saved_by_member_id, source_batch_id)
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
             RETURNING id",
        )
        .bind(request.from_account_id)
        .bind(request.to_account_id)
        .bind(request.amount_minor)
        .bind(&name)
        .bind(request.reconciled)
        .bind(&note)
        .bind(&occurred_at)
        .bind(&created_at)
        .bind(saved_by_member_id)
        .bind(source_batch_id)
        .fetch_one(&mut *transaction)
        .await?;

        for (kind, account_id) in [
            ("transfer_out", request.from_account_id),
            ("transfer_in", request.to_account_id),
        ] {
            sqlx::query(
                "INSERT INTO entries
                    (kind, account_id, amount_minor, name, category_id, reconciled, note, occurred_at, created_at, transfer_id, saved_by_member_id, source_batch_id)
                 VALUES (?, ?, ?, ?, NULL, ?, ?, ?, ?, ?, ?, ?)",
            )
            .bind(kind)
            .bind(account_id)
            .bind(request.amount_minor)
            .bind(&name)
            .bind(request.reconciled)
            .bind(&note)
            .bind(&occurred_at)
            .bind(&created_at)
            .bind(transfer_id)
            .bind(saved_by_member_id)
            .bind(source_batch_id)
            .execute(&mut *transaction)
            .await?;
        }

        Store::replace_transfer_labels(&mut *transaction, transfer_id, label_ids).await?;
        Ok(transfer_id)
    }

    #[allow(dead_code)]
    pub async fn create_transfer(&self, request: TransferRequest) -> AppResult<TransferResponse> {
        let mut transaction = self.pool.begin_with("BEGIN IMMEDIATE").await?;
        let id = Self::write_transfer(&mut transaction, request.clone(), None, None).await?;
        transaction.commit().await?;
        Ok(TransferResponse {
            id,
            from_account_id: request.from_account_id,
            to_account_id: request.to_account_id,
            amount_minor: request.amount_minor,
        })
    }

    pub async fn create_transfer_attributed(
        &self,
        request: TransferRequest,
        member_id: i64,
    ) -> AppResult<TransferResponse> {
        let mut transaction = self.pool.begin_with("BEGIN IMMEDIATE").await?;
        let id =
            Self::write_transfer(&mut transaction, request.clone(), Some(member_id), None).await?;
        transaction.commit().await?;
        Ok(TransferResponse {
            id,
            from_account_id: request.from_account_id,
            to_account_id: request.to_account_id,
            amount_minor: request.amount_minor,
        })
    }

    /// Post same-owner transfers immediately. When household enforcement is on
    /// and the destination belongs to another member, create a pending request
    /// in the same serialized transaction instead. Pending requests never write
    /// ledger entries or change balances; approval applies their labels and
    /// posts both legs with `reconciled = false`.
    pub async fn create_transfer_or_request(
        &self,
        request: TransferRequest,
        member_id: i64,
        enforce: bool,
    ) -> AppResult<TransferCreateResponse> {
        let mut transaction = self.pool.begin_with("BEGIN IMMEDIATE").await?;
        Self::ensure_account_write_in(
            &mut *transaction,
            enforce,
            member_id,
            request.from_account_id,
        )
        .await?;
        let destination_owner = sqlx::query_scalar::<_, Option<i64>>(
            "SELECT owner_member_id FROM accounts WHERE id = ?",
        )
        .bind(request.to_account_id)
        .fetch_optional(&mut *transaction)
        .await?
        .ok_or_else(|| {
            AppError::NotFound(format!("account {} was not found", request.to_account_id))
        })?;
        let source = Store::load_account(&mut *transaction, request.from_account_id).await?;
        let destination = Store::load_account(&mut *transaction, request.to_account_id).await?;
        if source.currency != destination.currency {
            return Err(AppError::Conflict(
                "cross-currency transfers are not supported in this milestone".to_string(),
            ));
        }

        if let Some(recipient_member_id) =
            destination_owner.filter(|owner| enforce && *owner != member_id)
        {
            let occurred_at = Store::clean_timestamp(request.occurred_at.clone())?;
            let requested_date = crate::date::date_only(&occurred_at).ok_or_else(|| {
                AppError::BadRequest("occurred_at must have a valid calendar date".to_string())
            })?;
            let pending_request_id = crate::store::transfer_requests::create_request_in(
                &mut transaction,
                NewTransferRequest {
                    source_account_id: request.from_account_id,
                    destination_account_id: request.to_account_id,
                    amount_minor: request.amount_minor,
                    name: request.name.clone(),
                    note: request.note.clone().unwrap_or_default(),
                    requested_date,
                    sender_member_id: member_id,
                    recipient_member_id,
                    source_batch_id: None,
                    original_transfer_id: None,
                    labels: request.labels.clone(),
                },
            )
            .await?;
            transaction.commit().await?;
            return Ok(TransferCreateResponse::Pending {
                pending_request_id,
                status: "pending".to_string(),
            });
        }

        Self::ensure_account_write_in(&mut *transaction, enforce, member_id, request.to_account_id)
            .await?;
        let id =
            Self::write_transfer(&mut transaction, request.clone(), Some(member_id), None).await?;
        transaction.commit().await?;
        Ok(TransferCreateResponse::Posted(TransferResponse {
            id,
            from_account_id: request.from_account_id,
            to_account_id: request.to_account_id,
            amount_minor: request.amount_minor,
        }))
    }

    pub async fn update_transfer(&self, id: i64, request: TransferRequest) -> AppResult<()> {
        let mut transaction = self.pool.begin_with("BEGIN IMMEDIATE").await?;
        let exists = sqlx::query_scalar::<_, i64>("SELECT COUNT(*) FROM transfers WHERE id = ?")
            .bind(id)
            .fetch_one(&mut *transaction)
            .await?;
        if exists == 0 {
            return Err(AppError::NotFound(format!("transfer {id} was not found")));
        }

        Store::validate_amount(request.amount_minor)?;
        if request.from_account_id == request.to_account_id {
            return Err(AppError::BadRequest(
                "from and to accounts must be different".to_string(),
            ));
        }
        let note = Store::clean_note(request.note)?;
        let name = Store::clean_name(request.name, &note, "Transfer")?;
        let occurred_at = Store::clean_timestamp(request.occurred_at)?;
        let label_ids = Store::validate_label_ids(&mut transaction, request.labels).await?;
        let from = Store::load_account(&mut *transaction, request.from_account_id).await?;
        let to = Store::load_account(&mut *transaction, request.to_account_id).await?;
        if from.currency != to.currency {
            return Err(AppError::Conflict(
                "cross-currency transfers are not supported in this milestone".to_string(),
            ));
        }

        sqlx::query(
            "UPDATE transfers
             SET from_account_id = ?, to_account_id = ?, amount_minor = ?, name = ?,
                 reconciled = ?, note = ?, occurred_at = ?
             WHERE id = ?",
        )
        .bind(request.from_account_id)
        .bind(request.to_account_id)
        .bind(request.amount_minor)
        .bind(&name)
        .bind(request.reconciled)
        .bind(&note)
        .bind(&occurred_at)
        .bind(id)
        .execute(&mut *transaction)
        .await?;

        for (kind, account_id) in [
            ("transfer_out", request.from_account_id),
            ("transfer_in", request.to_account_id),
        ] {
            sqlx::query(
                "UPDATE entries
                 SET account_id = ?, amount_minor = ?, name = ?, reconciled = ?,
                     note = ?, occurred_at = ?
                 WHERE transfer_id = ? AND kind = ?",
            )
            .bind(account_id)
            .bind(request.amount_minor)
            .bind(&name)
            .bind(request.reconciled)
            .bind(&note)
            .bind(&occurred_at)
            .bind(id)
            .bind(kind)
            .execute(&mut *transaction)
            .await?;
        }
        Store::replace_transfer_labels(&mut transaction, id, label_ids).await?;
        transaction.commit().await?;
        Ok(())
    }

    pub async fn duplicate_transfer(&self, id: i64, member_id: i64) -> AppResult<i64> {
        let entry = self.transfer_detail(id).await?;
        self.create_transfer_attributed(
            TransferRequest {
                from_account_id: entry.account_id,
                to_account_id: entry.counterpart_account_id.unwrap(),
                amount_minor: entry.amount_minor,
                name: entry.name,
                reconciled: entry.reconciled,
                note: Some(entry.note),
                occurred_at: Some(entry.occurred_at),
                labels: Some(entry.labels.into_iter().map(|label| label.id).collect()),
            },
            member_id,
        )
        .await
        .map(|response| response.id)
    }

    pub async fn delete_transfer(&self, id: i64) -> AppResult<()> {
        let mut transaction = self.pool.begin().await?;
        let result = sqlx::query("DELETE FROM transfers WHERE id = ?")
            .bind(id)
            .execute(&mut *transaction)
            .await?;
        if result.rows_affected() == 0 {
            return Err(AppError::NotFound(format!("transfer {id} was not found")));
        }
        transaction.commit().await?;
        Ok(())
    }

    pub async fn set_transfer_reconciled(&self, id: i64, reconciled: bool) -> AppResult<()> {
        let mut transaction = self.pool.begin().await?;
        let transfer_result = sqlx::query("UPDATE transfers SET reconciled = ? WHERE id = ?")
            .bind(reconciled)
            .bind(id)
            .execute(&mut *transaction)
            .await?;
        if transfer_result.rows_affected() == 0 {
            return Err(AppError::NotFound(format!("transfer {id} was not found")));
        }
        sqlx::query("UPDATE entries SET reconciled = ? WHERE transfer_id = ?")
            .bind(reconciled)
            .bind(id)
            .execute(&mut *transaction)
            .await?;
        transaction.commit().await?;
        Ok(())
    }
}
