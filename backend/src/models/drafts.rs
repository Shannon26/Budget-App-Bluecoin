use serde::{Deserialize, Serialize};

use crate::date::is_valid_calendar_date;
use crate::models::accounts::{account_type_definition, CREDIT_CARD_ACCOUNT_TYPE};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DraftRowKind {
    #[default]
    Expense,
    Income,
    Transfer,
    NewAccount,
}

impl DraftRowKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Expense => "expense",
            Self::Income => "income",
            Self::Transfer => "transfer",
            Self::NewAccount => "new_account",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DraftRowStatus {
    #[default]
    Ready,
    NeedsInput,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DraftSource {
    #[default]
    Manual,
    Assistant,
}

/// One reviewed ledger row or proposed new account inside a private draft.
///
/// `row_id` is stable and member-scoped so an assistant follow-up can target a
/// single row without touching unrelated manual edits.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct DraftRow {
    pub row_id: String,
    pub ordinal: i64,
    pub kind: DraftRowKind,
    pub name: String,
    pub amount_minor: Option<i64>,
    pub date: Option<String>,
    pub account_id: Option<i64>,
    pub account_name: Option<String>,
    pub to_account_id: Option<i64>,
    pub to_account_name: Option<String>,
    pub to_proposed_row_id: Option<String>,
    pub category_id: Option<i64>,
    pub note: String,
    pub status: DraftRowStatus,
    pub issues: Vec<String>,
    pub manual: bool,
    pub source: DraftSource,
    /// Set on an entry row to reference a `new_account` row in the same draft.
    pub proposed_row_id: Option<String>,
    /// Optional account type when `kind == new_account`.
    pub account_type: Option<String>,
    /// Stated opening balance for a new account.
    pub opening_balance_minor: Option<i64>,
    /// Stated current balance for a new account, reconciled backwards against
    /// the activity the member confirms it includes.
    pub current_balance_minor: Option<i64>,
    pub opening_date: Option<String>,
    pub credit_limit_minor: Option<i64>,
    pub cutoff_day: Option<i64>,
    pub due_day: Option<i64>,
    /// Cross-member transfers become pending requests rather than posted legs.
    pub transfer_request: bool,
}

fn same_endpoint(
    left_id: Option<i64>,
    left_proposed: Option<&str>,
    left_name: Option<&str>,
    right_id: Option<i64>,
    right_proposed: Option<&str>,
    right_name: Option<&str>,
) -> bool {
    if let (Some(left), Some(right)) = (left_id, right_id) {
        return left == right;
    }
    if let (Some(left), Some(right)) = (left_proposed, right_proposed) {
        return left == right;
    }
    left_name.is_some_and(|left| {
        right_name.is_some_and(|right| left.trim().eq_ignore_ascii_case(right.trim()))
    })
}

