//! Private, member-scoped drafts and the atomic reviewed batch save.

use super::Store;
use crate::date::{date_only, is_valid_calendar_date};
use crate::draft_follow_up::{
    choice_hint, contains_phrase, correction, is_explicit_addition, normalize, target_matches,
    Correction, TargetHint,
};
use crate::error::{AppError, AppResult};
use crate::models::*;
use chrono::Utc;
use serde_json::Value;
use sqlx::{Executor, Sqlite, SqliteConnection};
use std::collections::{HashMap, HashSet};

fn now_string() -> String {
    Utc::now().to_rfc3339()
}

fn today_string() -> String {
    Utc::now().format("%Y-%m-%d").to_string()
}

#[derive(Debug, Clone)]
struct LocalAccountChoice {
    name: String,
    account_id: Option<i64>,
    proposed_row_id: Option<String>,
    source_eligible: bool,
}

impl LocalAccountChoice {
    fn target_key(&self) -> String {
        match (self.account_id, self.proposed_row_id.as_deref()) {
            (Some(id), _) => format!("account:{id}"),
            (None, Some(row_id)) => format!("proposed:{row_id}"),
            _ => format!("name:{}", normalize(&self.name)),
        }
    }
}

fn status_str(status: DraftRowStatus) -> &'static str {
    match status {
        DraftRowStatus::Ready => "ready",
        DraftRowStatus::NeedsInput => "needs_input",
    }
}

fn decode_row(json: &str) -> AppResult<DraftRow> {
    serde_json::from_str(json)
        .map_err(|_| AppError::Conflict("a stored draft row is invalid".to_string()))
}

fn decode_receipt(json: &str) -> AppResult<SaveReceipt> {
    let value: Value = serde_json::from_str(json)
        .map_err(|_| AppError::Conflict("a stored save receipt is invalid".to_string()))?;
    let invalid = || AppError::Conflict("a stored save receipt is invalid".to_string());
    let text = |key: &str| {
        value
            .get(key)
            .and_then(Value::as_str)
            .map(str::to_string)
            .ok_or_else(invalid)
    };
    let number = |key: &str| value.get(key).and_then(Value::as_i64).ok_or_else(invalid);
    let ids = |key: &str| -> AppResult<Vec<i64>> {
        value
            .get(key)
            .and_then(Value::as_array)
            .map(|items| items.iter().filter_map(Value::as_i64).collect())
            .ok_or_else(invalid)
    };
    Ok(SaveReceipt {
        batch_id: text("batch_id")?,
        member_id: number("member_id")?,
        revision: number("revision")?,
        accounts_created: ids("accounts_created")?,
        entry_ids: ids("entry_ids")?,
        transfer_ids: ids("transfer_ids")?,
        pending_request_ids: ids("pending_request_ids")?,
        created_at: text("created_at")?,
    })
}

fn encode_json(value: &impl serde::Serialize) -> AppResult<String> {
    serde_json::to_string(value)
        .map_err(|_| AppError::Conflict("draft data could not be serialized".to_string()))
}

fn names_match(left: Option<&str>, right: &str) -> bool {
    left.is_some_and(|value| value.trim().eq_ignore_ascii_case(right.trim()))
}

fn normalize_alias(value: &str) -> String {
    value
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}

fn redact_history_user_json(
    input: &str,
    pairs: &[(String, String)],
    ambiguous: &[String],
) -> String {
    if let Ok(mut value) = serde_json::from_str::<Value>(input) {
        let mut changed = false;
        if let Some(obj) = value.as_object_mut() {
            if let Some(Value::String(text)) = obj.get_mut("text") {
                let redacted = redact_plain_text(text, pairs, ambiguous);
                if redacted != *text {
                    *text = redacted;
                    changed = true;
                }
            }
            if let Some(Value::Array(rows)) = obj.get_mut("rows") {
                for row in rows {
                    changed |= redact_row_account_fields(row, pairs, ambiguous);
                }
            }
        }
        if changed {
            if let Ok(serialized) = serde_json::to_string(&value) {
                return serialized;
            }
        }
        return input.to_string();
    }
    redact_plain_text(input, pairs, ambiguous)
}

fn redact_history_assistant_json(
    input: &str,
    pairs: &[(String, String)],
    ambiguous: &[String],
) -> String {
    if let Ok(mut value) = serde_json::from_str::<Value>(input) {
        let mut changed = false;
        if let Some(obj) = value.as_object_mut() {
            for key in ["message", "clarification"] {
                if let Some(Value::String(text)) = obj.get_mut(key) {
                    let redacted = redact_plain_text(text, pairs, ambiguous);
                    if redacted != *text {
                        *text = redacted;
                        changed = true;
                    }
                }
            }
            if let Some(Value::Array(rows)) = obj.get_mut("rows") {
                for row in rows {
                    changed |= redact_row_account_fields(row, pairs, ambiguous);
                }
            }
            if let Some(Value::Array(edits)) = obj.get_mut("edits") {
                for edit in edits {
                    if let Some(row) = edit.get_mut("row") {
                        changed |= redact_row_account_fields(row, pairs, ambiguous);
                    }
                }
            }
        }
        if changed {
            if let Ok(serialized) = serde_json::to_string(&value) {
                return serialized;
            }
        }
        return input.to_string();
    }
    redact_plain_text(input, pairs, ambiguous)
}

fn redact_row_account_fields(
    row: &mut Value,
    pairs: &[(String, String)],
    ambiguous: &[String],
) -> bool {
    let Some(obj) = row.as_object_mut() else {
        return false;
    };
    let mut changed = false;
    for field in ["account_name", "to_account_name"] {
        let Some(Value::String(name)) = obj.get(field) else {
            continue;
        };
        let normalized = normalize_alias(name);
        if let Some((_, replacement)) = pairs.iter().find(|(alias, _)| *alias == normalized) {
            if name != replacement {
                obj.insert(field.to_string(), Value::String(replacement.clone()));
                changed = true;
            }
        } else if ambiguous.contains(&normalized) {
            obj.insert(field.to_string(), Value::Null);
            changed = true;
        }
    }
    changed
}

fn redact_plain_text(input: &str, pairs: &[(String, String)], ambiguous: &[String]) -> String {
    let mut output = input.to_string();
    for (alias, replacement) in pairs {
        output = replace_alias_phrase(&output, alias, replacement);
    }
    for alias in ambiguous {
        output = replace_alias_phrase(&output, alias, "an account");
    }
    output
}

fn replace_alias_phrase(input: &str, alias: &str, replacement: &str) -> String {
    let alias_words = alias.split_whitespace().collect::<Vec<_>>();
    if alias_words.is_empty() {
        return input.to_string();
    }
    let mut words = Vec::<(usize, usize, &str)>::new();
    let mut start = None;
    for (index, character) in input.char_indices() {
        if character.is_whitespace() {
            if let Some(word_start) = start.take() {
                words.push((word_start, index, &input[word_start..index]));
            }
        } else if start.is_none() {
            start = Some(index);
        }
    }
    if let Some(word_start) = start {
        words.push((word_start, input.len(), &input[word_start..]));
    }
    let mut output = String::new();
    let mut cursor = 0;
    let mut index = 0;
    while index < words.len() {
        let matches = index + alias_words.len() <= words.len()
            && alias_words
                .iter()
                .zip(&words[index..])
                .all(|(expected, (_, _, actual))| expected.eq_ignore_ascii_case(actual));
        if matches {
            output.push_str(&input[cursor..words[index].0]);
            output.push_str(replacement);
            cursor = words[index + alias_words.len() - 1].1;
            index += alias_words.len();
        } else {
            index += 1;
        }
    }
    if cursor == 0 {
        input.to_string()
    } else {
        output.push_str(&input[cursor..]);
        output
    }
}

fn push_row_issue(row: &mut DraftRow, issue: &str) {
    if !row.issues.iter().any(|existing| existing == issue) {
        row.issues.push(issue.to_string());
    }
}

fn source_uses_new_account(row: &DraftRow, new_row_id: &str, new_name: &str) -> bool {
    row.proposed_row_id.as_deref() == Some(new_row_id)
        || names_match(row.account_name.as_deref(), new_name)
}

fn destination_uses_new_account(row: &DraftRow, new_row_id: &str, new_name: &str) -> bool {
    row.to_proposed_row_id.as_deref() == Some(new_row_id)
        || names_match(row.to_account_name.as_deref(), new_name)
}

impl Store {
    async fn ensure_draft_in<'e, E>(executor: E, member_id: i64, local_date: &str) -> AppResult<()>
    where
        E: Executor<'e, Database = Sqlite>,
    {
        sqlx::query(
            "INSERT OR IGNORE INTO drafts (member_id, revision, local_date, updated_at)
             VALUES (?, 0, ?, ?)",
        )
        .bind(member_id)
        .bind(local_date)
        .bind(now_string())
        .execute(executor)
        .await?;
        Ok(())
    }

    async fn bump_revision_in<'e, E>(executor: E, member_id: i64) -> AppResult<()>
    where
        E: Executor<'e, Database = Sqlite>,
    {
        sqlx::query(
            "UPDATE drafts SET revision = revision + 1, updated_at = ? WHERE member_id = ?",
        )
        .bind(now_string())
        .bind(member_id)
        .execute(executor)
        .await?;
        Ok(())
    }

