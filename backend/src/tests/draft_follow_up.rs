use super::*;
use crate::assistant::AssistantClient;
use crate::store::Store;

async fn setup_stub() -> (Router, SqlitePool, TempDir) {
    let directory = tempfile::tempdir().unwrap();
    let database_path = directory.path().join("test.db");
    let url = format!("sqlite://{}?mode=rwc", database_path.display());
    let options = SqliteConnectOptions::from_str(&url)
        .unwrap()
        .create_if_missing(true)
        .foreign_keys(true);
    let pool = SqlitePoolOptions::new()
        .max_connections(3)
        .connect_with(options)
        .await
        .unwrap();
    sqlx::migrate!("./migrations").run(&pool).await.unwrap();
    (
        build_router_with(
            pool.clone(),
            IdentityConfig::default(),
            AssistantClient::stub(),
        ),
        pool,
        directory,
    )
}

async fn prompt(app: &Router, submission_id: &str, text: &str) -> Value {
    let (status, response) = send_json(
        app,
        "POST",
        "/api/draft/prompt",
        json!({
            "text": text,
            "client_prompt_id": submission_id,
            "local_date": "2026-11-29"
        }),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{response}");
    response
}

async fn seed_row(
    app: &Router,
    row_id: &str,
    name: &str,
    amount_minor: i64,
    account_id: Option<i64>,
) {
    let (status, response) = send_json(
        app,
        "POST",
        "/api/draft/rows",
        json!({
            "row_id": row_id,
            "ordinal": 0,
            "kind": "expense",
            "name": name,
            "amount_minor": amount_minor,
            "date": "2026-11-29",
            "account_id": account_id,
            "manual": true
        }),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{response}");
}

fn rows(response: &Value) -> &Vec<Value> {
    response["draft"]["rows"].as_array().unwrap()
}

fn row<'a>(response: &'a Value, row_id: &str) -> &'a Value {
    rows(response)
        .iter()
        .find(|row| row["row_id"] == row_id)
        .unwrap()
}

