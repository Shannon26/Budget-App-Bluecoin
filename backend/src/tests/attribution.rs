use super::*;

async fn pool_before_014() -> (SqlitePool, TempDir) {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("legacy.db");
    let options = SqliteConnectOptions::from_str(&format!("sqlite://{}?mode=rwc", path.display()))
        .unwrap()
        .create_if_missing(true)
        .foreign_keys(true);
    let pool = SqlitePoolOptions::new()
        .max_connections(3)
        .connect_with(options)
        .await
        .unwrap();
    for migration in [
        include_str!("../../migrations/001_init.sql"),
        include_str!("../../migrations/002_categories_and_ledger.sql"),
        include_str!("../../migrations/003_fix_dining_category.sql"),
        include_str!("../../migrations/004_category_budgets.sql"),
        include_str!("../../migrations/005_account_types.sql"),
        include_str!("../../migrations/006_account_metadata.sql"),
        include_str!("../../migrations/007_credit_card_metadata.sql"),
        include_str!("../../migrations/008_labels.sql"),
        include_str!("../../migrations/009_overall_budget.sql"),
        include_str!("../../migrations/010_household.sql"),
        include_str!("../../migrations/011_drafts.sql"),
        include_str!("../../migrations/012_transfer_requests.sql"),
        include_str!("../../migrations/013_assistant_usage.sql"),
    ] {
        sqlx::raw_sql(migration).execute(&pool).await.unwrap();
    }
    (pool, directory)
}

