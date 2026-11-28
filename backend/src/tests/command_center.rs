use super::*;

async fn draft(app: &Router) -> Value {
    let (status, body) = send_json(app, "GET", "/api/draft", json!({})).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    body
}

async fn add_row(app: &Router, row: Value) -> Value {
    let (status, body) = send_json(app, "POST", "/api/draft/rows", row).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    body
}

fn expense_row(row_id: &str, name: &str, amount: i64, account: Value) -> Value {
    let mut row = json!({
        "row_id": row_id,
        "kind": "expense",
        "name": name,
        "amount_minor": amount,
        "date": "2026-11-27",
        "manual": true
    });
    match account {
        Value::Number(id) => {
            row["account_id"] = Value::Number(id);
        }
        Value::String(name) => {
            row["account_name"] = Value::String(name);
        }
        _ => panic!("account must be an id or a name"),
    }
    row
}

#[tokio::test]
async fn manual_batch_creates_account_and_entries_with_a_repeatable_receipt() {
    let (app, _pool, _directory) = setup().await;
    let checking = create_account(&app, "Checking", 100000).await;
    let initial = draft(&app).await;
    let revision = initial["revision"].as_i64().unwrap();

    add_row(
        &app,
        json!({
            "row_id": "new-1",
            "kind": "new_account",
            "name": "HDFC",
            "date": "2026-11-27",
            "opening_balance_minor": 500000,
            "manual": true
        }),
    )
    .await;
    add_row(
        &app,
        expense_row("row-1", "Lunch", 24000, Value::String("HDFC".to_string())),
    )
    .await;
    let with_rows = add_row(
        &app,
        expense_row("row-2", "Coffee", 8000, Value::Number(checking.into())),
    )
    .await;
    assert_eq!(with_rows["rows"].as_array().unwrap().len(), 3);
    let reviewed_revision = with_rows["revision"].as_i64().unwrap();
    assert!(reviewed_revision > revision);

    let (status, receipt) = send_json(
        &app,
        "POST",
        "/api/draft/save",
        json!({ "revision": reviewed_revision }),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{receipt}");
    assert_eq!(receipt["accounts_created"].as_array().unwrap().len(), 1);
    assert_eq!(receipt["entry_ids"].as_array().unwrap().len(), 2);
    assert!(receipt["pending_request_ids"]
        .as_array()
        .unwrap()
        .is_empty());

    // Retrying the same reviewed Save returns the same receipt and posts nothing.
    let (status, retry) = send_json(
        &app,
        "POST",
        "/api/draft/save",
        json!({ "revision": reviewed_revision }),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{retry}");
    assert_eq!(retry, receipt);

    let current = state(&app).await;
    let hdfc = current["accounts"]
        .as_array()
        .unwrap()
        .iter()
        .find(|account| account["name"] == "HDFC")
        .unwrap();
    assert_eq!(hdfc["balance_minor"], 476000);
    let checking = current["accounts"]
        .as_array()
        .unwrap()
        .iter()
        .find(|account| account["name"] == "Checking")
        .unwrap();
    assert_eq!(checking["balance_minor"], 92000);

    let cleared = draft(&app).await;
    assert!(cleared["rows"].as_array().unwrap().is_empty());
    assert!(cleared["prompts"].as_array().unwrap().is_empty());
    assert!(cleared["revision"].as_i64().unwrap() > reviewed_revision);
}

#[tokio::test]
async fn discard_does_not_reuse_receipts_from_a_previous_draft() {
    let (app, _pool, _directory) = setup().await;
    let account = create_account(&app, "Cash", 10000).await;
    add_row(
        &app,
        expense_row("first-1", "First lunch", 100, Value::Number(account.into())),
    )
    .await;
    let first_draft = draft(&app).await;
    let first_revision = first_draft["revision"].as_i64().unwrap();
    let (status, first_receipt) = send_json(
        &app,
        "POST",
        "/api/draft/save",
        json!({ "revision": first_revision }),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{first_receipt}");

    let (status, _) = send_json(&app, "POST", "/api/draft/discard", json!({})).await;
    assert_eq!(status, StatusCode::OK);
    let fresh = draft(&app).await;
    assert!(fresh["revision"].as_i64().unwrap() > first_revision);

    // The original receipt remains replayable after discard.
    let (status, retried) = send_json(
        &app,
        "POST",
        "/api/draft/save",
        json!({ "revision": first_revision }),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{retried}");
    assert_eq!(retried, first_receipt);

    add_row(
        &app,
        expense_row(
            "second-1",
            "Second lunch",
            200,
            Value::Number(account.into()),
        ),
    )
    .await;
    let second_draft = draft(&app).await;
    let (status, second_receipt) = send_json(
        &app,
        "POST",
        "/api/draft/save",
        json!({ "revision": second_draft["revision"] }),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{second_receipt}");
    assert_ne!(second_receipt, first_receipt);
    assert_ne!(
        second_receipt["entry_ids"], first_receipt["entry_ids"],
        "a new draft must post a new entry instead of replaying the old receipt"
    );
    assert_eq!(state(&app).await["totals"]["expense_minor"], 300);
}

#[tokio::test]
async fn unresolved_rows_and_stale_revisions_cannot_save() {
    let (app, _pool, _directory) = setup().await;
    let account = create_account(&app, "Cash", 10000).await;
    add_row(
        &app,
        expense_row("row-1", "Lunch", 100, Value::Number(account.into())),
    )
    .await;
    let current = draft(&app).await;
    let revision = current["revision"].as_i64().unwrap();
    add_row(&app, expense_row("row-2", "Unclear", 200, json!("Mystery"))).await;
    let next = draft(&app).await;

    let (status, body) = send_json(
        &app,
        "POST",
        "/api/draft/save",
        json!({ "revision": next["revision"] }),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    assert!(body["error"].as_str().unwrap().contains("unresolved"));

    // A stale revision never posts the newer rows.
    let (status, body) = send_json(
        &app,
        "POST",
        "/api/draft/save",
        json!({ "revision": revision }),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    assert_eq!(state(&app).await["totals"]["expense_minor"], 0);
}

#[tokio::test]
async fn forced_mid_batch_failure_rolls_back_everything_and_keeps_the_draft() {
    let (app, pool, _directory) = setup().await;
    let account = create_account(&app, "Cash", 10000).await;
    add_row(
        &app,
        expense_row("row-1", "Lunch", 500, Value::Number(account.into())),
    )
    .await;
    let current = draft(&app).await;
    let revision = current["revision"].as_i64().unwrap();

    sqlx::query(
        "CREATE TRIGGER fail_lunch BEFORE INSERT ON entries
         WHEN NEW.name = 'Lunch'
         BEGIN SELECT RAISE(ABORT, 'forced failure'); END",
    )
    .execute(&pool)
    .await
    .unwrap();

    let (status, body) = send_json(
        &app,
        "POST",
        "/api/draft/save",
        json!({ "revision": revision }),
    )
    .await;
    assert_eq!(status, StatusCode::INTERNAL_SERVER_ERROR, "{body}");
    assert_eq!(state(&app).await["totals"]["expense_minor"], 0);
    let kept = draft(&app).await;
    assert_eq!(kept["revision"], revision);
    assert_eq!(kept["rows"].as_array().unwrap().len(), 1);

    sqlx::query("DROP TRIGGER fail_lunch")
        .execute(&pool)
        .await
        .unwrap();
    let (status, body) = send_json(
        &app,
        "POST",
        "/api/draft/save",
        json!({ "revision": revision }),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(state(&app).await["totals"]["expense_minor"], 500);
}

#[tokio::test]
async fn prompts_and_discard_are_private_and_scoped_to_one_member() {
    let (app, _pool, _directory) = setup_household().await;
    let (status, body) = send_json_as(
        &app,
        1,
        "POST",
        "/api/accounts",
        json!({ "name": "Mine", "opening_balance_minor": 10000 }),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    // New accounts are owned by their creator, so no assignment is needed.

    let (status, body) = send_json_as(
        &app,
        1,
        "POST",
        "/api/draft/prompt",
        json!({
            "text": "Yesterday I paid ₹240 for lunch",
            "client_prompt_id": "submission-1",
            "local_date": "2026-11-27"
        }),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let mine = get_as(&app, 1, "/api/draft").await.1;
    assert_eq!(mine["prompts"].as_array().unwrap().len(), 1);

    let (status, other) = get_as(&app, 2, "/api/draft").await;
    assert_eq!(status, StatusCode::OK, "{other}");
    assert!(other["prompts"].as_array().unwrap().is_empty());
    assert!(other["rows"].as_array().unwrap().is_empty());

    // Repeating a submission does not duplicate the transcript entry or rows.
    let (status, retried) = send_json_as(
        &app,
        1,
        "POST",
        "/api/draft/prompt",
        json!({
            "text": "Yesterday I paid ₹240 for lunch",
            "client_prompt_id": "submission-1",
            "local_date": "2026-11-27"
        }),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{retried}");
    let mine = get_as(&app, 1, "/api/draft").await.1;
    assert_eq!(mine["prompts"].as_array().unwrap().len(), 1);

    let (status, body) = send_json_as(&app, 1, "POST", "/api/draft/discard", json!({})).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let mine = get_as(&app, 1, "/api/draft").await.1;
    assert!(mine["prompts"].as_array().unwrap().is_empty());
}

#[tokio::test]
async fn current_balance_is_reconciled_backwards_to_an_opening_balance() {
    let (app, _pool, _directory) = setup().await;
    add_row(
        &app,
        json!({
            "row_id": "new-1",
            "kind": "new_account",
            "name": "HDFC",
            "date": "2026-11-27",
            "current_balance_minor": 500000,
            "manual": true
        }),
    )
    .await;
    add_row(
        &app,
        expense_row("row-1", "Lunch", 20000, Value::String("HDFC".to_string())),
    )
    .await;
    let current = draft(&app).await;
    let revision = current["revision"].as_i64().unwrap();
    let (status, receipt) = send_json(
        &app,
        "POST",
        "/api/draft/save",
        json!({ "revision": revision }),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{receipt}");
    let accounts = state(&app).await["accounts"].clone();
    let hdfc = accounts.as_array().unwrap()[0].clone();
    assert_eq!(hdfc["opening_balance_minor"], 520000);
    assert_eq!(hdfc["balance_minor"], 500000);
}

#[tokio::test]
async fn transfer_hints_and_assignment_permissions_match_the_save_path() {
    let (app, _pool, _directory) = setup_household().await;
    let (_, source) = send_json_as(
        &app,
        1,
        "POST",
        "/api/accounts",
        json!({ "name": "Hint source", "opening_balance_minor": 100000 }),
    )
    .await;
    let (_, destination) = send_json_as(
        &app,
        2,
        "POST",
        "/api/accounts",
        json!({ "name": "Hint destination", "opening_balance_minor": 100000 }),
    )
    .await;
    let source_id = source["id"].as_i64().unwrap();
    let destination_id = destination["id"].as_i64().unwrap();
    let (status, draft) = send_json_as(
        &app,
        1,
        "POST",
        "/api/draft/rows",
        json!({
            "row_id": "hint-transfer",
            "kind": "transfer",
            "name": "Needs approval",
            "amount_minor": 1000,
            "date": "2026-11-28",
            "account_id": source_id,
            "to_account_id": destination_id,
            "manual": true
        }),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{draft}");
    assert_eq!(draft["rows"][0]["transfer_request"], true);
    let loaded = get_as(&app, 1, "/api/draft").await.1;
    assert_eq!(loaded["rows"][0]["transfer_request"], true);

    let (status, _) = send_json_as(
        &app,
        2,
        "POST",
        "/api/draft/rows/assign-account",
        json!({ "row_ids": ["other-row"], "account_id": source_id }),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT);
}

#[tokio::test]
async fn invalid_dates_categories_proposed_links_and_same_accounts_block_ready_and_save() {
    let (app, _pool, _directory) = setup().await;
    let account = create_account(&app, "Validation account", 100000).await;
    let income_category = category_id(&app, "income", "Salary").await;

    let invalid = add_row(
        &app,
        json!({
            "row_id": "invalid-date",
            "kind": "expense",
            "name": "Invalid date",
            "amount_minor": 100,
            "date": "2026-02-30",
            "account_id": account,
            "manual": true
        }),
    )
    .await;
    assert_eq!(invalid["rows"][0]["status"], "needs_input");
    let (status, _) = send_json(
        &app,
        "POST",
        "/api/draft/save",
        json!({ "revision": invalid["revision"] }),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    send_json(&app, "POST", "/api/draft/discard", json!({})).await;

    let mismatch = add_row(
        &app,
        json!({
            "row_id": "category-mismatch",
            "kind": "expense",
            "name": "Wrong category",
            "amount_minor": 100,
            "date": "2026-11-28",
            "account_id": account,
            "category_id": income_category,
            "manual": true
        }),
    )
    .await;
    assert_eq!(mismatch["rows"][0]["status"], "needs_input");
    let (status, _) = send_json(
        &app,
        "POST",
        "/api/draft/save",
        json!({ "revision": mismatch["revision"] }),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    send_json(&app, "POST", "/api/draft/discard", json!({})).await;

    let dangling = add_row(
        &app,
        json!({
            "row_id": "dangling",
            "kind": "expense",
            "name": "Dangling account",
            "amount_minor": 100,
            "date": "2026-11-28",
            "proposed_row_id": "missing-account",
            "manual": true
        }),
    )
    .await;
    assert_eq!(dangling["rows"][0]["status"], "needs_input");
    assert!(dangling["rows"][0]["issues"]
        .as_array()
        .unwrap()
        .iter()
        .any(|issue| issue.as_str().unwrap().contains("proposed sending account")));
    let (status, _) = send_json(
        &app,
        "POST",
        "/api/draft/save",
        json!({ "revision": dangling["revision"] }),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    send_json(&app, "POST", "/api/draft/discard", json!({})).await;

    let same = add_row(
        &app,
        json!({
            "row_id": "same-account",
            "kind": "transfer",
            "name": "Same account",
            "amount_minor": 100,
            "date": "2026-11-28",
            "account_id": account,
            "to_account_id": account,
            "manual": true
        }),
    )
    .await;
    assert_eq!(same["rows"][0]["status"], "needs_input");
    assert!(same["rows"][0]["issues"]
        .as_array()
        .unwrap()
        .iter()
        .any(|issue| issue.as_str().unwrap().contains("two different")));
}

#[tokio::test]
async fn proposed_destinations_card_metadata_and_null_opening_date_survive_batch_save() {
    let (app, _pool, _directory) = setup().await;
    add_row(
        &app,
        json!({
            "row_id": "new-card",
            "kind": "new_account",
            "name": "Batch card",
            "date": "2026-11-28",
            "current_balance_minor": 500000,
            "account_type": "credit_card",
            "credit_limit_minor": 1000000,
            "cutoff_day": 18,
            "due_day": 2,
            "manual": true
        }),
    )
    .await;
    add_row(
        &app,
        json!({
            "row_id": "new-savings",
            "kind": "new_account",
            "name": "Batch savings",
            "date": "2026-11-28",
            "opening_date": "2026-11-01",
            "opening_balance_minor": 100000,
            "account_type": "savings",
            "manual": true
        }),
    )
    .await;
    add_row(
        &app,
        json!({
            "row_id": "card-expense",
            "kind": "expense",
            "name": "Card lunch",
            "amount_minor": 20000,
            "date": "2026-11-28",
            "proposed_row_id": "new-card",
            "manual": true
        }),
    )
    .await;
    let draft = add_row(
        &app,
        json!({
            "row_id": "proposed-transfer",
            "kind": "transfer",
            "name": "Card to new savings",
            "amount_minor": 5000,
            "date": "2026-11-28",
            "proposed_row_id": "new-card",
            "to_proposed_row_id": "new-savings",
            "manual": true
        }),
    )
    .await;
    assert!(draft["rows"]
        .as_array()
        .unwrap()
        .iter()
        .all(|row| row["status"] == "ready"));
    let (status, receipt) = send_json(
        &app,
        "POST",
        "/api/draft/save",
        json!({ "revision": draft["revision"] }),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{receipt}");
    assert_eq!(receipt["entry_ids"].as_array().unwrap().len(), 1);
    assert_eq!(receipt["transfer_ids"].as_array().unwrap().len(), 1);
    let state = state(&app).await;
    let card = state["accounts"]
        .as_array()
        .unwrap()
        .iter()
        .find(|account| account["name"] == "Batch card")
        .unwrap();
    assert_eq!(card["opening_balance_minor"], 525000);
    assert_eq!(card["balance_minor"], 500000);
    assert_eq!(card["opening_date"], Value::Null);
    assert_eq!(card["credit_limit_minor"], 1000000);
    assert_eq!(card["cutoff_day"], 18);
    assert_eq!(card["due_day"], 2);
    let savings = state["accounts"]
        .as_array()
        .unwrap()
        .iter()
        .find(|account| account["name"] == "Batch savings")
        .unwrap();
    assert_eq!(savings["balance_minor"], 105000);
    assert_eq!(savings["opening_date"], "2026-11-01");
}