impl DraftRow {
    /// Recompute unresolved fields from the row's own data. Cross-row references
    /// and database-backed category/ownership checks are added by the store.
    pub fn refresh_issues(&mut self) {
        let mut issues = Vec::new();
        if self.name.trim().is_empty() {
            issues.push("Add a description".to_string());
        }
        match self.kind {
            DraftRowKind::NewAccount => {
                if self.opening_balance_minor.is_none() && self.current_balance_minor.is_none() {
                    issues.push("Add an opening or current balance".to_string());
                }
                if self
                    .opening_date
                    .as_deref()
                    .is_some_and(|date| !is_valid_calendar_date(date))
                {
                    issues.push("Use a valid opening date".to_string());
                }
                if self
                    .account_type
                    .as_deref()
                    .is_some_and(|value| account_type_definition(value).is_none())
                {
                    issues.push("Choose a supported account type".to_string());
                }
                let has_card_metadata = self.credit_limit_minor.is_some()
                    || self.cutoff_day.is_some()
                    || self.due_day.is_some();
                if self.account_type.as_deref() != Some(CREDIT_CARD_ACCOUNT_TYPE)
                    && has_card_metadata
                {
                    issues.push("Credit card fields require a credit card account".to_string());
                }
                if self.credit_limit_minor.is_some_and(|value| value <= 0) {
                    issues.push("Credit limit must be greater than zero".to_string());
                }
                if self
                    .cutoff_day
                    .is_some_and(|value| !(1..=31).contains(&value))
                    || self.due_day.is_some_and(|value| !(1..=31).contains(&value))
                {
                    issues.push("Card days must be between 1 and 31".to_string());
                }
            }
            DraftRowKind::Transfer => {
                if self.amount_minor.is_none() || self.amount_minor == Some(0) {
                    issues.push("Add an amount".to_string());
                }
                if self.account_id.is_none()
                    && self.account_name.is_none()
                    && self.proposed_row_id.is_none()
                {
                    issues.push("Choose a sending account".to_string());
                }
                if self.to_account_id.is_none()
                    && self.to_account_name.is_none()
                    && self.to_proposed_row_id.is_none()
                {
                    issues.push("Choose a receiving account".to_string());
                }
                if same_endpoint(
                    self.account_id,
                    self.proposed_row_id.as_deref(),
                    self.account_name.as_deref(),
                    self.to_account_id,
                    self.to_proposed_row_id.as_deref(),
                    self.to_account_name.as_deref(),
                ) {
                    issues.push("Choose two different transfer accounts".to_string());
                }
            }
            DraftRowKind::Expense | DraftRowKind::Income => {
                if self.amount_minor.is_none() || self.amount_minor == Some(0) {
                    issues.push("Add an amount".to_string());
                }
                if self.account_id.is_none()
                    && self.account_name.is_none()
                    && self.proposed_row_id.is_none()
                {
                    issues.push("Choose an account".to_string());
                }
            }
        }
        if self.amount_minor.is_some_and(|amount| amount < 0) {
            issues.push("Amount must be positive".to_string());
        }
        if self
            .date
            .as_deref()
            .is_none_or(|date| !is_valid_calendar_date(date))
        {
            issues.push("Use a valid date".to_string());
        }
        self.status = if issues.is_empty() {
            DraftRowStatus::Ready
        } else {
            DraftRowStatus::NeedsInput
        };
        self.issues = issues;
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct Draft {
    pub member_id: i64,
    pub revision: i64,
    pub local_date: String,
    pub updated_at: String,
    pub rows: Vec<DraftRow>,
    pub prompts: Vec<DraftPrompt>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub question: Option<DraftQuestion>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DraftPrompt {
    pub submission_id: String,
    pub seq: i64,
    pub role: String,
    pub text: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thinking: Option<String>,
    pub created_at: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DraftQuestionKind {
    RequiredField,
    Target,
    Clarification,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DraftQuestionField {
    Account,
    Amount,
    Date,
    Description,
    Balance,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DraftQuestionTarget {
    pub row_id: String,
    pub label: String,
    pub amount_minor: Option<i64>,
    pub account_name: Option<String>,
}

/// A short, stable follow-up question persisted with the private draft. Target
/// row IDs let the next UI obtain an explicit choice without guessing.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DraftQuestion {
    pub submission_id: String,
    pub kind: DraftQuestionKind,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub field: Option<DraftQuestionField>,
    pub text: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub context: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub row_id: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub targets: Vec<DraftQuestionTarget>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pending_text: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct PromptRequest {
    pub text: String,
    pub client_prompt_id: String,
    #[serde(default)]
    pub local_date: Option<String>,
    #[serde(default)]
    pub target_row_id: Option<String>,
    #[serde(default)]
    pub question_submission_id: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct SaveRequest {
    pub revision: i64,
}

#[derive(Debug, Deserialize)]
pub struct AssignAccountRequest {
    pub row_ids: Vec<String>,
    pub account_id: i64,
}

#[derive(Debug, Deserialize)]
pub struct AliasRequest {
    pub alias: String,
    pub account_id: Option<i64>,
    pub proposed_row_id: Option<String>,
    #[serde(default)]
    pub target_role: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct MemberAliasView {
    pub alias: String,
    pub account_id: Option<i64>,
    pub account_name: Option<String>,
    pub proposed_row_id: Option<String>,
    pub owner_member_id: Option<i64>,
}

#[derive(Debug, Serialize)]
pub struct DraftResponse {
    pub draft: Draft,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub clarification: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub question: Option<DraftQuestion>,
}

#[derive(Debug, Serialize)]
pub struct SaveReceipt {
    pub batch_id: String,
    pub member_id: i64,
    pub revision: i64,
    pub accounts_created: Vec<i64>,
    pub entry_ids: Vec<i64>,
    pub transfer_ids: Vec<i64>,
    pub pending_request_ids: Vec<i64>,
    pub created_at: String,
}

#[derive(Debug, Serialize)]
pub struct OkResponse {
    pub ok: bool,
}
