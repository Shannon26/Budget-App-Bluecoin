use super::{
    AccountTypeDefinition, AccountWithBalance, Category, CategoryTotal, Label, LedgerEntry, Member,
    SavedFilter,
};
use serde::Serialize;
use sqlx::FromRow;

#[derive(Debug, Clone, Serialize, FromRow)]
pub struct Totals {
    pub income_minor: i64,
    pub expense_minor: i64,
}

#[derive(Debug, Clone, Serialize)]
pub struct StateResponse {
    pub current_member: Member,
    pub household_enabled: bool,
    pub pending_incoming_requests: usize,
    pub accounts: Vec<AccountWithBalance>,
    pub account_types: Vec<AccountTypeDefinition>,
    pub totals: Totals,
    pub categories: Vec<Category>,
    pub category_totals: Vec<CategoryTotal>,
    pub saved_filters: Vec<SavedFilter>,
    pub labels: Vec<Label>,
    pub entries: Vec<LedgerEntry>,
}