    async fn draft_meta_in<'e, E>(
        executor: E,
        member_id: i64,
    ) -> AppResult<Option<(i64, String, String, Option<String>)>>
    where
        E: Executor<'e, Database = Sqlite>,
    {
        sqlx::query_as::<_, (i64, String, String, Option<String>)>(
            "SELECT revision, local_date, updated_at, question_json FROM drafts WHERE member_id = ?",
        )
        .bind(member_id)
        .fetch_optional(executor)
        .await
        .map_err(AppError::from)
    }

    async fn draft_rows_in<'e, E>(executor: E, member_id: i64) -> AppResult<Vec<DraftRow>>
    where
        E: Executor<'e, Database = Sqlite>,
    {
        let stored = sqlx::query_as::<_, (String, i64, String)>(
            "SELECT row_id, ordinal, data_json FROM draft_rows
             WHERE member_id = ? ORDER BY ordinal, row_id",
        )
        .bind(member_id)
        .fetch_all(executor)
        .await?;
        stored
            .into_iter()
            .map(|(row_id, ordinal, data_json)| {
                let mut row = decode_row(&data_json)?;
                row.row_id = row_id;
                row.ordinal = ordinal;
                Ok(row)
            })
            .collect()
    }

    async fn draft_prompts_in<'e, E>(executor: E, member_id: i64) -> AppResult<Vec<DraftPrompt>>
    where
        E: Executor<'e, Database = Sqlite>,
    {
        let stored = sqlx::query_as::<_, (String, i64, String, String, Option<String>, String)>(
            "SELECT submission_id, seq, role, text, thinking, created_at FROM draft_prompts
             WHERE member_id = ? ORDER BY created_at, rowid, seq",
        )
        .bind(member_id)
        .fetch_all(executor)
        .await?;
        Ok(stored
            .into_iter()
            .map(
                |(submission_id, seq, role, text, thinking, created_at)| DraftPrompt {
                    submission_id,
                    seq,
                    role,
                    text,
                    thinking,
                    created_at,
                },
            )
            .collect())
    }

    fn draft_from_parts(
        member_id: i64,
        meta: Option<(i64, String, String, Option<String>)>,
        rows: Vec<DraftRow>,
        prompts: Vec<DraftPrompt>,
    ) -> AppResult<Draft> {
        let (revision, local_date, updated_at, question_json) =
            meta.unwrap_or_else(|| (0, today_string(), now_string(), None));
        let question = question_json
            .map(|json| {
                serde_json::from_str(&json).map_err(|_| {
                    AppError::Conflict("a stored draft question is invalid".to_string())
                })
            })
            .transpose()?;
        Ok(Draft {
            member_id,
            revision,
            local_date,
            updated_at,
            rows,
            prompts,
            question,
        })
    }

    async fn refresh_draft_rows_in(
        executor: &mut SqliteConnection,
        member_id: i64,
        enforce: bool,
        rows: &mut [DraftRow],
    ) -> AppResult<()> {
        let new_account_ids = rows
            .iter()
            .filter(|row| row.kind == DraftRowKind::NewAccount)
            .map(|row| row.row_id.clone())
            .collect::<HashSet<_>>();
        let mut proposed_names = HashMap::<String, Vec<String>>::new();
        for row in rows
            .iter()
            .filter(|row| row.kind == DraftRowKind::NewAccount)
        {
            proposed_names
                .entry(normalize_alias(&row.name))
                .or_default()
                .push(row.row_id.clone());
        }
        let categories = sqlx::query_as::<_, (i64, String, Option<String>)>(
            "SELECT id, kind, archived_at FROM categories",
        )
        .fetch_all(&mut *executor)
        .await?
        .into_iter()
        .map(|(id, kind, archived_at)| (id, (kind, archived_at.is_some())))
        .collect::<HashMap<_, _>>();
        let owners =
            sqlx::query_as::<_, (i64, Option<i64>)>("SELECT id, owner_member_id FROM accounts")
                .fetch_all(&mut *executor)
                .await?
                .into_iter()
                .collect::<HashMap<_, _>>();
        let mut names = HashMap::<String, Vec<i64>>::new();
        for (id, name) in sqlx::query_as::<_, (i64, String)>("SELECT id, name FROM accounts")
            .fetch_all(&mut *executor)
            .await?
        {
            names.entry(normalize_alias(&name)).or_default().push(id);
        }
        let mut aliases = HashMap::<String, Vec<(Option<i64>, Option<String>)>>::new();
        for (alias, account_id, proposed_row_id) in
            sqlx::query_as::<_, (String, Option<i64>, Option<String>)>(
                "SELECT alias, account_id, proposed_row_id FROM member_aliases WHERE member_id = ?",
            )
            .bind(member_id)
            .fetch_all(&mut *executor)
            .await?
        {
            aliases
                .entry(normalize_alias(&alias))
                .or_default()
                .push((account_id, proposed_row_id));
        }
        let endpoint_identity = |id: Option<i64>, proposed: Option<&str>, name: Option<&str>| {
            if let Some(id) = id {
                return Some(format!("id:{id}"));
            }
            if let Some(proposed) = proposed {
                return new_account_ids
                    .contains(proposed)
                    .then(|| format!("proposed:{proposed}"));
            }
            let normalized = name?.trim().to_lowercase();
            let ids = names.get(&normalized)?;
            if ids.len() == 1 {
                Some(format!("id:{}", ids[0]))
            } else {
                Some(format!("name:{normalized}"))
            }
        };
        let endpoint_owner = |id: Option<i64>, proposed: Option<&str>, name: Option<&str>| {
            if let Some(id) = id {
                return owners.get(&id).copied().flatten();
            }
            if let Some(proposed) = proposed {
                return new_account_ids.contains(proposed).then_some(member_id);
            }
            let ids = name.and_then(|name| names.get(&normalize_alias(name)))?;
            (ids.len() == 1)
                .then(|| owners.get(&ids[0]).copied().flatten())
                .flatten()
        };
        for row in rows {
            let mut alias_issue = None;
            if row.kind != DraftRowKind::NewAccount {
                if enforce
                    && row
                        .account_id
                        .is_some_and(|id| owners.get(&id).copied().flatten() != Some(member_id))
                {
                    alias_issue = Some("Choose one of your own accounts for this row");
                }
                if row.account_id.is_none() && row.proposed_row_id.is_none() {
                    if let Some(name) = row.account_name.as_deref() {
                        let normalized = normalize_alias(name);
                        match aliases.get(&normalized) {
                            Some(targets) if targets.len() == 1 => {
                                let (account_id, proposed_row_id) = &targets[0];
                                if let Some(account_id) = account_id {
                                    let owner = owners.get(account_id).copied().flatten();
                                    if !enforce || owner == Some(member_id) {
                                        row.account_id = Some(*account_id);
                                        row.account_name = None;
                                    } else {
                                        alias_issue = Some(
                                            "This nickname targets another member’s account and can only be used as a transfer destination",
                                        );
                                    }
                                } else if let Some(proposed_row_id) = proposed_row_id {
                                    row.proposed_row_id = Some(proposed_row_id.clone());
                                    row.account_name = None;
                                }
                            }
                            Some(_) => {
                                alias_issue = Some("This nickname is ambiguous");
                            }
                            None => {
                                if let Some(ids) = proposed_names.get(&normalized) {
                                    if ids.len() == 1 {
                                        row.proposed_row_id = Some(ids[0].clone());
                                        row.account_name = None;
                                    } else {
                                        alias_issue = Some("Account name is ambiguous");
                                    }
                                } else {
                                    match names.get(&normalized) {
                                        Some(ids) if ids.len() == 1 => {
                                            if enforce
                                                && owners.get(&ids[0]).copied().flatten()
                                                    != Some(member_id)
                                            {
                                                alias_issue = Some(
                                                    "Choose one of your own accounts for this row",
                                                );
                                            }
                                        }
                                        Some(_) => alias_issue = Some("Account name is ambiguous"),
                                        None => alias_issue = Some("Account name was not found"),
                                    }
                                }
                            }
                        }
                    }
                }
                if row.kind == DraftRowKind::Transfer
                    && row.to_account_id.is_none()
                    && row.to_proposed_row_id.is_none()
                {
                    if let Some(name) = row.to_account_name.as_deref() {
                        let normalized = normalize_alias(name);
                        match aliases.get(&normalized) {
                            Some(targets) if targets.len() == 1 => {
                                let (account_id, proposed_row_id) = &targets[0];
                                if let Some(account_id) = account_id {
                                    let owner = owners.get(account_id).copied().flatten();
                                    if !enforce || owner.is_some() {
                                        row.to_account_id = Some(*account_id);
                                        row.to_account_name = None;
                                    } else {
                                        alias_issue = Some(
                                            "This nickname targets an account without an owner",
                                        );
                                    }
                                } else if let Some(proposed_row_id) = proposed_row_id {
                                    row.to_proposed_row_id = Some(proposed_row_id.clone());
                                    row.to_account_name = None;
                                }
                            }
                            Some(_) => {
                                alias_issue = Some("This nickname is ambiguous");
                            }
                            None => {
                                if let Some(ids) = proposed_names.get(&normalized) {
                                    if ids.len() == 1 {
                                        row.to_proposed_row_id = Some(ids[0].clone());
                                        row.to_account_name = None;
                                    } else {
                                        alias_issue = Some("Account name is ambiguous");
                                    }
                                } else {
                                    match names.get(&normalized) {
                                        Some(ids) if ids.len() == 1 => {}
                                        Some(_) => alias_issue = Some("Account name is ambiguous"),
                                        None => alias_issue = Some("Account name was not found"),
                                    }
                                }
                            }
                        }
                    }
                }
            }
            row.refresh_issues();
            if let Some(issue) = alias_issue {
                push_row_issue(row, issue);
            }
            if row.kind == DraftRowKind::NewAccount {
                row.account_id = None;
                row.account_name = None;
                row.to_account_id = None;
                row.to_account_name = None;
                row.to_proposed_row_id = None;
                row.proposed_row_id = None;
                row.category_id = None;
                row.amount_minor = None;
            }
            if row.kind != DraftRowKind::NewAccount {
                if row
                    .proposed_row_id
                    .as_deref()
                    .is_some_and(|id| !new_account_ids.contains(id))
                {
                    push_row_issue(row, "The proposed sending account was not created");
                }
                if row.kind == DraftRowKind::Transfer
                    && row
                        .to_proposed_row_id
                        .as_deref()
                        .is_some_and(|id| !new_account_ids.contains(id))
                {
                    push_row_issue(row, "The proposed receiving account was not created");
                }
                if let Some(category_id) = row.category_id {
                    let valid = categories
                        .get(&category_id)
                        .is_some_and(|(kind, archived)| {
                            !archived
                                && *kind
                                    == match row.kind {
                                        DraftRowKind::Income => "income",
                                        DraftRowKind::Expense => "expense",
                                        _ => "",
                                    }
                        });
                    if !valid {
                        push_row_issue(row, "Choose an active category matching this entry type");
                    }
                }
            }
            if row.kind == DraftRowKind::Transfer {
                let source_identity = endpoint_identity(
                    row.account_id,
                    row.proposed_row_id.as_deref(),
                    row.account_name.as_deref(),
                );
                let destination_identity = endpoint_identity(
                    row.to_account_id,
                    row.to_proposed_row_id.as_deref(),
                    row.to_account_name.as_deref(),
                );
                if source_identity.is_some()
                    && source_identity == destination_identity
                    && !row
                        .issues
                        .iter()
                        .any(|issue| issue == "Choose two different transfer accounts")
                {
                    push_row_issue(row, "Choose two different transfer accounts");
                }
                let source_owner = endpoint_owner(
                    row.account_id,
                    row.proposed_row_id.as_deref(),
                    row.account_name.as_deref(),
                );
                let destination_owner = endpoint_owner(
                    row.to_account_id,
                    row.to_proposed_row_id.as_deref(),
                    row.to_account_name.as_deref(),
                );
                row.transfer_request = enforce
                    && source_owner == Some(member_id)
                    && destination_owner.is_some_and(|owner| owner != member_id);
            } else {
                row.transfer_request = false;
            }
            row.status = if row.issues.is_empty() {
                DraftRowStatus::Ready
            } else {
                DraftRowStatus::NeedsInput
            };
        }
        Ok(())
    }

    async fn read_draft(&self, member_id: i64, enforce: bool) -> AppResult<Draft> {
        let meta = Self::draft_meta_in(&self.pool, member_id).await?;
        let mut rows = Self::draft_rows_in(&self.pool, member_id).await?;
        let mut connection = self.pool.acquire().await?;
        Self::refresh_draft_rows_in(&mut connection, member_id, enforce, &mut rows).await?;
        let prompts = Self::draft_prompts_in(&self.pool, member_id).await?;
        Ok(Self::draft_from_parts(member_id, meta, rows, prompts)?)
    }

    async fn write_row_in<'e, E>(
        executor: E,
        member_id: i64,
        row: &DraftRow,
        now: &str,
    ) -> AppResult<()>
    where
        E: Executor<'e, Database = Sqlite>,
    {
        sqlx::query(
            "INSERT INTO draft_rows
                (member_id, row_id, ordinal, kind, data_json, status, updated_at)
             VALUES (?, ?, ?, ?, ?, ?, ?)
             ON CONFLICT(member_id, row_id) DO UPDATE SET
                ordinal = excluded.ordinal,
                kind = excluded.kind,
                data_json = excluded.data_json,
                status = excluded.status,
                updated_at = excluded.updated_at",
        )
        .bind(member_id)
        .bind(&row.row_id)
        .bind(row.ordinal)
        .bind(row.kind.as_str())
        .bind(encode_json(row)?)
        .bind(status_str(row.status))
        .bind(now)
        .execute(executor)
        .await?;
        Ok(())
    }

    async fn insert_prompt_in<'e, E>(
        executor: E,
        member_id: i64,
        submission_id: &str,
        seq: i64,
        role: &str,
        text: &str,
    ) -> AppResult<()>
    where
        E: Executor<'e, Database = Sqlite>,
    {
        sqlx::query(
            "INSERT OR IGNORE INTO draft_prompts
                (member_id, submission_id, seq, role, text, created_at)
             VALUES (?, ?, ?, ?, ?, ?)",
        )
        .bind(member_id)
        .bind(submission_id)
        .bind(seq)
        .bind(role)
        .bind(text)
        .bind(now_string())
        .execute(executor)
        .await?;
        Ok(())
    }

    async fn write_question_in(
        executor: &mut SqliteConnection,
        member_id: i64,
        question: Option<&DraftQuestion>,
    ) -> AppResult<()> {
        let json = question.map(encode_json).transpose()?;
        sqlx::query("UPDATE drafts SET question_json = ? WHERE member_id = ?")
            .bind(json)
            .bind(member_id)
            .execute(&mut *executor)
            .await?;
        Ok(())
    }

    async fn response_recorded_in(
        executor: &mut SqliteConnection,
        member_id: i64,
        submission_id: &str,
    ) -> AppResult<bool> {
        Ok(sqlx::query_scalar::<_, i64>(
            "SELECT COUNT(*) FROM draft_prompts
             WHERE member_id = ? AND submission_id = ? AND role = 'assistant'",
        )
        .bind(member_id)
        .bind(submission_id)
        .fetch_one(&mut *executor)
        .await?
            > 0)
    }

    async fn current_response_in(
        executor: &mut SqliteConnection,
        member_id: i64,
        enforce: bool,
    ) -> AppResult<DraftResponse> {
        let meta = Self::draft_meta_in(&mut *executor, member_id).await?;
        let mut rows = Self::draft_rows_in(&mut *executor, member_id).await?;
        Self::refresh_draft_rows_in(executor, member_id, enforce, &mut rows).await?;
        let prompts = Self::draft_prompts_in(&mut *executor, member_id).await?;
        let draft = Self::draft_from_parts(member_id, meta, rows, prompts)?;
        Ok(DraftResponse {
            question: draft.question.clone(),
            draft,
            message: None,
            clarification: None,
        })
    }

    fn question_amount(amount_minor: i64) -> String {
        format!("₹{}.{:02}", amount_minor / 100, amount_minor % 100)
    }

    fn question_context(row: &DraftRow) -> String {
        match row.amount_minor {
            Some(amount) => format!("{} · {}", row.name, Self::question_amount(amount)),
            None => row.name.clone(),
        }
    }

    fn question_target(row: &DraftRow) -> DraftQuestionTarget {
        DraftQuestionTarget {
            row_id: row.row_id.clone(),
            label: Self::question_context(row),
            amount_minor: row.amount_minor,
            account_name: row.account_name.clone(),
        }
    }

    fn required_question_for_row(submission_id: &str, row: &DraftRow) -> Option<DraftQuestion> {
        let field = if row.name.trim().is_empty() {
            DraftQuestionField::Description
        } else if row.kind != DraftRowKind::NewAccount
            && row.account_id.is_none()
            && row.proposed_row_id.is_none()
            && row.account_name.is_none()
        {
            DraftQuestionField::Account
        } else if row.amount_minor.is_none_or(|amount| amount <= 0)
            && row.kind != DraftRowKind::NewAccount
        {
            DraftQuestionField::Amount
        } else if row
            .date
            .as_deref()
            .is_none_or(|date| !is_valid_calendar_date(date))
        {
            DraftQuestionField::Date
        } else if row.kind == DraftRowKind::NewAccount
            && row.opening_balance_minor.is_none()
            && row.current_balance_minor.is_none()
        {
            DraftQuestionField::Balance
        } else {
            return None;
        };
        let text = match field {
            DraftQuestionField::Account => match row.kind {
                DraftRowKind::Expense => "Which account did you pay from?".to_string(),
                DraftRowKind::Income => "Which account did you receive it in?".to_string(),
                DraftRowKind::Transfer => "Which account did you send it from?".to_string(),
                DraftRowKind::NewAccount => "Which account do you mean?".to_string(),
            },
            DraftQuestionField::Amount => format!("What was the amount for “{}”?", row.name),
            DraftQuestionField::Date => format!("Which date was “{}”?", row.name),
            DraftQuestionField::Description => "What should this item be called?".to_string(),
            DraftQuestionField::Balance => {
                format!("What is the opening or current balance for “{}”?", row.name)
            }
        };
        Some(DraftQuestion {
            submission_id: submission_id.to_string(),
            kind: DraftQuestionKind::RequiredField,
            field: Some(field),
            text,
            context: Some(Self::question_context(row)),
            row_id: Some(row.row_id.clone()),
            targets: Vec::new(),
            pending_text: None,
        })
    }

    fn question_for_rows(
        submission_id: &str,
        rows: &[DraftRow],
    ) -> AppResult<Option<DraftQuestion>> {
        let unresolved = rows
            .iter()
            .filter(|row| row.status == DraftRowStatus::NeedsInput)
            .collect::<Vec<_>>();
        if unresolved.len() == 1 {
            return Ok(Self::required_question_for_row(
                submission_id,
                unresolved[0],
            ));
        }
        if unresolved.len() > 1 {
            let field = Self::required_question_for_row(submission_id, unresolved[0])
                .and_then(|question| question.field);
            return Ok(Some(DraftQuestion {
                submission_id: submission_id.to_string(),
                kind: DraftQuestionKind::Target,
                field,
                text: "Which item do you want to add details for?".to_string(),
                context: Some(format!("{} items need input", unresolved.len())),
                row_id: None,
                targets: unresolved.into_iter().map(Self::question_target).collect(),
                pending_text: None,
            }));
        }
        Ok(None)
    }

    fn correction_question(
        submission_id: &str,
        correction: &Correction,
        candidates: &[&DraftRow],
    ) -> DraftQuestion {
        DraftQuestion {
            submission_id: submission_id.to_string(),
            kind: DraftQuestionKind::Target,
            field: Some(DraftQuestionField::Amount),
            text: format!(
                "Which item should be {}?",
                Self::question_amount(correction.amount_minor)
            ),
            context: Some(correction.target.normalized.clone()),
            row_id: None,
            targets: candidates
                .iter()
                .map(|row| Self::question_target(row))
                .collect(),
            pending_text: None,
        }
    }

    /// Always returns a draft. A member without one gets a fresh revision-0
    /// draft dated with the current calendar day.
    pub async fn load_draft(&self, member_id: i64, enforce: bool) -> AppResult<Draft> {
        let local_date = today_string();
        Self::ensure_draft_in(&self.pool, member_id, &local_date).await?;
        self.read_draft(member_id, enforce).await
    }

    /// Insert or replace one row by `(member_id, row_id)` and bump the revision.
    pub async fn upsert_row(
        &self,
        member_id: i64,
        mut row: DraftRow,
        enforce: bool,
    ) -> AppResult<Draft> {
        let local_date = today_string();
        let mut tx = self.pool.begin_with("BEGIN IMMEDIATE").await?;
        Self::ensure_draft_in(&mut *tx, member_id, &local_date).await?;

        if row.ordinal == 0 {
            let existing: Option<i64> = sqlx::query_scalar(
                "SELECT ordinal FROM draft_rows WHERE member_id = ? AND row_id = ?",
            )
            .bind(member_id)
            .bind(&row.row_id)
            .fetch_optional(&mut *tx)
            .await?;
            row.ordinal = match existing {
                Some(ordinal) => ordinal,
                None => {
                    sqlx::query_scalar::<_, Option<i64>>(
                        "SELECT MAX(ordinal) FROM draft_rows WHERE member_id = ?",
                    )
                    .bind(member_id)
                    .fetch_one(&mut *tx)
                    .await?
                    .unwrap_or(0)
                        + 1
                }
            };
        }
        row.refresh_issues();
        let mut rows = Self::draft_rows_in(&mut *tx, member_id).await?;
        if let Some(existing) = rows
            .iter_mut()
            .find(|existing| existing.row_id == row.row_id)
        {
            *existing = row;
        } else {
            rows.push(row);
        }
        rows.sort_by(|left, right| left.ordinal.cmp(&right.ordinal));
        Self::refresh_draft_rows_in(&mut *tx, member_id, enforce, &mut rows).await?;
        let now = now_string();
        for stored in &rows {
            Self::write_row_in(&mut *tx, member_id, stored, &now).await?;
        }
        Self::bump_revision_in(&mut *tx, member_id).await?;
        Self::write_question_in(&mut *tx, member_id, None).await?;

        let meta = Self::draft_meta_in(&mut *tx, member_id).await?;
        let prompts = Self::draft_prompts_in(&mut *tx, member_id).await?;
        let draft = Self::draft_from_parts(member_id, meta, rows, prompts)?;
        tx.commit().await?;
        Ok(draft)
    }

    pub async fn remove_row(
        &self,
        member_id: i64,
        row_id: &str,
        enforce: bool,
    ) -> AppResult<Draft> {
        let mut tx = self.pool.begin_with("BEGIN IMMEDIATE").await?;
        let result = sqlx::query("DELETE FROM draft_rows WHERE member_id = ? AND row_id = ?")
            .bind(member_id)
            .bind(row_id)
            .execute(&mut *tx)
            .await?;
        if result.rows_affected() > 0 {
            Self::bump_revision_in(&mut *tx, member_id).await?;
            Self::write_question_in(&mut *tx, member_id, None).await?;
        }
        let meta = Self::draft_meta_in(&mut *tx, member_id).await?;
        let mut rows = Self::draft_rows_in(&mut *tx, member_id).await?;
        Self::refresh_draft_rows_in(&mut *tx, member_id, enforce, &mut rows).await?;
        if result.rows_affected() > 0 {
            let now = now_string();
            for stored in &rows {
                Self::write_row_in(&mut *tx, member_id, stored, &now).await?;
            }
        }
        let prompts = Self::draft_prompts_in(&mut *tx, member_id).await?;
        let draft = Self::draft_from_parts(member_id, meta, rows, prompts)?;
        tx.commit().await?;
        Ok(draft)
    }

    /// Assign one existing account to every named row. Other row fields and
    /// other rows are left untouched.
    pub async fn assign_account(
        &self,
        member_id: i64,
        row_ids: &[String],
        account_id: i64,
        enforce: bool,
    ) -> AppResult<Draft> {
        let mut tx = self.pool.begin_with("BEGIN IMMEDIATE").await?;
        Self::ensure_account_write_in(&mut *tx, enforce, member_id, account_id).await?;
        let wanted: HashSet<&str> = row_ids.iter().map(String::as_str).collect();
        let mut rows = Self::draft_rows_in(&mut *tx, member_id).await?;
        for row in &mut rows {
            if wanted.contains(row.row_id.as_str()) {
                row.account_id = Some(account_id);
                row.account_name = None;
                row.proposed_row_id = None;
            }
        }
        Self::refresh_draft_rows_in(&mut *tx, member_id, enforce, &mut rows).await?;
        let now = now_string();
        for row in &rows {
            Self::write_row_in(&mut *tx, member_id, row, &now).await?;
        }
        Self::bump_revision_in(&mut *tx, member_id).await?;
        let meta = Self::draft_meta_in(&mut *tx, member_id).await?;
        let prompts = Self::draft_prompts_in(&mut *tx, member_id).await?;
        let draft = Self::draft_from_parts(member_id, meta, rows, prompts)?;
        tx.commit().await?;
        Ok(draft)
    }

    /// Persist a personal nickname only after the member made an explicit
    /// choice. Other-member accounts are valid only as transfer destinations.
    pub async fn remember_alias(
        &self,
        member_id: i64,
        alias: &str,
        account_id: Option<i64>,
        proposed_row_id: Option<String>,
        target_role: Option<String>,
        enforce: bool,
    ) -> AppResult<()> {
        if account_id.is_some() == proposed_row_id.is_some() {
            return Err(AppError::BadRequest(
                "choose exactly one account or proposed account".to_string(),
            ));
        }
        let alias = normalize_alias(alias);
        if alias.is_empty() || alias.chars().count() > 80 {
            return Err(AppError::BadRequest(
                "alias must be between 1 and 80 characters".to_string(),
            ));
        }
        let role = target_role.as_deref().unwrap_or("source");
        if role != "source" && role != "destination" {
            return Err(AppError::BadRequest(
                "alias target role must be source or destination".to_string(),
            ));
        }
        let mut transaction = self.pool.begin_with("BEGIN IMMEDIATE").await?;
        if let Some(account_id) = account_id {
            let owner = sqlx::query_scalar::<_, Option<i64>>(
                "SELECT owner_member_id FROM accounts WHERE id = ?",
            )
            .bind(account_id)
            .fetch_optional(&mut *transaction)
            .await?
            .ok_or_else(|| AppError::NotFound(format!("account {account_id} was not found")))?;
            if enforce
                && (role == "source" && owner != Some(member_id)
                    || role == "destination" && owner.is_none())
            {
                return Err(AppError::Conflict(
                    "this nickname target is not available for the selected row".to_string(),
                ));
            }
        }
        if let Some(proposed_row_id) = proposed_row_id.as_deref() {
            let exists = sqlx::query_scalar::<_, i64>(
                "SELECT COUNT(*) FROM draft_rows
                 WHERE member_id = ? AND row_id = ? AND kind = 'new_account'",
            )
            .bind(member_id)
            .bind(proposed_row_id)
            .fetch_one(&mut *transaction)
            .await?;
            if exists == 0 {
                return Err(AppError::BadRequest(
                    "proposed account was not found in this draft".to_string(),
                ));
            }
        }
        sqlx::query(
            "INSERT INTO member_aliases (member_id, alias, account_id, proposed_row_id, created_at)
             VALUES (?, ?, ?, ?, ?)
             ON CONFLICT(member_id, alias) DO UPDATE SET
                account_id = excluded.account_id,
                proposed_row_id = excluded.proposed_row_id",
        )
        .bind(member_id)
        .bind(&alias)
        .bind(account_id)
        .bind(proposed_row_id)
        .bind(now_string())
        .execute(&mut *transaction)
        .await?;
        transaction.commit().await?;
        Ok(())
    }

    pub async fn list_aliases(&self, member_id: i64) -> AppResult<Vec<MemberAliasView>> {
        let rows = sqlx::query_as::<
            _,
            (
                String,
                Option<i64>,
                Option<String>,
                Option<String>,
                Option<i64>,
            ),
        >(
            "SELECT ma.alias, ma.account_id, a.name, ma.proposed_row_id, a.owner_member_id
             FROM member_aliases ma
             LEFT JOIN accounts a ON a.id = ma.account_id
             WHERE ma.member_id = ?
             ORDER BY ma.alias",
        )
        .bind(member_id)
        .fetch_all(&self.pool)
        .await?;
        rows.into_iter()
            .map(
                |(alias, account_id, account_name, proposed_row_id, owner_member_id)| {
                    Ok(MemberAliasView {
                        alias,
                        account_id,
                        account_name,
                        proposed_row_id,
                        owner_member_id,
                    })
                },
            )
            .collect()
    }

    pub async fn delete_alias(&self, member_id: i64, alias: &str) -> AppResult<()> {
        let normalized = normalize_alias(alias);
        let stored =
            sqlx::query_as::<_, (String,)>("SELECT alias FROM member_aliases WHERE member_id = ?")
                .bind(member_id)
                .fetch_all(&self.pool)
                .await?;
        for (stored_alias,) in stored {
            if normalize_alias(&stored_alias) == normalized {
                sqlx::query("DELETE FROM member_aliases WHERE member_id = ? AND alias = ?")
                    .bind(member_id)
                    .bind(stored_alias)
                    .execute(&self.pool)
                    .await?;
            }
        }
        Ok(())
    }

    pub async fn prepare_draft_for_assistant(
        &self,
        member_id: i64,
        draft: &mut Draft,
        enforce: bool,
    ) -> AppResult<()> {
        let mut connection = self.pool.acquire().await?;
        Self::refresh_draft_rows_in(&mut connection, member_id, enforce, &mut draft.rows).await
    }

    pub async fn draft_assistant_history(
        &self,
        member_id: i64,
        current_submission_id: &str,
    ) -> AppResult<Vec<AssistantHistoryTurn>> {
        let rows = sqlx::query_as::<
            _,
            (
                String,
                String,
                String,
                Option<String>,
                Option<String>,
                Option<String>,
            ),
        >(
            "SELECT submission_id, role, text, provider_user_content, provider_assistant_content, reasoning_details_json
             FROM draft_prompts
             WHERE member_id = ?
             ORDER BY created_at, rowid, seq",
        )
        .bind(member_id)
        .fetch_all(&self.pool)
        .await?;

        let mut order = Vec::<String>::new();
        let mut by_submission =
            HashMap::<String, (Option<String>, Option<String>, Option<Value>)>::new();
        for (
            submission_id,
            role,
            text,
            provider_user_content,
            provider_assistant_content,
            reasoning_details_json,
        ) in rows
        {
            if submission_id == current_submission_id {
                continue;
            }
            if !by_submission.contains_key(&submission_id) {
                order.push(submission_id.clone());
                by_submission.insert(submission_id.clone(), (None, None, None));
            }
            let entry = by_submission
                .get_mut(&submission_id)
                .expect("submission entry inserted");
            if role == "member" || role == "user" {
                entry.0 = Some(provider_user_content.unwrap_or(text));
            } else if role == "assistant" {
                entry.1 = Some(provider_assistant_content.unwrap_or(text));
                entry.2 = reasoning_details_json
                    .and_then(|raw| serde_json::from_str::<Value>(&raw).ok());
            }
        }

        let mut history = Vec::new();
        for submission_id in order {
            if let Some((Some(user_content), Some(assistant_content), reasoning_details)) =
                by_submission.remove(&submission_id)
            {
                history.push(AssistantHistoryTurn {
                    user_content,
                    assistant_content,
                    reasoning_details,
                });
            }
        }
        Ok(history)
    }

    pub async fn redact_assistant_aliases(
        &self,
        member_id: i64,
        request: &mut AssistantRequest,
        history: &mut [AssistantHistoryTurn],
    ) -> AppResult<()> {
        let rows = sqlx::query_as::<_, (String, Option<i64>, Option<String>, Option<String>)>(
            "SELECT ma.alias, ma.account_id, ma.proposed_row_id, a.name
             FROM member_aliases ma
             LEFT JOIN accounts a ON a.id = ma.account_id
             WHERE ma.member_id = ?
             ORDER BY ma.alias",
        )
        .bind(member_id)
        .fetch_all(&self.pool)
        .await?;
        let mut replacements = HashMap::<String, String>::new();
        let mut ambiguous = HashSet::<String>::new();
        for (alias, _account_id, proposed_row_id, account_name) in rows {
            let normalized = normalize_alias(&alias);
            let replacement = if let Some(name) = account_name {
                Some(name)
            } else if let Some(proposed_row_id) = proposed_row_id {
                request
                    .rows
                    .iter()
                    .find(|row| {
                        row.row_id == proposed_row_id && row.kind == DraftRowKind::NewAccount
                    })
                    .map(|row| row.name.clone())
                    .filter(|name| !name.trim().is_empty())
            } else {
                None
            };
            if let Some(replacement) = replacement {
                replacements.entry(normalized).or_insert(replacement);
            } else {
                ambiguous.insert(normalized);
            }
        }
        let mut replacement_pairs = replacements.into_iter().collect::<Vec<_>>();
        replacement_pairs.sort_by(|(left, _), (right, _)| {
            right.len().cmp(&left.len()).then_with(|| left.cmp(right))
        });
        let mut ambiguous_aliases = ambiguous.into_iter().collect::<Vec<_>>();
        ambiguous_aliases
            .sort_by(|left, right| right.len().cmp(&left.len()).then_with(|| left.cmp(right)));
        for (alias, replacement) in &replacement_pairs {
            request.text = replace_alias_phrase(&request.text, alias, replacement);
            for row in &mut request.rows {
                if row
                    .account_name
                    .as_deref()
                    .is_some_and(|name| normalize_alias(name) == *alias)
                {
                    row.account_name = Some(replacement.clone());
                }
                if row
                    .to_account_name
                    .as_deref()
                    .is_some_and(|name| normalize_alias(name) == *alias)
                {
                    row.to_account_name = Some(replacement.clone());
                }
            }
        }
        for alias in &ambiguous_aliases {
            request.text = replace_alias_phrase(&request.text, alias, "an account");
            for row in &mut request.rows {
                if row
                    .account_name
                    .as_deref()
                    .is_some_and(|name| normalize_alias(name) == *alias)
                {
                    row.account_name = None;
                }
                if row
                    .to_account_name
                    .as_deref()
                    .is_some_and(|name| normalize_alias(name) == *alias)
                {
                    row.to_account_name = None;
                }
            }
        }
        if !replacement_pairs.is_empty() || !ambiguous_aliases.is_empty() {
            for turn in history {
                turn.user_content = redact_history_user_json(
                    &turn.user_content,
                    &replacement_pairs,
                    &ambiguous_aliases,
                );
                turn.assistant_content = redact_history_assistant_json(
                    &turn.assistant_content,
                    &replacement_pairs,
                    &ambiguous_aliases,
                );
            }
        }
        Ok(())
    }

    /// Record a member submission once per `(member_id, submission_id)`.
    pub async fn append_member_prompt(
        &self,
        member_id: i64,
        submission_id: &str,
        text: &str,
        local_date: Option<&str>,
        enforce: bool,
    ) -> AppResult<Draft> {
        let explicit_date = local_date
            .and_then(date_only)
            .filter(|value| is_valid_calendar_date(value));
        let local_date = explicit_date.clone().unwrap_or_else(today_string);
        let mut tx = self.pool.begin_with("BEGIN IMMEDIATE").await?;
        Self::ensure_draft_in(&mut *tx, member_id, &local_date).await?;
        if let Some(date) = explicit_date {
            let row_count =
                sqlx::query_scalar::<_, i64>("SELECT COUNT(*) FROM draft_rows WHERE member_id = ?")
                    .bind(member_id)
                    .fetch_one(&mut *tx)
                    .await?;
            let prompt_count = sqlx::query_scalar::<_, i64>(
                "SELECT COUNT(*) FROM draft_prompts WHERE member_id = ?",
            )
            .bind(member_id)
            .fetch_one(&mut *tx)
            .await?;
            if row_count == 0 && prompt_count == 0 {
                sqlx::query("UPDATE drafts SET local_date = ? WHERE member_id = ?")
                    .bind(&date)
                    .bind(member_id)
                    .execute(&mut *tx)
                    .await?;
            }
        }
        let existing = sqlx::query_scalar::<_, i64>(
            "SELECT COUNT(*) FROM draft_prompts WHERE member_id = ? AND submission_id = ?",
        )
        .bind(member_id)
        .bind(submission_id)
        .fetch_one(&mut *tx)
        .await?;
        if existing == 0 {
            Self::insert_prompt_in(&mut *tx, member_id, submission_id, 1, "member", text).await?;
            Self::bump_revision_in(&mut *tx, member_id).await?;
        }
        let meta = Self::draft_meta_in(&mut *tx, member_id).await?;
        let mut rows = Self::draft_rows_in(&mut *tx, member_id).await?;
        Self::refresh_draft_rows_in(&mut *tx, member_id, enforce, &mut rows).await?;
        let now = now_string();
        for row in &rows {
            Self::write_row_in(&mut *tx, member_id, row, &now).await?;
        }
        let prompts = Self::draft_prompts_in(&mut *tx, member_id).await?;
        let draft = Self::draft_from_parts(member_id, meta, rows, prompts)?;
        tx.commit().await?;
        Ok(draft)
    }

    async fn persist_turn_metadata_in(
        tx: &mut SqliteConnection,
        member_id: i64,
        submission_id: &str,
        outbound_user_content: Option<&str>,
        raw_assistant_content: Option<&str>,
        reasoning_details: Option<&Value>,
        thinking: Option<&str>,
    ) -> AppResult<()> {
        if let Some(user_content) = outbound_user_content {
            sqlx::query(
                "UPDATE draft_prompts
                 SET provider_user_content = ?
                 WHERE member_id = ? AND submission_id = ? AND seq = 1 AND role IN ('member', 'user')",
            )
            .bind(user_content)
            .bind(member_id)
            .bind(submission_id)
            .execute(&mut *tx)
            .await?;
        }
        let reasoning_json = reasoning_details.map(encode_json).transpose()?;
        if raw_assistant_content.is_some() || reasoning_json.is_some() || thinking.is_some() {
            sqlx::query(
                "UPDATE draft_prompts
                 SET thinking = ?, provider_assistant_content = ?, reasoning_details_json = ?
                 WHERE member_id = ? AND submission_id = ? AND seq = 2 AND role = 'assistant'",
            )
            .bind(thinking)
            .bind(raw_assistant_content)
            .bind(reasoning_json)
            .bind(member_id)
            .bind(submission_id)
            .execute(&mut *tx)
            .await?;
        }
        Ok(())
    }

    /// Apply a proposal without disturbing rows that were not explicitly named
    /// in `edits`. Follow-ups are idempotent per submission ID.
    #[cfg(test)]
    pub async fn apply_proposal(
        &self,
        member_id: i64,
        submission_id: &str,
        proposal: AssistantProposal,
        message: Option<String>,
        enforce: bool,
    ) -> AppResult<DraftResponse> {
        let mut tx = self.pool.begin_with("BEGIN IMMEDIATE").await?;
        Self::ensure_draft_in(&mut *tx, member_id, &today_string()).await?;
        let response = Self::apply_proposal_in(
            &mut tx,
            member_id,
            submission_id,
            proposal,
            message,
            enforce,
        )
        .await?;
        tx.commit().await?;
        Ok(response)
    }

    pub async fn apply_prepared_proposal(
        &self,
        member_id: i64,
        submission_id: &str,
        prepared: AssistantPrepared,
        message: Option<String>,
        enforce: bool,
    ) -> AppResult<DraftResponse> {
        let mut tx = self.pool.begin_with("BEGIN IMMEDIATE").await?;
        Self::ensure_draft_in(&mut *tx, member_id, &today_string()).await?;
        let already_recorded = Self::response_recorded_in(&mut tx, member_id, submission_id).await?;
        let mut response = Self::apply_proposal_in(
            &mut tx,
            member_id,
            submission_id,
            prepared.proposal,
            message,
            enforce,
        )
        .await?;
        if !already_recorded {
            Self::persist_turn_metadata_in(
                &mut tx,
                member_id,
                submission_id,
                prepared.outbound_user_content.as_deref(),
                prepared.raw_content.as_deref(),
                prepared.reasoning_details.as_ref(),
                prepared.thinking.as_deref(),
            )
            .await?;
            response.draft.prompts = Self::draft_prompts_in(&mut *tx, member_id).await?;
        }
        tx.commit().await?;
        Ok(response)
    }

    async fn apply_proposal_in(
        tx: &mut SqliteConnection,
        member_id: i64,
        submission_id: &str,
        proposal: AssistantProposal,
        message: Option<String>,
        enforce: bool,
    ) -> AppResult<DraftResponse> {
        let recorded = sqlx::query_scalar::<_, i64>(
            "SELECT COUNT(*) FROM draft_prompts
             WHERE member_id = ? AND submission_id = ? AND role = 'assistant'",
        )
        .bind(member_id)
        .bind(submission_id)
        .fetch_one(&mut *tx)
        .await?;
        if recorded > 0 {
            let meta = Self::draft_meta_in(&mut *tx, member_id).await?;
            let mut rows = Self::draft_rows_in(&mut *tx, member_id).await?;
            Self::refresh_draft_rows_in(&mut *tx, member_id, enforce, &mut rows).await?;
            let prompts = Self::draft_prompts_in(&mut *tx, member_id).await?;
            let draft = Self::draft_from_parts(member_id, meta, rows, prompts)?;
            return Ok(DraftResponse {
                question: draft.question.clone(),
                draft,
                message: None,
                clarification: None,
            });
        }

        let mut rows = Self::draft_rows_in(&mut *tx, member_id).await?;
        let mut by_id: HashMap<String, usize> = rows
            .iter()
            .enumerate()
            .map(|(index, row)| (row.row_id.clone(), index))
            .collect();

        for edit in &proposal.edits {
            let Some(index) = by_id.get(&edit.row_id).copied() else {
                continue;
            };
            let mut replacement = edit.row.clone();
            replacement.row_id = rows[index].row_id.clone();
            replacement.ordinal = rows[index].ordinal;
            replacement.source = rows[index].source;
            replacement.manual = rows[index].manual;
            replacement.refresh_issues();
            rows[index] = replacement;
        }

        let mut next_ordinal = rows.iter().map(|row| row.ordinal).max().unwrap_or(0);
        let mut taken: HashSet<String> = by_id.keys().cloned().collect();
        for (index, mut row) in proposal.rows.into_iter().enumerate() {
            let mut row_id = if row.row_id.trim().is_empty() {
                format!("asst:{submission_id}:{index}")
            } else {
                format!("asst:{submission_id}:{}:{}", index, row.row_id)
            };
            while taken.contains(&row_id) {
                row_id.push('x');
            }
            next_ordinal += 1;
            row.row_id = row_id.clone();
            row.ordinal = next_ordinal;
            row.source = DraftSource::Assistant;
            row.manual = false;
            row.refresh_issues();
            by_id.insert(row_id.clone(), rows.len());
            taken.insert(row_id);
            rows.push(row);
        }

        Self::refresh_draft_rows_in(&mut *tx, member_id, enforce, &mut rows).await?;
        let question = Self::question_for_rows(submission_id, &rows)?;
        Self::write_question_in(&mut *tx, member_id, question.as_ref()).await?;
        let now = now_string();
        for row in &rows {
            Self::write_row_in(&mut *tx, member_id, row, &now).await?;
        }
        let assistant_text = message.as_deref().unwrap_or_default();
        Self::insert_prompt_in(
            &mut *tx,
            member_id,
            submission_id,
            2,
            "assistant",
            assistant_text,
        )
        .await?;
        Self::bump_revision_in(&mut *tx, member_id).await?;

        let meta = Self::draft_meta_in(&mut *tx, member_id).await?;
        let prompts = Self::draft_prompts_in(&mut *tx, member_id).await?;
        let draft = Self::draft_from_parts(member_id, meta, rows, prompts)?;
        Ok(DraftResponse {
            question,
            draft,
            message: message.filter(|value| !value.trim().is_empty()),
            clarification: None,
        })
    }

    async fn record_question_response_in(
        tx: &mut SqliteConnection,
        member_id: i64,
        question: DraftQuestion,
        enforce: bool,
    ) -> AppResult<DraftResponse> {
        let text = question.text.clone();
        Self::insert_prompt_in(
            &mut *tx,
            member_id,
            &question.submission_id,
            2,
            "assistant",
            &text,
        )
        .await?;
        Self::write_question_in(&mut *tx, member_id, Some(&question)).await?;
        Self::bump_revision_in(&mut *tx, member_id).await?;
        let meta = Self::draft_meta_in(&mut *tx, member_id).await?;
        let mut rows = Self::draft_rows_in(&mut *tx, member_id).await?;
        Self::refresh_draft_rows_in(tx, member_id, enforce, &mut rows).await?;
        let prompts = Self::draft_prompts_in(&mut *tx, member_id).await?;
        let draft = Self::draft_from_parts(member_id, meta, rows, prompts)?;
        Ok(DraftResponse {
            question: Some(question),
            draft,
            message: Some(text.clone()),
            clarification: Some(text),
        })
    }

    pub async fn record_prepared_clarification(
        &self,
        member_id: i64,
        submission_id: &str,
        message: Option<String>,
        clarification: String,
        prepared: &AssistantPrepared,
        enforce: bool,
    ) -> AppResult<DraftResponse> {
        let mut tx = self.pool.begin_with("BEGIN IMMEDIATE").await?;
        Self::ensure_draft_in(&mut *tx, member_id, &today_string()).await?;
        if Self::response_recorded_in(&mut tx, member_id, submission_id).await? {
            let response = Self::current_response_in(&mut tx, member_id, enforce).await?;
            tx.commit().await?;
            return Ok(response);
        }
        let text = clarification.trim().to_string();
        let question = DraftQuestion {
            submission_id: submission_id.to_string(),
            kind: DraftQuestionKind::Clarification,
            field: None,
            text: if text.is_empty() {
                message.unwrap_or_else(|| "Which item do you mean?".to_string())
            } else {
                text
            },
            context: None,
            row_id: None,
            targets: Vec::new(),
            pending_text: None,
        };
        let mut response =
            Self::record_question_response_in(&mut tx, member_id, question, enforce).await?;
        Self::persist_turn_metadata_in(
            &mut tx,
            member_id,
            submission_id,
            prepared.outbound_user_content.as_deref(),
            prepared.raw_content.as_deref(),
            prepared.reasoning_details.as_ref(),
            prepared.thinking.as_deref(),
        )
        .await?;
        response.draft.prompts = Self::draft_prompts_in(&mut *tx, member_id).await?;
        tx.commit().await?;
        Ok(response)
    }

    async fn local_account_choices_in(
        tx: &mut SqliteConnection,
        member_id: i64,
        draft: &Draft,
        enforce: bool,
    ) -> AppResult<Vec<LocalAccountChoice>> {
        let mut choices = Vec::new();
        let mut seen = HashSet::new();
        for (id, name, owner, hidden) in sqlx::query_as::<_, (i64, String, Option<i64>, bool)>(
            "SELECT id, name, owner_member_id, hide_from_selection FROM accounts ORDER BY id",
        )
        .fetch_all(&mut *tx)
        .await?
        {
            let choice = LocalAccountChoice {
                name,
                account_id: Some(id),
                proposed_row_id: None,
                source_eligible: !hidden && (!enforce || owner == Some(member_id)),
            };
            if seen.insert(choice.target_key()) {
                choices.push(choice);
            }
        }
        for row in draft
            .rows
            .iter()
            .filter(|row| row.kind == DraftRowKind::NewAccount && !row.name.trim().is_empty())
        {
            let choice = LocalAccountChoice {
                name: row.name.clone(),
                account_id: None,
                proposed_row_id: Some(row.row_id.clone()),
                source_eligible: true,
            };
            if seen.insert(choice.target_key()) {
                choices.push(choice);
            }
        }
        for (alias, account_id, proposed_row_id) in
            sqlx::query_as::<_, (String, Option<i64>, Option<String>)>(
                "SELECT alias, account_id, proposed_row_id FROM member_aliases WHERE member_id = ?",
            )
            .bind(member_id)
            .fetch_all(&mut *tx)
            .await?
        {
            let source_eligible = if let Some(account_id) = account_id {
                let owner = sqlx::query_scalar::<_, Option<i64>>(
                    "SELECT owner_member_id FROM accounts WHERE id = ?",
                )
                .bind(account_id)
                .fetch_optional(&mut *tx)
                .await?
                .flatten();
                let hidden = sqlx::query_scalar::<_, bool>(
                    "SELECT hide_from_selection FROM accounts WHERE id = ?",
                )
                .bind(account_id)
                .fetch_optional(&mut *tx)
                .await?
                .unwrap_or(true);
                !hidden && (!enforce || owner == Some(member_id))
            } else {
                proposed_row_id.as_deref().is_some_and(|row_id| {
                    draft
                        .rows
                        .iter()
                        .any(|row| row.kind == DraftRowKind::NewAccount && row.row_id == row_id)
                })
            };
            let choice = LocalAccountChoice {
                name: alias,
                account_id,
                proposed_row_id,
                source_eligible,
            };
            if seen.insert(choice.target_key()) {
                choices.push(choice);
            }
        }
        Ok(choices)
    }

    fn matching_account_choice(
        text: &str,
        choices: &[LocalAccountChoice],
    ) -> Option<LocalAccountChoice> {
        let normalized = normalize(text);
        if normalized.split_whitespace().any(|word| word == "not") {
            return None;
        }
        let answer_token = normalized
            .split_whitespace()
            .filter(|word| {
                !matches!(
                    *word,
                    "paid"
                        | "pay"
                        | "from"
                        | "use"
                        | "using"
                        | "account"
                        | "card"
                        | "the"
                        | "a"
                        | "an"
                        | "one"
                        | "please"
                        | "it"
                        | "was"
                        | "is"
                        | "by"
                        | "with"
                        | "to"
                        | "for"
                )
            })
            .filter(|word| word.chars().count() >= 3)
            .last();
        let phrase_matches = choices
            .iter()
            .filter(|choice| {
                contains_phrase(&normalized, &choice.name)
                    || contains_phrase(&choice.name, &normalized)
            })
            .collect::<Vec<_>>();
        let mut matches = if phrase_matches.is_empty() {
            choices
                .iter()
                .filter(|choice| {
                    answer_token.is_some_and(|token| contains_phrase(&choice.name, token))
                })
                .collect::<Vec<_>>()
        } else {
            phrase_matches
        };
        matches.sort_by_key(|choice| choice.target_key());
        matches.dedup_by(|left, right| left.target_key() == right.target_key());
        if matches.len() != 1 {
            return None;
        }
        matches
            .first()
            .filter(|choice| choice.source_eligible)
            .map(|choice| (*choice).clone())
    }

    fn row_matches_target(
        hint: &TargetHint,
        row: &DraftRow,
        account_choices: &[LocalAccountChoice],
    ) -> bool {
        if target_matches(hint, row) {
            return true;
        }
        account_choices.iter().any(|choice| {
            let same_endpoint = choice
                .account_id
                .is_some_and(|account_id| row.account_id == Some(account_id))
                || choice
                    .proposed_row_id
                    .as_deref()
                    .is_some_and(|row_id| row.proposed_row_id.as_deref() == Some(row_id));
            same_endpoint && contains_phrase(&hint.normalized, &choice.name)
        })
    }

    fn selected_target_ids(
        hint: &TargetHint,
        candidates: &[&DraftRow],
        account_choices: &[LocalAccountChoice],
        forced_row_id: Option<&str>,
    ) -> (Vec<String>, bool) {
        if let Some(row_id) = forced_row_id {
            let selected = candidates
                .iter()
                .filter(|row| row.row_id == row_id)
                .map(|row| row.row_id.clone())
                .collect::<Vec<_>>();
            let specific = !selected.is_empty();
            return (selected, specific);
        }
        if let Some(ordinal) = hint.ordinal {
            let index = if ordinal == usize::MAX {
                candidates.len().checked_sub(1)
            } else {
                ordinal.checked_sub(1)
            };
            let selected = index
                .and_then(|index| candidates.get(index))
                .map(|row| row.row_id.clone())
                .into_iter()
                .collect::<Vec<_>>();
            let specific = !selected.is_empty();
            return (selected, specific);
        }
        let matched = candidates
            .iter()
            .filter(|row| Self::row_matches_target(hint, row, account_choices))
            .map(|row| row.row_id.clone())
            .collect::<Vec<_>>();
        if matched.is_empty() {
            (
                candidates.iter().map(|row| row.row_id.clone()).collect(),
                false,
            )
        } else {
            (matched, true)
        }
    }

    fn amount_proposal(row: &DraftRow, amount_minor: i64) -> AssistantProposal {
        let mut replacement = row.clone();
        replacement.amount_minor = Some(amount_minor);
        AssistantProposal {
            rows: Vec::new(),
            edits: vec![AssistantRowEdit {
                row_id: row.row_id.clone(),
                row: replacement,
            }],
            message: format!(
                "Updated “{}” to {}.",
                row.name,
                Self::question_amount(amount_minor)
            ),
            clarification: None,
        }
    }

    fn account_proposal(row: &DraftRow, choice: &LocalAccountChoice) -> AssistantProposal {
        let mut replacement = row.clone();
        replacement.account_id = choice.account_id;
        replacement.proposed_row_id = choice.proposed_row_id.clone();
        replacement.account_name = if choice.account_id.is_none() {
            Some(choice.name.clone())
        } else {
            None
        };
        AssistantProposal {
            rows: Vec::new(),
            edits: vec![AssistantRowEdit {
                row_id: row.row_id.clone(),
                row: replacement,
            }],
            message: format!("Assigned “{}” to {}.", row.name, choice.name),
            clarification: None,
        }
    }

    async fn apply_correction_to_row(
        tx: &mut SqliteConnection,
        member_id: i64,
        submission_id: &str,
        row: &DraftRow,
        correction: &Correction,
        enforce: bool,
    ) -> AppResult<DraftResponse> {
        let proposal = Self::amount_proposal(row, correction.amount_minor);
        let message = proposal.message.clone();
        Self::apply_proposal_in(
            tx,
            member_id,
            submission_id,
            proposal,
            Some(message),
            enforce,
        )
        .await
    }

    async fn apply_account_to_row(
        tx: &mut SqliteConnection,
        member_id: i64,
        submission_id: &str,
        row: &DraftRow,
        choice: &LocalAccountChoice,
        enforce: bool,
    ) -> AppResult<DraftResponse> {
        let proposal = Self::account_proposal(row, choice);
        let message = proposal.message.clone();
        Self::apply_proposal_in(
            tx,
            member_id,
            submission_id,
            proposal,
            Some(message),
            enforce,
        )
        .await
    }

    async fn resolve_follow_up_in(
        tx: &mut SqliteConnection,
        member_id: i64,
        submission_id: &str,
        request: &PromptRequest,
        draft: &Draft,
        enforce: bool,
    ) -> AppResult<Option<DraftResponse>> {
        let activity_rows = draft
            .rows
            .iter()
            .filter(|row| row.kind != DraftRowKind::NewAccount)
            .collect::<Vec<_>>();
        let account_choices = Self::local_account_choices_in(tx, member_id, draft, enforce).await?;

        if let Some(question) = draft.question.as_ref() {
            if request
                .question_submission_id
                .as_deref()
                .is_some_and(|id| id != question.submission_id)
            {
                let response = Self::current_response_in(tx, member_id, enforce).await?;
                return Ok(Some(response));
            }
            if question.kind == DraftQuestionKind::Target {
                let candidates = question
                    .targets
                    .iter()
                    .filter_map(|target| draft.rows.iter().find(|row| row.row_id == target.row_id))
                    .collect::<Vec<_>>();
                let hint = choice_hint(&request.text);
                let (selected, specific) = Self::selected_target_ids(
                    &hint,
                    &candidates,
                    &account_choices,
                    request.target_row_id.as_deref(),
                );
                if selected.len() == 1
                    && (specific
                        || (candidates.len() == 1
                            && request.target_row_id.is_none()
                            && hint.ordinal.is_none()))
                {
                    let row = candidates
                        .iter()
                        .find(|row| row.row_id == selected[0])
                        .copied();
                    if let Some(row) = row {
                        if let Some(pending) = question.pending_text.as_deref() {
                            if question.field == Some(DraftQuestionField::Amount) {
                                if let Some(correction) = correction(pending, true) {
                                    let response = Self::apply_correction_to_row(
                                        tx,
                                        member_id,
                                        submission_id,
                                        row,
                                        &correction,
                                        enforce,
                                    )
                                    .await?;
                                    return Ok(Some(response));
                                }
                            } else if question.field == Some(DraftQuestionField::Account) {
                                if let Some(choice) =
                                    Self::matching_account_choice(pending, &account_choices)
                                {
                                    let response = Self::apply_account_to_row(
                                        tx,
                                        member_id,
                                        submission_id,
                                        row,
                                        &choice,
                                        enforce,
                                    )
                                    .await?;
                                    return Ok(Some(response));
                                }
                            }
                        } else if question.field == Some(DraftQuestionField::Account) {
                            if let Some(next) = Self::required_question_for_row(submission_id, row)
                            {
                                let response =
                                    Self::record_question_response_in(tx, member_id, next, enforce)
                                        .await?;
                                return Ok(Some(response));
                            }
                        }
                    }
                }
                if is_explicit_addition(&request.text) {
                    Self::write_question_in(tx, member_id, None).await?;
                    return Ok(None);
                }
                let mut next = question.clone();
                next.submission_id = submission_id.to_string();
                next.text = "Which item did you mean? Choose one of the listed items.".to_string();
                let response =
                    Self::record_question_response_in(tx, member_id, next, enforce).await?;
                return Ok(Some(response));
            }

            if question.kind == DraftQuestionKind::RequiredField
                && question.field == Some(DraftQuestionField::Account)
            {
                if request
                    .target_row_id
                    .as_deref()
                    .is_some_and(|row_id| question.row_id.as_deref() != Some(row_id))
                {
                    let response = Self::current_response_in(tx, member_id, enforce).await?;
                    return Ok(Some(response));
                }
                let row = question
                    .row_id
                    .as_deref()
                    .and_then(|row_id| draft.rows.iter().find(|row| row.row_id == row_id));
                if let Some(row) = row {
                    if let Some(correction) = correction(&request.text, true) {
                        let response = Self::apply_correction_to_row(
                            tx,
                            member_id,
                            submission_id,
                            row,
                            &correction,
                            enforce,
                        )
                        .await?;
                        return Ok(Some(response));
                    }
                    if !is_explicit_addition(&request.text) {
                        if let Some(choice) =
                            Self::matching_account_choice(&request.text, &account_choices)
                        {
                            let response = Self::apply_account_to_row(
                                tx,
                                member_id,
                                submission_id,
                                row,
                                &choice,
                                enforce,
                            )
                            .await?;
                            return Ok(Some(response));
                        }
                    }
                }
                if is_explicit_addition(&request.text) {
                    Self::write_question_in(tx, member_id, None).await?;
                    return Ok(None);
                }
                let mut next = question.clone();
                next.submission_id = submission_id.to_string();
                let response =
                    Self::record_question_response_in(tx, member_id, next, enforce).await?;
                return Ok(Some(response));
            }
        }

        if let Some(correction) = correction(&request.text, !activity_rows.is_empty()) {
            let (selected, specific) = Self::selected_target_ids(
                &correction.target,
                &activity_rows,
                &account_choices,
                request.target_row_id.as_deref(),
            );
            if selected.len() == 1
                && (specific
                    || (activity_rows.len() == 1
                        && request.target_row_id.is_none()
                        && correction.target.ordinal.is_none()))
            {
                if let Some(row) = activity_rows
                    .iter()
                    .find(|row| row.row_id == selected[0])
                    .copied()
                {
                    let response = Self::apply_correction_to_row(
                        tx,
                        member_id,
                        submission_id,
                        row,
                        &correction,
                        enforce,
                    )
                    .await?;
                    return Ok(Some(response));
                }
            }
            let candidates = if specific {
                activity_rows
                    .iter()
                    .filter(|row| selected.contains(&row.row_id))
                    .copied()
                    .collect::<Vec<_>>()
            } else {
                activity_rows.clone()
            };
            let mut question = Self::correction_question(submission_id, &correction, &candidates);
            question.context = Some(request.text.clone());
            question.pending_text = Some(request.text.clone());
            let response =
                Self::record_question_response_in(tx, member_id, question, enforce).await?;
            return Ok(Some(response));
        }

        let unresolved = draft
            .rows
            .iter()
            .filter(|row| {
                row.kind != DraftRowKind::NewAccount
                    && row.account_id.is_none()
                    && row.proposed_row_id.is_none()
                    && row.account_name.is_none()
            })
            .collect::<Vec<_>>();
        if !unresolved.is_empty() {
            if let Some(choice) = Self::matching_account_choice(&request.text, &account_choices) {
                let hint = choice_hint(&request.text);
                let (selected, specific) = Self::selected_target_ids(
                    &hint,
                    &unresolved,
                    &account_choices,
                    request.target_row_id.as_deref(),
                );
                if selected.len() == 1
                    && (specific
                        || (unresolved.len() == 1
                            && request.target_row_id.is_none()
                            && hint.ordinal.is_none()))
                {
                    if let Some(row) = unresolved
                        .iter()
                        .find(|row| row.row_id == selected[0])
                        .copied()
                    {
                        let response = Self::apply_account_to_row(
                            tx,
                            member_id,
                            submission_id,
                            row,
                            &choice,
                            enforce,
                        )
                        .await?;
                        return Ok(Some(response));
                    }
                }
                let candidates = if specific {
                    unresolved
                        .iter()
                        .filter(|row| selected.contains(&row.row_id))
                        .copied()
                        .collect::<Vec<_>>()
                } else {
                    unresolved.clone()
                };
                let question = DraftQuestion {
                    submission_id: submission_id.to_string(),
                    kind: DraftQuestionKind::Target,
                    field: Some(DraftQuestionField::Account),
                    text: "Which item should use that account?".to_string(),
                    context: Some(request.text.clone()),
                    row_id: None,
                    targets: candidates
                        .iter()
                        .map(|row| Self::question_target(row))
                        .collect(),
                    pending_text: Some(request.text.clone()),
                };
                let response =
                    Self::record_question_response_in(tx, member_id, question, enforce).await?;
                return Ok(Some(response));
            }
            if !is_explicit_addition(&request.text) {
                let mut question = Self::question_for_rows(submission_id, &draft.rows)?;
                if let Some(question) = question.take() {
                    let response =
                        Self::record_question_response_in(tx, member_id, question, enforce).await?;
                    return Ok(Some(response));
                }
            }
        }

        Ok(None)
    }

    /// Resolve only safe, deterministic follow-ups before optional provider
    /// work. Returning `None` preserves the existing assistant proposal path.
    pub async fn resolve_local_follow_up(
        &self,
        member_id: i64,
        submission_id: &str,
        request: &PromptRequest,
        enforce: bool,
    ) -> AppResult<Option<DraftResponse>> {
        let mut tx = self.pool.begin_with("BEGIN IMMEDIATE").await?;
        Self::ensure_draft_in(&mut *tx, member_id, &today_string()).await?;
        if Self::response_recorded_in(&mut tx, member_id, submission_id).await? {
            let response = Self::current_response_in(&mut tx, member_id, enforce).await?;
            tx.commit().await?;
            return Ok(Some(response));
        }
        let meta = Self::draft_meta_in(&mut *tx, member_id).await?;
        let mut rows = Self::draft_rows_in(&mut *tx, member_id).await?;
        Self::refresh_draft_rows_in(&mut *tx, member_id, enforce, &mut rows).await?;
        let prompts = Self::draft_prompts_in(&mut *tx, member_id).await?;
        let draft = Self::draft_from_parts(member_id, meta, rows, prompts)?;
        let response =
            Self::resolve_follow_up_in(&mut tx, member_id, submission_id, request, &draft, enforce)
                .await?;
        tx.commit().await?;
        Ok(response)
    }

    pub async fn discard(&self, member_id: i64) -> AppResult<()> {
        let mut tx = self.pool.begin_with("BEGIN IMMEDIATE").await?;
        sqlx::query("DELETE FROM draft_rows WHERE member_id = ?")
            .bind(member_id)
            .execute(&mut *tx)
            .await?;
        sqlx::query("DELETE FROM draft_prompts WHERE member_id = ?")
            .bind(member_id)
            .execute(&mut *tx)
            .await?;
        Self::write_question_in(&mut *tx, member_id, None).await?;
        // Keep the revision monotonic. Save receipts are keyed by member and
        // revision and intentionally survive draft clearance, so resetting the
        // draft to revision zero would let a later draft replay an old receipt.
        sqlx::query(
            "UPDATE drafts SET revision = revision + 1, local_date = ?, updated_at = ? WHERE member_id = ?",
        )
        .bind(today_string())
        .bind(now_string())
        .bind(member_id)
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(())
    }

    /// Commit a reviewed revision atomically. A repeat of the same
    /// `(member_id, revision)` returns the original receipt without posting.
    pub async fn save_reviewed(
        &self,
        member_id: i64,
        revision: i64,
        enforce: bool,
    ) -> AppResult<SaveReceipt> {
        let save_key = format!("{member_id}:{revision}");
        if let Some(json) = sqlx::query_scalar::<_, String>(
            "SELECT result_json FROM save_receipts WHERE save_key = ?",
        )
        .bind(&save_key)
        .fetch_optional(&self.pool)
        .await?
        {
            return decode_receipt(&json);
        }

        let mut tx = self.pool.begin_with("BEGIN IMMEDIATE").await?;
        if let Some(json) = sqlx::query_scalar::<_, String>(
            "SELECT result_json FROM save_receipts WHERE save_key = ?",
        )
        .bind(&save_key)
        .fetch_optional(&mut *tx)
        .await?
        {
            return decode_receipt(&json);
        }

        let meta = Self::draft_meta_in(&mut *tx, member_id).await?;
        if meta.is_none() {
            return Err(AppError::BadRequest(
                "draft changed; review again".to_string(),
            ));
        }
        let mut draft = Self::draft_from_parts(
            member_id,
            meta,
            Self::draft_rows_in(&mut *tx, member_id).await?,
            Self::draft_prompts_in(&mut *tx, member_id).await?,
        )?;
        if draft.revision != revision {
            return Err(AppError::BadRequest(
                "draft changed; review again".to_string(),
            ));
        }
        if draft.question.is_some() {
            return Err(AppError::BadRequest(
                "draft has an unresolved question; answer it or edit the draft manually before saving"
                    .to_string(),
            ));
        }

        Self::refresh_draft_rows_in(&mut *tx, member_id, enforce, &mut draft.rows).await?;
        let structural: Vec<String> = draft
            .rows
            .iter()
            .filter(|row| row.status == DraftRowStatus::NeedsInput)
            .flat_map(|row| {
                row.issues
                    .iter()
                    .map(|issue| format!("{}: {}", row.row_id, issue))
                    .collect::<Vec<_>>()
            })
            .collect();
        if !structural.is_empty() {
            return Err(AppError::BadRequest(format!(
                "draft has unresolved issues: {}",
                structural.join("; ")
            )));
        }

        let new_account_rows: Vec<DraftRow> = draft
            .rows
            .iter()
            .filter(|row| row.kind == DraftRowKind::NewAccount)
            .cloned()
            .collect();
        let mut proposed_ids = HashMap::<String, i64>::new();
        let mut accounts_created = Vec::new();

        for new_row in &new_account_rows {
            let opening = match (new_row.opening_balance_minor, new_row.current_balance_minor) {
                (Some(opening), _) => opening,
                (None, Some(current)) => {
                    let mut balance = i128::from(current);
                    for activity in &draft.rows {
                        if activity.row_id == new_row.row_id || activity.transfer_request {
                            continue;
                        }
                        let amount = i128::from(activity.amount_minor.unwrap_or(0));
                        match activity.kind {
                            // Opening = stated current - signed effects. An
                            // expense/transfer_out reduces the balance, so it
                            // must be added back when walking backwards.
                            DraftRowKind::Expense => {
                                if source_uses_new_account(activity, &new_row.row_id, &new_row.name)
                                {
                                    balance += amount;
                                }
                            }
                            DraftRowKind::Income => {
                                if source_uses_new_account(activity, &new_row.row_id, &new_row.name)
                                {
                                    balance -= amount;
                                }
                            }
                            DraftRowKind::Transfer => {
                                if source_uses_new_account(activity, &new_row.row_id, &new_row.name)
                                {
                                    balance += amount;
                                }
                                if destination_uses_new_account(
                                    activity,
                                    &new_row.row_id,
                                    &new_row.name,
                                ) {
                                    balance -= amount;
                                }
                            }
                            DraftRowKind::NewAccount => {}
                        }
                    }
                    Self::checked_i64(balance, "opening balance")?
                }
                (None, None) => {
                    return Err(AppError::BadRequest(format!(
                        "{}: add an opening or current balance",
                        new_row.row_id
                    )))
                }
            };

            let account = Self::insert_account(
                &mut *tx,
                CreateAccountRequest {
                    name: new_row.name.clone(),
                    currency: "INR".to_string(),
                    opening_balance_minor: opening,
                    account_type: new_row.account_type.clone(),
                    note: Some(new_row.note.clone()),
                    opening_date: new_row.opening_date.clone(),
                    hide_from_selection: false,
                    hide_from_reports: false,
                    credit_limit_minor: new_row.credit_limit_minor,
                    cutoff_day: new_row.cutoff_day,
                    due_day: new_row.due_day,
                },
                Some(member_id),
                Some(member_id),
                Some(save_key.as_str()),
            )
            .await?;
            proposed_ids.insert(new_row.row_id.clone(), account.id);
            sqlx::query(
                "UPDATE member_aliases
                 SET account_id = ?, proposed_row_id = NULL
                 WHERE member_id = ? AND proposed_row_id = ?",
            )
            .bind(account.id)
            .bind(member_id)
            .bind(&new_row.row_id)
            .execute(&mut *tx)
            .await?;
            accounts_created.push(account.id);
        }

        let account_rows = sqlx::query_as::<_, (i64, String)>("SELECT id, name FROM accounts")
            .fetch_all(&mut *tx)
            .await?;
        let mut by_name = HashMap::<String, Vec<i64>>::new();
        for (id, name) in account_rows {
            by_name.entry(normalize_alias(&name)).or_default().push(id);
        }

        let mut unresolved = Vec::new();
        let mut resolved = HashMap::<String, i64>::new();
        for row in &draft.rows {
            if row.kind == DraftRowKind::NewAccount {
                continue;
            }
            let source = Self::resolve_draft_account(
                row.account_id,
                row.proposed_row_id.as_deref(),
                row.account_name.as_deref(),
                &proposed_ids,
                &by_name,
                &format!("{}: sending account", row.row_id),
                &mut unresolved,
            );
            let destination = if row.kind == DraftRowKind::Transfer {
                Some(Self::resolve_draft_account(
                    row.to_account_id,
                    row.to_proposed_row_id.as_deref(),
                    row.to_account_name.as_deref(),
                    &proposed_ids,
                    &by_name,
                    &format!("{}: receiving account", row.row_id),
                    &mut unresolved,
                ))
            } else {
                None
            };
            if let Some(source) = source {
                resolved.insert(row.row_id.clone(), source);
            }
            if let Some(Some(id)) = destination {
                resolved.insert(format!("{}:to", row.row_id), id);
            }
        }
        if !unresolved.is_empty() {
            return Err(AppError::BadRequest(format!(
                "draft has unresolved issues: {}",
                unresolved.join("; ")
            )));
        }

        let mut entry_ids = Vec::new();
        let mut transfer_ids = Vec::new();
        let mut pending_request_ids = Vec::new();

        for row in &draft.rows {
            let date = row
                .date
                .clone()
                .filter(|value| is_valid_calendar_date(value))
                .unwrap_or_else(|| draft.local_date.clone());
            let occurred_at = format!("{date}T12:00:00");
            let amount = row.amount_minor.unwrap_or(0);
            let account_id = match resolved.get(&row.row_id).copied() {
                Some(id) => id,
                None => continue,
            };

            match row.kind {
                DraftRowKind::Expense | DraftRowKind::Income => {
                    Self::ensure_account_write_in(&mut *tx, enforce, member_id, account_id).await?;
                    let id = Self::write_entry(
                        &mut *tx,
                        TransactionRequest {
                            kind: if row.kind == DraftRowKind::Income {
                                TransactionKind::Income
                            } else {
                                TransactionKind::Expense
                            },
                            account_id,
                            amount_minor: amount,
                            name: row.name.clone(),
                            category_id: row.category_id,
                            reconciled: false,
                            note: Some(row.note.clone()),
                            occurred_at: Some(occurred_at),
                            labels: None,
                        },
                        Some(member_id),
                        Some(save_key.as_str()),
                    )
                    .await?;
                    entry_ids.push(id);
                }
                DraftRowKind::Transfer => {
                    let destination_id = resolved
                        .get(&format!("{}:to", row.row_id))
                        .copied()
                        .ok_or_else(|| {
                            AppError::BadRequest(format!(
                                "{}: choose a receiving account",
                                row.row_id
                            ))
                        })?;
                    Self::ensure_account_write_in(&mut *tx, enforce, member_id, account_id).await?;
                    let source_owner = Self::account_owner(&mut *tx, account_id).await?;
                    let destination_owner = Self::account_owner(&mut *tx, destination_id).await?;
                    if source_owner == destination_owner {
                        if enforce {
                            Self::ensure_account_write_in(
                                &mut *tx,
                                enforce,
                                member_id,
                                destination_id,
                            )
                            .await?;
                        }
                        let id = Self::write_transfer(
                            &mut *tx,
                            TransferRequest {
                                from_account_id: account_id,
                                to_account_id: destination_id,
                                amount_minor: amount,
                                name: row.name.clone(),
                                reconciled: false,
                                note: Some(row.note.clone()),
                                occurred_at: Some(occurred_at),
                                labels: None,
                            },
                            Some(member_id),
                            Some(save_key.as_str()),
                        )
                        .await?;
                        transfer_ids.push(id);
                    } else {
                        let recipient = destination_owner.ok_or_else(|| {
                            AppError::BadRequest(format!(
                                "{}: the receiving account needs an owner",
                                row.row_id
                            ))
                        })?;
                        let sender = source_owner.unwrap_or(member_id);
                        if sender == recipient {
                            return Err(AppError::BadRequest(format!(
                                "{}: a transfer must have two different members",
                                row.row_id
                            )));
                        }
                        let id = crate::store::transfer_requests::create_request_in(
                            &mut *tx,
                            NewTransferRequest {
                                source_account_id: account_id,
                                destination_account_id: destination_id,
                                amount_minor: amount,
                                name: row.name.clone(),
                                note: row.note.clone(),
                                requested_date: date,
                                sender_member_id: sender,
                                recipient_member_id: recipient,
                                source_batch_id: Some(save_key.clone()),
                                original_transfer_id: None,
                                labels: None,
                            },
                        )
                        .await?;
                        pending_request_ids.push(id);
                    }
                }
                DraftRowKind::NewAccount => {}
            }
        }

        let created_at = now_string();
        let receipt = SaveReceipt {
            batch_id: save_key.clone(),
            member_id,
            revision,
            accounts_created,
            entry_ids,
            transfer_ids,
            pending_request_ids,
            created_at: created_at.clone(),
        };
        sqlx::query(
            "INSERT INTO save_receipts (save_key, member_id, revision, result_json, created_at)
             VALUES (?, ?, ?, ?, ?)
             ON CONFLICT(save_key) DO NOTHING",
        )
        .bind(&save_key)
        .bind(member_id)
        .bind(revision)
        .bind(encode_json(&receipt)?)
        .bind(&created_at)
        .execute(&mut *tx)
        .await?;

        sqlx::query("DELETE FROM draft_rows WHERE member_id = ?")
            .bind(member_id)
            .execute(&mut *tx)
            .await?;
        sqlx::query("DELETE FROM draft_prompts WHERE member_id = ?")
            .bind(member_id)
            .execute(&mut *tx)
            .await?;
        Self::write_question_in(&mut *tx, member_id, None).await?;
        sqlx::query(
            "UPDATE drafts SET revision = revision + 1, local_date = ?, updated_at = ? WHERE member_id = ?",
        )
        .bind(today_string())
        .bind(&created_at)
        .bind(member_id)
        .execute(&mut *tx)
        .await?;

        tx.commit().await?;
        Ok(receipt)
    }

    async fn account_owner<'e, E>(executor: E, account_id: i64) -> AppResult<Option<i64>>
    where
        E: Executor<'e, Database = Sqlite>,
    {
        sqlx::query_scalar::<_, Option<i64>>("SELECT owner_member_id FROM accounts WHERE id = ?")
            .bind(account_id)
            .fetch_one(executor)
            .await
            .map_err(AppError::from)
    }

    fn resolve_draft_account(
        account_id: Option<i64>,
        proposed_row_id: Option<&str>,
        account_name: Option<&str>,
        proposed_ids: &HashMap<String, i64>,
        by_name: &HashMap<String, Vec<i64>>,
        label: &str,
        issues: &mut Vec<String>,
    ) -> Option<i64> {
        if let Some(id) = account_id {
            return Some(id);
        }
        if let Some(row_id) = proposed_row_id {
            return match proposed_ids.get(row_id) {
                Some(id) => Some(*id),
                None => {
                    issues.push(format!("{label}: proposed account was not created"));
                    None
                }
            };
        }
        if let Some(name) = account_name {
            let key = normalize_alias(name);
            return match by_name.get(&key) {
                Some(ids) if ids.len() == 1 => Some(ids[0]),
                Some(_) => {
                    issues.push(format!("{label}: account name is ambiguous"));
                    None
                }
                None => {
                    issues.push(format!("{label}: account name was not found"));
                    None
                }
            };
        }
        issues.push(format!("{label}: choose an account"));
        None
    }

    /// Explicit allowlist of account and category names for an assistant
    /// request. Never includes ledger history, balances, or other prompts.
    pub async fn draft_context(
        &self,
        member_id: i64,
        draft: &Draft,
        enforce: bool,
    ) -> AppResult<(Vec<AssistantAccountName>, Vec<AssistantCategoryName>)> {
        let mut referenced_ids = HashSet::new();
        let mut referenced_names = HashSet::new();
        for row in &draft.rows {
            if let Some(id) = row.account_id {
                referenced_ids.insert(id);
            }
            if let Some(id) = row.to_account_id {
                referenced_ids.insert(id);
            }
            if let Some(name) = &row.account_name {
                referenced_names.insert(normalize_alias(name));
            }
            if let Some(name) = &row.to_account_name {
                referenced_names.insert(normalize_alias(name));
            }
        }

        let accounts = sqlx::query_as::<_, (i64, String, Option<i64>, Option<String>, bool)>(
            "SELECT a.id, a.name, a.owner_member_id, m.name, a.hide_from_selection
             FROM accounts a
             LEFT JOIN members m ON m.id = a.owner_member_id
             ORDER BY a.id",
        )
        .fetch_all(&self.pool)
        .await?;
        let needs_matching_names = draft.rows.iter().any(|row| {
            row.account_name.is_some()
                || row.to_account_name.is_some()
                || (row.kind != DraftRowKind::NewAccount && row.account_id.is_none())
        });
        let account_names = accounts
            .into_iter()
            .filter(|(id, name, owner, _, hidden)| {
                let referenced = referenced_ids.contains(id)
                    || referenced_names.contains(&normalize_alias(name));
                referenced
                    || if enforce {
                        !hidden
                    } else {
                        needs_matching_names && owner == &Some(member_id)
                    }
            })
            .take(50)
            .map(|(id, name, owner, owner_name, _)| AssistantAccountName {
                id,
                name,
                owner_name: enforce.then_some(owner_name).flatten(),
                read_only: enforce && owner != Some(member_id),
            })
            .collect();

        let categories = sqlx::query_as::<_, (i64, String, String)>(
            "SELECT id, name, kind FROM categories
             WHERE archived_at IS NULL ORDER BY kind, sort_order, name LIMIT 50",
        )
        .fetch_all(&self.pool)
        .await?;
        let category_names = categories
            .into_iter()
            .map(|(id, name, kind)| AssistantCategoryName { id, name, kind })
            .collect();
        Ok((account_names, category_names))
    }
}
