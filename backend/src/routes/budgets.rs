use crate::app::AppState;
use crate::error::AppResult;
use crate::models::*;
use crate::routes::ensure_household_member;
use axum::extract::Path;
use axum::extract::Query;
use axum::extract::State;
use axum::Json;

pub(crate) async fn list_category_budgets(
    State(state): State<AppState>,
    member: MemberId,
    Query(query): Query<CategoryBudgetQuery>,
) -> AppResult<Json<MonthlyCategoryBudgets>> {
    ensure_household_member(&state, member).await?;
    Ok(Json(
        state.store.monthly_category_budgets(&query.month).await?,
    ))
}

pub(crate) async fn set_overall_budget(
    State(state): State<AppState>,
    member: MemberId,
    Query(query): Query<CategoryBudgetQuery>,
    Json(request): Json<OverallBudgetRequest>,
) -> AppResult<Json<MonthlyCategoryBudgets>> {
    ensure_household_member(&state, member).await?;
    Ok(Json(
        state
            .store
            .set_overall_budget(&query.month, request.amount_minor)
            .await?,
    ))
}

pub(crate) async fn remove_overall_budget(
    State(state): State<AppState>,
    member: MemberId,
    Query(query): Query<CategoryBudgetQuery>,
) -> AppResult<Json<MonthlyCategoryBudgets>> {
    ensure_household_member(&state, member).await?;
    Ok(Json(state.store.remove_overall_budget(&query.month).await?))
}

pub(crate) async fn set_category_budget(
    State(state): State<AppState>,
    member: MemberId,
    Path(category_id): Path<i64>,
    Query(query): Query<CategoryBudgetQuery>,
    Json(request): Json<CategoryBudgetRequest>,
) -> AppResult<Json<MonthlyCategoryBudgets>> {
    ensure_household_member(&state, member).await?;
    Ok(Json(
        state
            .store
            .set_category_budget(category_id, &query.month, request.amount_minor)
            .await?,
    ))
}

pub(crate) async fn remove_category_budget(
    State(state): State<AppState>,
    member: MemberId,
    Path(category_id): Path<i64>,
    Query(query): Query<CategoryBudgetQuery>,
) -> AppResult<Json<MonthlyCategoryBudgets>> {
    ensure_household_member(&state, member).await?;
    Ok(Json(
        state
            .store
            .remove_category_budget(category_id, &query.month)
            .await?,
    ))
}