#[tokio::test]
async fn migration_014_preserves_legacy_rows_and_backfills_filter_ownership() {
    let (pool, _directory) = pool_before_014().await;
    let first = sqlx::query_scalar::<_, i64>(
        "INSERT INTO accounts (name, currency, opening_balance_minor, created_at)
         VALUES ('Legacy A', 'INR', 100000, '2026-01-01T00:00:00Z') RETURNING id",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    let second = sqlx::query_scalar::<_, i64>(
        "INSERT INTO accounts (name, currency, opening_balance_minor, created_at)
         VALUES ('Legacy B', 'INR', 200000, '2026-01-01T00:00:00Z') RETURNING id",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    let transfer = sqlx::query_scalar::<_, i64>(
        "INSERT INTO transfers (from_account_id, to_account_id, amount_minor, note, occurred_at, created_at)
         VALUES (?, ?, 1000, 'Legacy transfer', '2026-01-02T12:00:00', '2026-01-01T00:00:00Z') RETURNING id",
    )
    .bind(first)
    .bind(second)
    .fetch_one(&pool)
    .await
    .unwrap();
    for (kind, account_id) in [("transfer_out", first), ("transfer_in", second)] {
        sqlx::query(
            "INSERT INTO entries (kind, account_id, amount_minor, note, occurred_at, created_at, transfer_id)
             VALUES (?, ?, 1000, 'Legacy transfer', '2026-01-02T12:00:00', '2026-01-01T00:00:00Z', ?)",
        )
        .bind(kind)
        .bind(account_id)
        .bind(transfer)
        .execute(&pool)
        .await
        .unwrap();
    }
    sqlx::query(
        "INSERT INTO saved_filters (name, definition_json, created_at, updated_at)
         VALUES ('Legacy filter', '{}', '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z')",
    )
    .execute(&pool)
    .await
    .unwrap();

    sqlx::raw_sql(include_str!(
        "../../migrations/014_attribution_and_preferences.sql"
    ))
    .execute(&pool)
    .await
    .unwrap();

    assert_eq!(
        sqlx::query_scalar::<_, i64>("SELECT COUNT(*) FROM accounts")
            .fetch_one(&pool)
            .await
            .unwrap(),
        2
    );
    assert_eq!(
        sqlx::query_scalar::<_, i64>("SELECT COUNT(*) FROM transfers")
            .fetch_one(&pool)
            .await
            .unwrap(),
        1
    );
    assert_eq!(
        sqlx::query_scalar::<_, i64>("SELECT COUNT(*) FROM entries")
            .fetch_one(&pool)
            .await
            .unwrap(),
        2
    );
    assert_eq!(
        sqlx::query_scalar::<_, i64>("SELECT member_id FROM saved_filters")
            .fetch_one(&pool)
            .await
            .unwrap(),
        1
    );
    for table in ["accounts", "entries", "transfers"] {
        let columns = sqlx::query_scalar::<_, String>(&format!(
            "SELECT name FROM pragma_table_info('{table}') WHERE name IN ('saved_by_member_id', 'source_batch_id') ORDER BY name"
        ))
        .fetch_all(&pool)
        .await
        .unwrap();
        assert_eq!(columns, vec!["saved_by_member_id", "source_batch_id"]);
        let nulls = sqlx::query_scalar::<_, i64>(&format!(
            "SELECT COUNT(*) FROM {table} WHERE saved_by_member_id IS NOT NULL OR source_batch_id IS NOT NULL"
        ))
        .fetch_one(&pool)
        .await
        .unwrap();
        assert_eq!(nulls, 0);
    }
    let request_columns = sqlx::query_scalar::<_, i64>(
        "SELECT COUNT(*) FROM pragma_table_info('transfer_requests') WHERE name = 'labels_json'",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(request_columns, 1);
}

#[tokio::test]
async fn migration_015_preserves_the_active_draft_and_adds_a_nullable_question() {
    let (pool, _directory) = pool_before_014().await;
    sqlx::raw_sql(include_str!(
        "../../migrations/014_attribution_and_preferences.sql"
    ))
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO drafts (member_id, revision, local_date, updated_at)
         VALUES (1, 7, '2026-11-29', '2026-11-29T00:00:00Z')",
    )
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO draft_rows (member_id, row_id, ordinal, kind, data_json, status, updated_at)
         VALUES (1, 'legacy-row', 1, 'expense', ?, 'needs_input', '2026-11-29T00:00:00Z')",
    )
    .bind(r#"{"row_id":"legacy-row","kind":"expense","name":"Legacy lunch","amount_minor":25000,"date":"2026-11-29","manual":true}"#)
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO draft_prompts (member_id, submission_id, seq, role, text, created_at)
         VALUES (1, 'legacy-prompt', 1, 'member', 'I spent ₹250.', '2026-11-29T00:00:00Z')",
    )
    .execute(&pool)
    .await
    .unwrap();

    sqlx::raw_sql(include_str!("../../migrations/015_draft_questions.sql"))
        .execute(&pool)
        .await
        .unwrap();

    assert_eq!(
        sqlx::query_scalar::<_, i64>("SELECT revision FROM drafts WHERE member_id = 1")
            .fetch_one(&pool)
            .await
            .unwrap(),
        7
    );
    assert_eq!(
        sqlx::query_scalar::<_, i64>("SELECT COUNT(*) FROM draft_rows WHERE member_id = 1")
            .fetch_one(&pool)
            .await
            .unwrap(),
        1
    );
    assert_eq!(
        sqlx::query_scalar::<_, i64>("SELECT COUNT(*) FROM draft_prompts WHERE member_id = 1")
            .fetch_one(&pool)
            .await
            .unwrap(),
        1
    );
    assert_eq!(
        sqlx::query_scalar::<_, i64>(
            "SELECT COUNT(*) FROM pragma_table_info('drafts') WHERE name = 'question_json'",
        )
        .fetch_one(&pool)
        .await
        .unwrap(),
        1
    );
    assert!(
        sqlx::query_scalar::<_, Option<String>>("SELECT question_json FROM drafts WHERE member_id = 1")
            .fetch_one(&pool)
            .await
            .unwrap()
            .is_none()
    );

    sqlx::raw_sql(include_str!(
        "../../migrations/016_draft_assistant_history.sql"
    ))
    .execute(&pool)
    .await
    .unwrap();
    let draft = Store::new(pool).load_draft(1, false).await.unwrap();
    assert_eq!(draft.rows.len(), 1);
    assert_eq!(draft.rows[0].row_id, "legacy-row");
    assert_eq!(draft.prompts.len(), 1);
    assert!(draft.prompts[0].thinking.is_none());
    assert!(draft.question.is_none());
}

