use crate::app::AppState;
use crate::csv;
use crate::error::AppResult;
use crate::models::*;
use crate::routes::ensure_household_member;
use axum::extract::Query;
use axum::extract::State;
use axum::http::header;
use axum::response::{IntoResponse, Response};
use axum::Json;

pub(crate) async fn ledger(
    State(state): State<AppState>,
    member: MemberId,
    Query(page): Query<LedgerPageQuery>,
) -> AppResult<Json<LedgerPage>> {
    ensure_household_member(&state, member).await?;
    let scope = page.scope;
    let limit = page.limit;
    let offset = page.offset;
    let mut result = state
        .store
        .ledger_scoped(
            page.into_filter(),
            limit,
            offset,
            Some(member.0),
            state.identity.household_enabled,
            scope,
        )
        .await?;
    state
        .store
        .annotate_ledger_entries(
            &mut result.entries,
            member.0,
            state.identity.household_enabled,
        )
        .await?;
    Ok(Json(result))
}

pub(crate) async fn invalid_date_expenses(
    State(state): State<AppState>,
    member: MemberId,
    Query(page): Query<LedgerPaginationQuery>,
) -> AppResult<Json<LedgerPage>> {
    ensure_household_member(&state, member).await?;
    let mut result = state
        .store
        .invalid_date_expenses(page.limit, page.offset)
        .await?;
    state
        .store
        .annotate_ledger_entries(
            &mut result.entries,
            member.0,
            state.identity.household_enabled,
        )
        .await?;
    Ok(Json(result))
}

pub(crate) async fn export_ledger(
    State(state): State<AppState>,
    member: MemberId,
    Query(page): Query<LedgerPageQuery>,
) -> AppResult<Response> {
    ensure_household_member(&state, member).await?;
    let scope = page.scope;
    let entries = state
        .store
        .ledger_entries_scoped(
            page.into_filter(),
            Some(member.0),
            state.identity.household_enabled,
            scope,
        )
        .await?;
    let body = csv::ledger_csv(&entries);
    Ok((
        [
            (header::CONTENT_TYPE, "text/csv; charset=utf-8"),
            (
                header::CONTENT_DISPOSITION,
                "attachment; filename=\"paisa-ledger.csv\"",
            ),
        ],
        body,
    )
        .into_response())
}
