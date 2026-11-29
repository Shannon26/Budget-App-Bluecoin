use crate::app::AppState;
use crate::error::AppResult;
use crate::models::*;
use axum::extract::{Path, Query, State};
use axum::Json;
use serde::Deserialize;

#[derive(Debug, Deserialize)]
pub(crate) struct AliasDeleteQuery {
    pub alias: String,
}

pub(crate) async fn load_draft(
    State(state): State<AppState>,
    member: MemberId,
) -> AppResult<Json<Draft>> {
    Ok(Json(
        state
            .store
            .load_draft(member.0, state.identity.household_enabled)
            .await?,
    ))
}

pub(crate) async fn append_prompt(
    State(state): State<AppState>,
    member: MemberId,
    Json(body): Json<PromptRequest>,
) -> AppResult<Json<DraftResponse>> {
    let mut draft = state
        .store
        .append_member_prompt(
            member.0,
            &body.client_prompt_id,
            &body.text,
            body.local_date.as_deref(),
            state.identity.household_enabled,
        )
        .await?;
    if let Some(response) = state
        .store
        .resolve_local_follow_up(
            member.0,
            &body.client_prompt_id,
            &body,
            state.identity.household_enabled,
        )
        .await?
    {
        return Ok(Json(response));
    }
    state
        .store
        .prepare_draft_for_assistant(member.0, &mut draft, state.identity.household_enabled)
        .await?;
    let (account_names, category_names) = state
        .store
        .draft_context(member.0, &draft, state.identity.household_enabled)
        .await?;
    let mut request = AssistantRequest {
        text: body.text,
        local_date: draft.local_date.clone(),
        rows: draft.rows.clone(),
        account_names,
        category_names,
    };
    let mut history = state
        .store
        .draft_assistant_history(member.0, &body.client_prompt_id)
        .await?;
    state
        .store
        .redact_assistant_aliases(member.0, &mut request, &mut history)
        .await?;

    let Some(mut prepared) = state
        .assistant
        .prepare(request, history, member.0, &body.client_prompt_id)
        .await
        .ok()
    else {
        return Ok(Json(DraftResponse {
            question: draft.question.clone(),
            draft,
            message: Some(
                "Assistant is unavailable. You can edit rows manually or retry.".to_string(),
            ),
            clarification: None,
        }));
    };

    let message = if prepared.proposal.message.trim().is_empty() {
        None
    } else {
        Some(prepared.proposal.message.clone())
    };
    if let Some(clarification) = prepared.proposal.clarification.take() {
        return Ok(Json(
            state
                .store
                .record_prepared_clarification(
                    member.0,
                    &body.client_prompt_id,
                    message,
                    clarification,
                    &prepared,
                    state.identity.household_enabled,
                )
                .await?,
        ));
    }
    if prepared.proposal.rows.is_empty() && prepared.proposal.edits.is_empty() {
        return Ok(Json(DraftResponse {
            question: draft.question.clone(),
            draft,
            message: Some(
                "Assistant is unavailable. You can edit rows manually or retry.".to_string(),
            ),
            clarification: None,
        }));
    }

    Ok(Json(
        state
            .store
            .apply_prepared_proposal(
                member.0,
                &body.client_prompt_id,
                prepared,
                message,
                state.identity.household_enabled,
            )
            .await?,
    ))
}

pub(crate) async fn add_row(
    State(state): State<AppState>,
    member: MemberId,
    Json(row): Json<DraftRow>,
) -> AppResult<Json<Draft>> {
    Ok(Json(
        state
            .store
            .upsert_row(member.0, row, state.identity.household_enabled)
            .await?,
    ))
}

pub(crate) async fn replace_row(
    State(state): State<AppState>,
    member: MemberId,
    Path(row_id): Path<String>,
    Json(mut row): Json<DraftRow>,
) -> AppResult<Json<Draft>> {
    row.row_id = row_id;
    Ok(Json(
        state
            .store
            .upsert_row(member.0, row, state.identity.household_enabled)
            .await?,
    ))
}

pub(crate) async fn remove_row(
    State(state): State<AppState>,
    member: MemberId,
    Path(row_id): Path<String>,
) -> AppResult<Json<Draft>> {
    Ok(Json(
        state
            .store
            .remove_row(member.0, &row_id, state.identity.household_enabled)
            .await?,
    ))
}

pub(crate) async fn assign_account(
    State(state): State<AppState>,
    member: MemberId,
    Json(body): Json<AssignAccountRequest>,
) -> AppResult<Json<Draft>> {
    Ok(Json(
        state
            .store
            .assign_account(
                member.0,
                &body.row_ids,
                body.account_id,
                state.identity.household_enabled,
            )
            .await?,
    ))
}

pub(crate) async fn remember_alias(
    State(state): State<AppState>,
    member: MemberId,
    Json(body): Json<AliasRequest>,
) -> AppResult<Json<OkResponse>> {
    state
        .store
        .remember_alias(
            member.0,
            &body.alias,
            body.account_id,
            body.proposed_row_id,
            body.target_role,
            state.identity.household_enabled,
        )
        .await?;
    Ok(Json(OkResponse { ok: true }))
}

pub(crate) async fn list_aliases(
    State(state): State<AppState>,
    member: MemberId,
) -> AppResult<Json<Vec<MemberAliasView>>> {
    Ok(Json(state.store.list_aliases(member.0).await?))
}

pub(crate) async fn delete_alias(
    State(state): State<AppState>,
    member: MemberId,
    Query(query): Query<AliasDeleteQuery>,
) -> AppResult<Json<OkResponse>> {
    state.store.delete_alias(member.0, &query.alias).await?;
    Ok(Json(OkResponse { ok: true }))
}

pub(crate) async fn discard(
    State(state): State<AppState>,
    member: MemberId,
) -> AppResult<Json<OkResponse>> {
    state.store.discard(member.0).await?;
    Ok(Json(OkResponse { ok: true }))
}

pub(crate) async fn save(
    State(state): State<AppState>,
    member: MemberId,
    Json(body): Json<SaveRequest>,
) -> AppResult<Json<SaveReceipt>> {
    let receipt = state
        .store
        .save_reviewed(member.0, body.revision, state.identity.household_enabled)
        .await?;
    Ok(Json(receipt))
}