#[tokio::test]
async fn saved_filters_are_private_and_cross_member_crud_is_not_found() {
    let (app, _pool, _directory) = setup_household().await;
    let (status, created) = send_json_as(
        &app,
        1,
        "POST",
        "/api/filters",
        json!({ "name": "Member A filter", "definition": { "search": "A" } }),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{created}");
    let id = created["id"].as_i64().unwrap();
    let (status, other) = get_as(&app, 2, "/api/filters").await;
    assert_eq!(status, StatusCode::OK);
    assert!(other.as_array().unwrap().is_empty());
    let (status, _) = send_json_as(
        &app,
        2,
        "PUT",
        &format!("/api/filters/{id}"),
        json!({ "name": "Stolen", "definition": {} }),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (status, _) =
        send_json_as(&app, 2, "DELETE", &format!("/api/filters/{id}"), json!({})).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (status, own) = get_as(&app, 1, "/api/filters").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(own.as_array().unwrap().len(), 1);
}

#[tokio::test]
async fn standalone_and_batch_writes_persist_saver_and_batch_attribution() {
    let (app, pool, _directory) = setup_household().await;
    let (_, first) = send_json_as(
        &app,
        1,
        "POST",
        "/api/accounts",
        json!({ "name": "Attribution A", "opening_balance_minor": 100000 }),
    )
    .await;
    let (_, second) = send_json_as(
        &app,
        1,
        "POST",
        "/api/accounts",
        json!({ "name": "Attribution B", "opening_balance_minor": 100000 }),
    )
    .await;
    let first_id = first["id"].as_i64().unwrap();
    let second_id = second["id"].as_i64().unwrap();
    let (status, _) = send_json_as(
        &app,
        1,
        "POST",
        "/api/transactions",
        json!({ "kind": "expense", "account_id": first_id, "amount_minor": 100, "name": "Standalone entry" }),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    let (status, _) = send_json_as(
        &app,
        1,
        "POST",
        "/api/transfers",
        json!({ "from_account_id": first_id, "to_account_id": second_id, "amount_minor": 100, "name": "Standalone transfer" }),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    let (status, ledger) = get_as(&app, 1, "/api/ledger").await;
    assert_eq!(status, StatusCode::OK, "{ledger}");
    for entry in ledger["entries"].as_array().unwrap() {
        assert_eq!(entry["saved_by_member_id"], 1);
        assert_eq!(entry["saved_by_member_name"], "Member A");
        assert_eq!(entry["source_batch_id"], Value::Null);
    }

    send_json_as(&app, 1, "POST", "/api/draft/discard", json!({})).await;
    let (status, draft) = send_json_as(
        &app,
        1,
        "POST",
        "/api/draft/rows",
        json!({
            "row_id": "batch-account",
            "kind": "new_account",
            "name": "Batch account",
            "date": "2026-11-28",
            "opening_balance_minor": 100000,
            "manual": true
        }),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{draft}");
    let (status, draft) = send_json_as(
        &app,
        1,
        "POST",
        "/api/draft/rows",
        json!({
            "row_id": "batch-entry",
            "kind": "expense",
            "name": "Batch entry",
            "amount_minor": 100,
            "date": "2026-11-28",
            "proposed_row_id": "batch-account",
            "manual": true
        }),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{draft}");
    let (status, receipt) = send_json_as(
        &app,
        1,
        "POST",
        "/api/draft/save",
        json!({ "revision": draft["revision"] }),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{receipt}");
    let batch_id = receipt["batch_id"].as_str().unwrap();
    let (status, filtered) = get_as(&app, 1, &format!("/api/ledger?batch_id={batch_id}")).await;
    assert_eq!(status, StatusCode::OK, "{filtered}");
    assert_eq!(filtered["total_count"], 1);
    assert_eq!(filtered["entries"][0]["name"], "Batch entry");
    assert_eq!(filtered["entries"][0]["source_batch_id"], batch_id);
    assert_eq!(filtered["entries"][0]["saved_by_member_name"], "Member A");
    let account_id = receipt["accounts_created"][0].as_i64().unwrap();
    let stored = sqlx::query_as::<_, (Option<i64>, Option<String>)>(
        "SELECT saved_by_member_id, source_batch_id FROM accounts WHERE id = ?",
    )
    .bind(account_id)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(stored, (Some(1), Some(batch_id.to_string())));
}

#[tokio::test]
async fn transfer_request_labels_persist_and_carry_through_approval_atomically() {
    let (app, pool, _directory) = setup_household().await;
    let (_, source) = send_json_as(
        &app,
        1,
        "POST",
        "/api/accounts",
        json!({ "name": "Label source", "opening_balance_minor": 100000 }),
    )
    .await;
    let (_, destination) = send_json_as(
        &app,
        2,
        "POST",
        "/api/accounts",
        json!({ "name": "Label destination", "opening_balance_minor": 100000 }),
    )
    .await;
    let (status, label) = send_json_as(
        &app,
        1,
        "POST",
        "/api/labels",
        json!({ "name": "Carry label" }),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{label}");
    let label_id = label["id"].as_i64().unwrap();
    let request_id = sqlx::query_scalar::<_, i64>(
        "INSERT INTO transfer_requests
            (source_account_id, destination_account_id, amount_minor, name, note, requested_date,
             sender_member_id, recipient_member_id, status, created_at, labels_json)
         VALUES (?, ?, 1000, 'Labelled request', '', '2026-11-28', 1, 2, 'pending', ?, ?)
         RETURNING id",
    )
    .bind(source["id"].as_i64().unwrap())
    .bind(destination["id"].as_i64().unwrap())
    .bind(chrono::Utc::now().to_rfc3339())
    .bind(format!("[{label_id}]"))
    .fetch_one(&pool)
    .await
    .unwrap();
    let (status, requests) = get_as(&app, 1, "/api/transfer-requests").await;
    assert_eq!(status, StatusCode::OK, "{requests}");
    assert_eq!(requests["outgoing"][0]["labels"][0]["id"], label_id);
    let (status, decision) = send_json_as(
        &app,
        2,
        "POST",
        &format!("/api/transfer-requests/{request_id}/approve"),
        json!({}),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{decision}");
    let transfer_id = decision["posted_transfer_id"].as_i64().unwrap();
    let (status, detail) = get_as(&app, 1, &format!("/api/transfers/{transfer_id}")).await;
    assert_eq!(status, StatusCode::OK, "{detail}");
    assert_eq!(detail["labels"][0]["id"], label_id);
    assert_eq!(detail["reconciled"], false);
    assert_eq!(detail["saved_by_member_id"], 2);

    let bad_request = sqlx::query_scalar::<_, i64>(
        "INSERT INTO transfer_requests
            (source_account_id, destination_account_id, amount_minor, name, note, requested_date,
             sender_member_id, recipient_member_id, status, created_at, labels_json)
         VALUES (?, ?, 1000, 'Bad label request', '', '2026-11-28', 1, 2, 'pending', ?, '[999999]')
         RETURNING id",
    )
    .bind(source["id"].as_i64().unwrap())
    .bind(destination["id"].as_i64().unwrap())
    .bind(chrono::Utc::now().to_rfc3339())
    .fetch_one(&pool)
    .await
    .unwrap();
    let (status, _) = send_json_as(
        &app,
        2,
        "POST",
        &format!("/api/transfer-requests/{bad_request}/approve"),
        json!({}),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let status =
        sqlx::query_scalar::<_, String>("SELECT status FROM transfer_requests WHERE id = ?")
            .bind(bad_request)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(status, "pending");
}
