use super::FilterDefinition;
use serde::{Deserialize, Serialize};
use sqlx::{FromRow, Row};

#[derive(Debug, Clone, Serialize)]
pub struct LedgerEntry {
    pub id: i64,
    pub kind: String,
    pub name: String,
    pub note: String,
    pub account_id: i64,
    pub account_name: String,
    pub counterpart_account_id: Option<i64>,
    pub counterpart_account_name: Option<String>,
    pub amount_minor: i64,
    pub occurred_at: String,
    pub category_id: Option<i64>,
    pub category_name: Option<String>,
    pub category_parent_name: Option<String>,
    pub reconciled: bool,
    pub transfer_id: Option<i64>,
    pub labels: Vec<super::Label>,
    pub can_write: bool,
    pub is_cross_member: bool,
    pub saved_by_member_id: Option<i64>,
    pub saved_by_member_name: Option<String>,
    pub source_batch_id: Option<String>,
    pub can_reverse: bool,
    pub already_reversed: bool,
}

impl FromRow<'_, sqlx::sqlite::SqliteRow> for LedgerEntry {
    fn from_row(row: &sqlx::sqlite::SqliteRow) -> Result<Self, sqlx::Error> {
        Ok(Self {
            id: row.try_get("id")?,
            kind: row.try_get("kind")?,
            name: row.try_get("name")?,
            note: row.try_get("note")?,
            account_id: row.try_get("account_id")?,
            account_name: row.try_get("account_name")?,
            counterpart_account_id: row.try_get("counterpart_account_id")?,
            counterpart_account_name: row.try_get("counterpart_account_name")?,
            amount_minor: row.try_get("amount_minor")?,
            occurred_at: row.try_get("occurred_at")?,
            category_id: row.try_get("category_id")?,
            category_name: row.try_get("category_name")?,
            category_parent_name: row.try_get("category_parent_name")?,
            reconciled: row.try_get("reconciled")?,
            transfer_id: row.try_get("transfer_id")?,
            labels: Vec::new(),
            can_write: false,
            is_cross_member: false,
            saved_by_member_id: None,
            saved_by_member_name: None,
            source_batch_id: None,
            can_reverse: false,
            already_reversed: false,
        })
    }
}

#[derive(Debug, Clone, Serialize, FromRow)]
pub struct DailyTotal {
    pub date: String,
    pub income_minor: i64,
    pub expense_minor: i64,
    pub transfer_minor: i64,
}

#[derive(Debug, Clone, Serialize)]
pub struct LedgerPage {
    pub entries: Vec<LedgerEntry>,
    pub daily_totals: Vec<DailyTotal>,
    pub total_count: usize,
    pub next_offset: Option<usize>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct LedgerPaginationQuery {
    #[serde(default)]
    pub limit: Option<usize>,
    #[serde(default)]
    pub offset: Option<usize>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct LedgerPageQuery {
    #[serde(default)]
    pub search: Option<String>,
    #[serde(default)]
    pub date_from: Option<String>,
    #[serde(default)]
    pub date_to: Option<String>,
    #[serde(default)]
    pub account_id: Option<i64>,
    #[serde(default)]
    pub category_id: Option<i64>,
    #[serde(default)]
    pub uncategorized: Option<bool>,
    #[serde(default)]
    pub reconciled: Option<bool>,
    #[serde(default)]
    pub amount_min_minor: Option<i64>,
    #[serde(default)]
    pub amount_max_minor: Option<i64>,
    #[serde(default)]
    pub batch_id: Option<String>,
    #[serde(default)]
    pub scope: crate::models::AccountScope,
    #[serde(default)]
    pub limit: Option<usize>,
    #[serde(default)]
    pub offset: Option<usize>,
}

impl LedgerPageQuery {
    pub fn into_filter(self) -> FilterDefinition {
        FilterDefinition {
            search: self.search,
            date_from: self.date_from,
            date_to: self.date_to,
            account_id: self.account_id,
            category_id: self.category_id,
            uncategorized: self.uncategorized,
            reconciled: self.reconciled,
            amount_min_minor: self.amount_min_minor,
            amount_max_minor: self.amount_max_minor,
            batch_id: self.batch_id,
        }
    }
}