#[tokio::test]
async fn exact_first_use_progression_keeps_one_stable_row_and_posts_only_on_save() {
    let (app, _pool, _directory) = setup_stub().await;
    let account = create_account(&app, "HDFC", 500000).await;

    let prepared = prompt(&app, "first-use-1", "I spent ₹250.").await;
    assert_eq!(rows(&prepared).len(), 1);
    let row_id = rows(&prepared)[0]["row_id"].as_str().unwrap();
    assert_eq!(rows(&prepared)[0]["amount_minor"], 25000);
    assert_eq!(rows(&prepared)[0]["account_id"], Value::Null);
    assert_eq!(prepared["question"]["kind"], "required_field");
    assert_eq!(prepared["question"]["field"], "account");
    assert_eq!(prepared["question"]["row_id"], row_id);
    assert_eq!(
        prepared["question"]["text"],
        "Which account did you pay from?"
    );
    assert_eq!(prepared["question"]["context"], "I spent · ₹250.00");
    assert_eq!(state(&app).await["totals"]["expense_minor"], 0);

    let (status, reloaded) = send_json(&app, "GET", "/api/draft", json!({})).await;
    assert_eq!(status, StatusCode::OK, "{reloaded}");
    assert_eq!(reloaded["question"]["row_id"], row_id);
    assert_eq!(reloaded["question"]["field"], "account");

    let assigned = prompt(&app, "first-use-2", "HDFC").await;
    assert_eq!(rows(&assigned).len(), 1);
    assert_eq!(row(&assigned, row_id)["amount_minor"], 25000);
    assert_eq!(row(&assigned, row_id)["account_id"], account);
    assert!(assigned["question"].is_null());
    assert_eq!(state(&app).await["totals"]["expense_minor"], 0);

    let corrected = prompt(&app, "first-use-3", "Actually, make that ₹200.").await;
    assert_eq!(rows(&corrected).len(), 1);
    assert_eq!(row(&corrected, row_id)["amount_minor"], 20000);
    assert_eq!(row(&corrected, row_id)["account_id"], account);
    assert_eq!(row(&corrected, row_id)["name"], "I spent");
    assert_eq!(state(&app).await["totals"]["expense_minor"], 0);

    let revision = corrected["draft"]["revision"].as_i64().unwrap();
    let (status, receipt) = send_json(
        &app,
        "POST",
        "/api/draft/save",
        json!({ "revision": revision }),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{receipt}");
    assert_eq!(receipt["entry_ids"].as_array().unwrap().len(), 1);
    assert_eq!(state(&app).await["totals"]["expense_minor"], 20000);
    let (status, ledger) = send_json(&app, "GET", "/api/ledger", json!({})).await;
    assert_eq!(status, StatusCode::OK, "{ledger}");
    assert_eq!(ledger["total_count"], 1);
    assert_eq!(ledger["entries"][0]["amount_minor"], 20000);
}

#[tokio::test]
async fn equivalent_answers_and_corrections_use_the_same_edit_contract() {
    let (app, _pool, _directory) = setup_stub().await;
    let account = create_account(&app, "Primary Cash", 100000).await;
    let prepared = prompt(&app, "equivalent-1", "I spent ₹250.").await;
    let row_id = rows(&prepared)[0]["row_id"].as_str().unwrap().to_string();

    let assigned = prompt(&app, "equivalent-2", "paid from Cash").await;
    assert_eq!(row(&assigned, &row_id)["account_id"], account);
    assert_eq!(row(&assigned, &row_id)["amount_minor"], 25000);

    let corrected = prompt(&app, "equivalent-3", "make it Rs 200").await;
    assert_eq!(rows(&corrected).len(), 1);
    assert_eq!(row(&corrected, &row_id)["amount_minor"], 20000);
    assert_eq!(row(&corrected, &row_id)["account_id"], account);

    let corrected_again = prompt(&app, "equivalent-4", "change 200 to 150").await;
    assert_eq!(rows(&corrected_again).len(), 1);
    assert_eq!(row(&corrected_again, &row_id)["amount_minor"], 15000);
    assert_eq!(row(&corrected_again, &row_id)["account_id"], account);
}

#[tokio::test]
async fn invalid_explicit_targets_never_fall_back_to_the_only_row() {
    let (app, _pool, _directory) = setup_stub().await;
    let account = create_account(&app, "Checking", 100000).await;
    seed_row(&app, "only-row", "Lunch", 25000, Some(account)).await;

    let (status, stale) = send_json(
        &app,
        "POST",
        "/api/draft/prompt",
        json!({
            "text": "Actually, make that ₹200.",
            "client_prompt_id": "stale-only-target",
            "target_row_id": "missing-row",
            "local_date": "2026-11-29"
        }),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{stale}");
    assert_eq!(row(&stale, "only-row")["amount_minor"], 25000);
    assert_eq!(stale["question"]["kind"], "target");

    let (status, _) = send_json(&app, "POST", "/api/draft/discard", json!({})).await;
    assert_eq!(status, StatusCode::OK);
    seed_row(&app, "only-row", "Lunch", 25000, Some(account)).await;

    let out_of_range = prompt(&app, "ordinal-only-target", "make the second one ₹200").await;
    assert_eq!(row(&out_of_range, "only-row")["amount_minor"], 25000);
    assert_eq!(out_of_range["question"]["kind"], "target");
    assert_eq!(
        out_of_range["question"]["pending_text"],
        "make the second one ₹200"
    );

    let chosen = prompt(&app, "ordinal-only-choice", "first").await;
    assert_eq!(row(&chosen, "only-row")["amount_minor"], 20000);
    assert_eq!(row(&chosen, "only-row")["account_id"], account);
    assert!(chosen["question"].is_null());
}

#[tokio::test]
async fn ambiguous_correction_waits_for_a_safe_target_and_preserves_other_rows() {
    let (app, _pool, _directory) = setup_stub().await;
    let account = create_account(&app, "Checking", 100000).await;
    let hdfc = create_account(&app, "HDFC", 100000).await;
    seed_row(&app, "manual-lunch", "Lunch", 25000, Some(account)).await;
    seed_row(&app, "manual-coffee", "Coffee", 8000, Some(hdfc)).await;

    let ambiguous = prompt(&app, "ambiguous-1", "Actually, make that ₹200.").await;
    assert_eq!(rows(&ambiguous).len(), 2);
    assert_eq!(row(&ambiguous, "manual-lunch")["amount_minor"], 25000);
    assert_eq!(row(&ambiguous, "manual-coffee")["amount_minor"], 8000);
    assert_eq!(ambiguous["question"]["kind"], "target");
    assert_eq!(ambiguous["question"]["field"], "amount");
    assert_eq!(
        ambiguous["question"]["pending_text"],
        "Actually, make that ₹200."
    );
    let targets = ambiguous["question"]["targets"].as_array().unwrap();
    assert_eq!(targets.len(), 2);
    assert!(targets
        .iter()
        .any(|target| target["row_id"] == "manual-lunch"));
    assert!(targets
        .iter()
        .any(|target| target["row_id"] == "manual-coffee"));
    assert_eq!(state(&app).await["totals"]["expense_minor"], 0);

    let (status, reloaded) = send_json(&app, "GET", "/api/draft", json!({})).await;
    assert_eq!(status, StatusCode::OK, "{reloaded}");
    assert_eq!(
        reloaded["question"]["pending_text"],
        "Actually, make that ₹200."
    );

    let (status, invalid_target) = send_json(
        &app,
        "POST",
        "/api/draft/prompt",
        json!({
            "text": "the lunch one",
            "client_prompt_id": "ambiguous-invalid-target",
            "target_row_id": "missing-row",
            "question_submission_id": "ambiguous-1"
        }),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{invalid_target}");
    assert_eq!(row(&invalid_target, "manual-lunch")["amount_minor"], 25000);
    assert_eq!(row(&invalid_target, "manual-coffee")["amount_minor"], 8000);
    assert_eq!(invalid_target["question"]["kind"], "target");

    let (status, chosen) = send_json(
        &app,
        "POST",
        "/api/draft/prompt",
        json!({
            "text": "the lunch one",
            "client_prompt_id": "ambiguous-2",
            "target_row_id": "manual-lunch",
            "question_submission_id": "ambiguous-invalid-target"
        }),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{chosen}");
    assert_eq!(row(&chosen, "manual-lunch")["amount_minor"], 20000);
    assert_eq!(row(&chosen, "manual-coffee")["amount_minor"], 8000);
    assert_eq!(row(&chosen, "manual-lunch")["account_id"], account);
    assert_eq!(row(&chosen, "manual-lunch")["manual"], true);
    assert!(chosen["question"].is_null());

    let targeted = prompt(&app, "ambiguous-3", "make the HDFC one Rs 60").await;
    assert_eq!(row(&targeted, "manual-lunch")["amount_minor"], 20000);
    assert_eq!(row(&targeted, "manual-coffee")["amount_minor"], 6000);
    assert_eq!(row(&targeted, "manual-coffee")["account_id"], hdfc);
    assert_eq!(state(&app).await["totals"]["expense_minor"], 0);
}

#[tokio::test]
async fn active_question_blocks_save_until_answered_or_manually_resolved() {
    let (app, _pool, _directory) = setup_stub().await;
    let account = create_account(&app, "Checking", 100000).await;
    seed_row(&app, "guard-lunch", "Lunch", 25000, Some(account)).await;
    seed_row(&app, "guard-coffee", "Coffee", 8000, Some(account)).await;
    let ambiguous = prompt(&app, "guard-question", "Actually, make that ₹200.").await;
    assert_eq!(ambiguous["question"]["kind"], "target");
    let revision = ambiguous["draft"]["revision"].as_i64().unwrap();

    let (status, blocked) = send_json(
        &app,
        "POST",
        "/api/draft/save",
        json!({ "revision": revision }),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{blocked}");
    assert!(blocked["error"]
        .as_str()
        .unwrap()
        .contains("unresolved question"));
    assert_eq!(state(&app).await["totals"]["expense_minor"], 0);

    let (status, manual) = send_json(
        &app,
        "PUT",
        "/api/draft/rows/guard-lunch",
        json!({
            "row_id": "guard-lunch",
            "kind": "expense",
            "name": "Lunch",
            "amount_minor": 25000,
            "date": "2026-11-29",
            "account_id": account,
            "note": "manual recovery",
            "manual": true
        }),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{manual}");
    assert!(manual["question"].is_null());

    let (status, receipt) = send_json(
        &app,
        "POST",
        "/api/draft/save",
        json!({ "revision": manual["revision"] }),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{receipt}");
    assert_eq!(receipt["entry_ids"].as_array().unwrap().len(), 2);
    assert_eq!(state(&app).await["totals"]["expense_minor"], 33000);
}

#[tokio::test]
async fn account_answers_with_multiple_items_ask_before_changing_any_row() {
    let (app, _pool, _directory) = setup_stub().await;
    let account = create_account(&app, "HDFC", 100000).await;
    seed_row(&app, "lunch", "Lunch", 25000, None).await;
    seed_row(&app, "coffee", "Coffee", 8000, None).await;

    let ambiguous = prompt(&app, "account-target-1", "HDFC").await;
    assert_eq!(row(&ambiguous, "lunch")["account_id"], Value::Null);
    assert_eq!(row(&ambiguous, "coffee")["account_id"], Value::Null);
    assert_eq!(ambiguous["question"]["kind"], "target");
    assert_eq!(ambiguous["question"]["field"], "account");
    assert_eq!(ambiguous["question"]["pending_text"], "HDFC");

    let chosen = prompt(&app, "account-target-2", "the lunch one").await;
    assert_eq!(row(&chosen, "lunch")["account_id"], account);
    assert_eq!(row(&chosen, "coffee")["account_id"], Value::Null);
    assert_eq!(chosen["question"]["kind"], "required_field");
    assert_eq!(chosen["question"]["row_id"], "coffee");

    let completed = prompt(&app, "account-target-3", "Coffee was from HDFC").await;
    assert_eq!(row(&completed, "lunch")["account_id"], account);
    assert_eq!(row(&completed, "coffee")["account_id"], account);
    assert!(completed["question"].is_null());
    assert_eq!(state(&app).await["totals"]["expense_minor"], 0);
}

#[tokio::test]
async fn retained_retries_neither_duplicate_rows_nor_overwrite_concurrent_edits() {
    let (app, pool, _directory) = setup_stub().await;
    let account = create_account(&app, "HDFC", 100000).await;
    let prepared = prompt(&app, "retry-1", "I spent ₹250.").await;
    let row_id = rows(&prepared)[0]["row_id"].as_str().unwrap().to_string();
    prompt(&app, "retry-2", "HDFC").await;

    // Simulate a lost response after the member prompt was durable but before
    // any proposal was applied.
    Store::new(pool)
        .append_member_prompt(
            1,
            "retry-3",
            "Actually, make that ₹200.",
            Some("2026-11-29"),
            false,
        )
        .await
        .unwrap();
    let (status, _) = send_json(
        &app,
        "PUT",
        &format!("/api/draft/rows/{row_id}"),
        json!({
            "row_id": row_id,
            "kind": "expense",
            "name": "I spent",
            "amount_minor": 25000,
            "date": "2026-11-29",
            "account_id": account,
            "note": "concurrent note",
            "manual": true
        }),
    )
    .await;
    assert_eq!(status, StatusCode::OK);

    let recovered = prompt(&app, "retry-3", "Actually, make that ₹200.").await;
    assert_eq!(rows(&recovered).len(), 1);
    assert_eq!(row(&recovered, &row_id)["amount_minor"], 20000);
    assert_eq!(row(&recovered, &row_id)["note"], "concurrent note");
    assert_eq!(row(&recovered, &row_id)["manual"], true);

    let (status, _) = send_json(
        &app,
        "PUT",
        &format!("/api/draft/rows/{row_id}"),
        json!({
            "row_id": row_id,
            "kind": "expense",
            "name": "I spent",
            "amount_minor": 30000,
            "date": "2026-11-29",
            "account_id": account,
            "note": "after response",
            "manual": true
        }),
    )
    .await;
    assert_eq!(status, StatusCode::OK);

    let retried = prompt(&app, "retry-3", "Actually, make that ₹200.").await;
    assert_eq!(rows(&retried).len(), 1);
    assert_eq!(row(&retried, &row_id)["amount_minor"], 30000);
    assert_eq!(row(&retried, &row_id)["note"], "after response");
    let member_prompts = retried["draft"]["prompts"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|prompt| prompt["submission_id"] == "retry-3" && prompt["role"] == "member")
        .count();
    assert_eq!(member_prompts, 1);
    assert_eq!(state(&app).await["totals"]["expense_minor"], 0);
}

#[tokio::test]
async fn disabled_assistant_still_resolves_safe_follow_ups() {
    let (app, _pool, _directory) = setup().await;
    let account = create_account(&app, "Cash", 100000).await;
    seed_row(&app, "manual-1", "Tea", 2500, None).await;

    let assigned = prompt(&app, "disabled-1", "Cash").await;
    assert_eq!(row(&assigned, "manual-1")["account_id"], account);
    let corrected = prompt(&app, "disabled-2", "Actually, make that Rs 20").await;
    assert_eq!(row(&corrected, "manual-1")["amount_minor"], 2000);
    assert_eq!(row(&corrected, "manual-1")["account_id"], account);
}

#[tokio::test]
async fn household_account_eligibility_and_questions_remain_member_scoped() {
    let (app, _pool, _directory) = setup_household().await;
    let (status, own) = send_json_as(
        &app,
        1,
        "POST",
        "/api/accounts",
        json!({ "name": "Member One Cash", "currency": "INR", "opening_balance_minor": 100000 }),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{own}");
    let (status, other) = send_json_as(
        &app,
        2,
        "POST",
        "/api/accounts",
        json!({ "name": "Member Two Cash", "currency": "INR", "opening_balance_minor": 100000 }),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{other}");
    let (status, _) = send_json_as(
        &app,
        1,
        "POST",
        "/api/draft/rows",
        json!({
            "row_id": "member-one-row",
            "kind": "expense",
            "name": "Lunch",
            "amount_minor": 25000,
            "date": "2026-11-29",
            "manual": true
        }),
    )
    .await;
    assert_eq!(status, StatusCode::OK);

    let (status, rejected) = send_json_as(
        &app,
        1,
        "POST",
        "/api/draft/prompt",
        json!({
            "text": "Member Two Cash",
            "client_prompt_id": "household-other-account",
            "local_date": "2026-11-29"
        }),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{rejected}");
    assert_eq!(rejected["draft"]["rows"][0]["account_id"], Value::Null);
    assert_eq!(rejected["question"]["field"], "account");

    let (status, other_draft) = get_as(&app, 2, "/api/draft").await;
    assert_eq!(status, StatusCode::OK, "{other_draft}");
    assert_eq!(other_draft["rows"].as_array().unwrap().len(), 0);
    assert!(other_draft["question"].is_null());

    let (status, assigned) = send_json_as(
        &app,
        1,
        "POST",
        "/api/draft/prompt",
        json!({
            "text": "Member One Cash",
            "client_prompt_id": "household-own-account",
            "local_date": "2026-11-29"
        }),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{assigned}");
    assert_eq!(assigned["draft"]["rows"][0]["account_id"], own["id"]);
}
