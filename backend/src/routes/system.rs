use crate::app::AppState;
use crate::error::AppResult;
use crate::models::*;
use axum::extract::{Query, State};
use axum::Json;
use serde::Deserialize;

#[derive(Debug, Deserialize)]
pub(crate) struct StateQuery {
    #[serde(default)]
    pub scope: crate::models::AccountScope,
}

pub(crate) async fn health(State(state): State<AppState>) -> Json<serde_json::Value> {
    Json(serde_json::json!({
        "status": "ok",
        "household_enabled": state.identity.household_enabled
    }))
}

pub(crate) async fn get_state(
    State(state): State<AppState>,
    member: MemberId,
    Query(query): Query<StateQuery>,
) -> AppResult<Json<StateResponse>> {
    crate::routes::ensure_household_member(&state, member).await?;
    Ok(Json(
        state
            .store
            .state(member.0, state.identity.household_enabled, query.scope)
            .await?,
    ))
}
