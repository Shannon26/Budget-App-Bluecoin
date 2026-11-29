use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::drafts::DraftRow;

/// Explicit allowlist of context sent to the assistant. No saved ledger
/// history, balances, or prompt transcript from other drafts is included.
#[derive(Debug, Clone, Serialize)]
pub struct AssistantRequest {
    pub text: String,
    pub local_date: String,
    pub rows: Vec<DraftRow>,
    pub account_names: Vec<AssistantAccountName>,
    pub category_names: Vec<AssistantCategoryName>,
}

/// One prior completed turn from the active draft passed to OpenRouter so the
/// assistant keeps context until the draft is saved or discarded.
#[derive(Debug, Clone)]
pub struct AssistantHistoryTurn {
    pub user_content: String,
    pub assistant_content: String,
    pub reasoning_details: Option<Value>,
}

/// Parsed proposal paired with the exact serialized request, raw assistant
/// response, reasoning blocks, and displayable thinking text for this turn.
#[derive(Debug, Clone, Default)]
pub struct AssistantPrepared {
    pub proposal: AssistantProposal,
    pub outbound_user_content: Option<String>,
    pub raw_content: Option<String>,
    pub reasoning_details: Option<Value>,
    pub thinking: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct AssistantAccountName {
    pub id: i64,
    pub name: String,
    pub owner_name: Option<String>,
    pub read_only: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct AssistantCategoryName {
    pub id: i64,
    pub name: String,
    pub kind: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct AssistantProposal {
    /// New rows to append to the draft.
    pub rows: Vec<DraftRow>,
    /// Targeted replacements keyed by stable draft row ID.
    pub edits: Vec<AssistantRowEdit>,
    pub message: String,
    pub clarification: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct AssistantRowEdit {
    pub row_id: String,
    pub row: DraftRow,
}
