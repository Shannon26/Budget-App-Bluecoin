use crate::app::AppState;
use crate::error::AppResult;
use crate::models::*;
use crate::routes::ensure_household_member;
use axum::extract::Path;
use axum::extract::State;
use axum::http::StatusCode;
use axum::Json;

pub(crate) async fn list_categories(
    State(state): State<AppState>,
    member: MemberId,
) -> AppResult<Json<Vec<Category>>> {
    ensure_household_member(&state, member).await?;
    Ok(Json(state.store.categories().await?))
}

pub(crate) async fn create_category(
    State(state): State<AppState>,
    member: MemberId,
    Json(request): Json<CategoryRequest>,
) -> AppResult<(StatusCode, Json<Category>)> {
    ensure_household_member(&state, member).await?;
    Ok((
        StatusCode::CREATED,
        Json(state.store.create_category(request).await?),
    ))
}

pub(crate) async fn update_category(
    State(state): State<AppState>,
    member: MemberId,
    Path(id): Path<i64>,
    Json(request): Json<CategoryRequest>,
) -> AppResult<Json<Category>> {
    ensure_household_member(&state, member).await?;
    Ok(Json(state.store.update_category(id, request).await?))
}

pub(crate) async fn delete_category(
    State(state): State<AppState>,
    member: MemberId,
    Path(id): Path<i64>,
) -> AppResult<Json<DeleteCategoryResponse>> {
    ensure_household_member(&state, member).await?;
    Ok(Json(state.store.delete_category(id).await?))
}
