use crate::app::AppState;
use crate::error::AppResult;
use crate::models::*;
use crate::routes::ensure_household_member;
use axum::extract::Query;
use axum::extract::State;
use axum::Json;

pub(crate) async fn net_earnings(
    State(state): State<AppState>,
    member: MemberId,
    Query(query): Query<NetEarningsReportQuery>,
) -> AppResult<Json<NetEarningsReport>> {
    ensure_household_member(&state, member).await?;
    Ok(Json(
        state
            .store
            .net_earnings_report(
                &query.month,
                member.0,
                state.identity.household_enabled,
                query.scope,
            )
            .await?,
    ))
}

pub(crate) async fn items_summary(
    State(state): State<AppState>,
    member: MemberId,
    Query(query): Query<ItemsSummaryReportQuery>,
) -> AppResult<Json<ItemsSummaryReport>> {
    ensure_household_member(&state, member).await?;
    Ok(Json(
        state
            .store
            .items_summary_report(
                &query.month,
                member.0,
                state.identity.household_enabled,
                query.scope,
            )
            .await?,
    ))
}

pub(crate) async fn label_report(
    State(state): State<AppState>,
    member: MemberId,
    Query(query): Query<LabelReportQuery>,
) -> AppResult<Json<LabelReport>> {
    ensure_household_member(&state, member).await?;
    Ok(Json(
        state
            .store
            .label_report(
                &query.month,
                member.0,
                state.identity.household_enabled,
                query.scope,
            )
            .await?,
    ))
}

pub(crate) async fn daily_summary(
    State(state): State<AppState>,
    member: MemberId,
    Query(query): Query<DailySummaryReportQuery>,
) -> AppResult<Json<DailySummaryReport>> {
    ensure_household_member(&state, member).await?;
    Ok(Json(
        state
            .store
            .daily_summary_report(
                &query.anchor_date,
                member.0,
                state.identity.household_enabled,
                query.scope,
            )
            .await?,
    ))
}

pub(crate) async fn balance_sheet(
    State(state): State<AppState>,
    member: MemberId,
    Query(query): Query<BalanceSheetReportQuery>,
) -> AppResult<Json<BalanceSheetReport>> {
    ensure_household_member(&state, member).await?;
    Ok(Json(
        state
            .store
            .balance_sheet_report(
                &query.month,
                member.0,
                state.identity.household_enabled,
                query.scope,
            )
            .await?,
    ))
}

pub(crate) async fn cash_flow_trend(
    State(state): State<AppState>,
    member: MemberId,
    Query(query): Query<CashFlowTrendQuery>,
) -> AppResult<Json<CashFlowTrendReport>> {
    ensure_household_member(&state, member).await?;
    Ok(Json(
        state
            .store
            .cash_flow_trend(
                &query.month,
                query.months,
                member.0,
                state.identity.household_enabled,
                query.scope,
            )
            .await?,
    ))
}

pub(crate) async fn credit_card(
    State(state): State<AppState>,
    member: MemberId,
    Query(query): Query<CreditCardReportQuery>,
) -> AppResult<Json<CreditCardReport>> {
    ensure_household_member(&state, member).await?;
    Ok(Json(
        state
            .store
            .credit_card_report(
                query.account_id,
                &query.anchor_date,
                member.0,
                state.identity.household_enabled,
                query.scope,
            )
            .await?,
    ))
}
