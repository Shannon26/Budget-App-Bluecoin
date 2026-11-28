pub(crate) mod accounts;
pub(crate) mod assistant_usage;
pub(crate) mod budgets;
pub(crate) mod categories;
pub(crate) mod drafts;
pub(crate) mod filters;
pub(crate) mod household;
pub(crate) mod labels;
pub(crate) mod ledger;
pub(crate) mod reports;
pub(crate) mod system;
pub(crate) mod transactions;
pub(crate) mod transfer_requests;
pub(crate) mod transfers;

use crate::app::AppState;
use crate::error::{AppError, AppResult};
use crate::models::MemberId;

pub(crate) async fn ensure_household_member(state: &AppState, member: MemberId) -> AppResult<()> {
    if state.identity.household_enabled && !state.store.member_exists(member.0).await? {
        return Err(AppError::Unauthorized(
            "household membership is required".to_string(),
        ));
    }
    Ok(())
}
