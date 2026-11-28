use super::*;
use chrono::Utc;

/// Legacy accounts predate membership and are unowned until assignment.
async fn legacy_account(pool: &SqlitePool, name: &str, opening_balance_minor: i64) -> i64 {
    sqlx::query_scalar::<_, i64>(
        "INSERT INTO accounts
            (name, currency, opening_balance_minor, created_at, account_type, note,
             opening_date, hide_from_selection, hide_from_reports, owner_member_id)
         VALUES (?, 'INR', ?, ?, 'unclassified', '', NULL, 0, 0, NULL)
         RETURNING id",
    )
    .bind(name)
    .bind(opening_balance_minor)
    .bind(Utc::now().to_rfc3339())
    .fetch_one(pool)
    .await
    .unwrap()
}

#[tokio::test]
async fn assignment_requires_designated_member_and_is_atomic() {
    let (app, pool, _directory) = setup_household().await;

    let (status, _) = send_json_as(
        &app,
        2,
        "POST",
        "/api/household/assignments/confirm",
        json!({ "assignments": [] }),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::CONFLICT,
        "ordinary member cannot assign"
    );

    let account_id = legacy_account(&pool, "Checking", 500000).await;
    let cash_id = legacy_account(&pool, "Cash", 10000).await;

    let (status, body) = send_json_as(
        &app,
        1,
        "POST",
        "/api/household/assignments/propose",
        json!({
            "proposals": [
                { "account_id": account_id, "owner_member_id": 1 },
                { "account_id": cash_id, "owner_member_id": 2 }
            ]
        }),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let proposed = body["accounts"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["account_id"] == account_id)
        .unwrap()
        .clone();
    assert_eq!(proposed["proposed_owner_member_id"], 1);
    assert!(proposed["confirmed_owner_member_id"].is_null());

    let (status, body) = send_json_as(
        &app,
        1,
        "POST",
        "/api/household/assignments/confirm",
        json!({
            "assignments": [
                { "account_id": account_id, "owner_member_id": 1 },
                { "account_id": cash_id, "owner_member_id": 2 }
            ]
        }),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");

    // A confirmed owner is fixed: a later confirmation fails atomically.
    let (status, _) = send_json_as(
        &app,
        1,
        "POST",
        "/api/household/assignments/confirm",
        json!({
            "assignments": [
                { "account_id": account_id, "owner_member_id": 2 },
                { "account_id": cash_id, "owner_member_id": 1 }
            ]
        }),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT);

    let (status, mine) = get_as(&app, 1, "/api/household/accounts").await;
    assert_eq!(status, StatusCode::OK, "{mine}");
    assert_eq!(mine["accounts"].as_array().unwrap().len(), 1);
    assert_eq!(mine["read_only"], false);

    let (status, other) = get_as(&app, 1, "/api/household/accounts?member_id=2").await;
    assert_eq!(status, StatusCode::OK, "{other}");
    assert_eq!(other["accounts"].as_array().unwrap().len(), 1);
    assert_eq!(other["read_only"], true);
    assert_eq!(other["accounts"][0]["can_write"], false);
}

#[tokio::test]
async fn writes_are_owner_scoped_and_reads_are_household_scoped() {
    let (app, pool, _directory) = setup_household().await;
    let account_id = legacy_account(&pool, "Checking", 500000).await;

    // Unassigned accounts are read-only in household mode.
    let (status, _) = send_json_as(
        &app,
        1,
        "POST",
        "/api/transactions",
        json!({
            "kind": "expense",
            "account_id": account_id,
            "amount_minor": 100,
            "name": "Blocked"
        }),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT);

    let (status, _) = send_json_as(
        &app,
        1,
        "POST",
        "/api/household/assignments/confirm",
        json!({
            "assignments": [{ "account_id": account_id, "owner_member_id": 1 }]
        }),
    )
    .await;
    assert_eq!(status, StatusCode::OK);

    let (status, body) = send_json_as(
        &app,
        1,
        "POST",
        "/api/transactions",
        json!({
            "kind": "expense",
            "account_id": account_id,
            "amount_minor": 100,
            "name": "Lunch"
        }),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    let entry_id = body["id"].as_i64().unwrap();

    // The other member can read saved activity but cannot write.
    let (status, ledger) = get_as(&app, 2, "/api/ledger").await;
    assert_eq!(status, StatusCode::OK, "{ledger}");
    assert_eq!(ledger["total_count"], 1);
    let (status, _) = send_json_as(
        &app,
        2,
        "PUT",
        &format!("/api/transactions/{entry_id}"),
        json!({
            "kind": "expense",
            "account_id": account_id,
            "amount_minor": 200,
            "name": "Changed"
        }),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT);
    let (status, _) = send_json_as(
        &app,
        2,
        "DELETE",
        &format!("/api/transactions/{entry_id}"),
        json!({}),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT);

    // Household mode rejects requests without a verified identity.
    let request = Request::builder()
        .method("GET")
        .uri("/api/state")
        .body(Body::empty())
        .unwrap();
    let response = app.clone().oneshot(request).await.unwrap();
    assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
}

async fn members_with_token(app: &Router, token: Option<&str>) -> (StatusCode, Value) {
    let mut request = Request::builder()
        .method("GET")
        .uri("/api/household/members");
    if let Some(token) = token {
        request = request.header("x-paisa-member-token", token);
    }
    let response = app
        .clone()
        .oneshot(request.body(Body::empty()).unwrap())
        .await
        .unwrap();
    let status = response.status();
    let bytes = axum::body::to_bytes(response.into_body(), usize::MAX)
        .await
        .unwrap();
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}

#[tokio::test]
async fn runtime_health_and_token_only_discovery_do_not_require_a_member_id() {
    let (app, _pool, _directory) = setup_household().await;
    let (status, health) = send_json(&app, "GET", "/api/health", json!({})).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(health["household_enabled"], true);

    let (status, _) = members_with_token(&app, None).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    let (status, _) = members_with_token(&app, Some("wrong-token")).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    let (status, members) = members_with_token(&app, Some("test-token")).await;
    assert_eq!(status, StatusCode::OK, "{members}");
    assert_eq!(members.as_array().unwrap().len(), 2);
    assert_eq!(members[0]["name"], "Member A");
    assert_eq!(members[1]["name"], "Member B");

    let (single_app, _pool, _directory) = setup().await;
    let (status, health) = send_json(&single_app, "GET", "/api/health", json!({})).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(health["household_enabled"], false);
    let (status, members) = members_with_token(&single_app, None).await;
    assert_eq!(status, StatusCode::OK, "{members}");
    assert_eq!(members.as_array().unwrap().len(), 2);
}

#[tokio::test]
async fn state_exposes_member_permissions_and_pending_counts_for_each_viewer() {
    let (app, _pool, _directory) = setup_household().await;
    let (_, first) = send_json_as(
        &app,
        1,
        "POST",
        "/api/accounts",
        json!({ "name": "A primary", "opening_balance_minor": 500000 }),
    )
    .await;
    let first_id = first["id"].as_i64().unwrap();
    let (_, second) = send_json_as(
        &app,
        1,
        "POST",
        "/api/accounts",
        json!({ "name": "A savings", "opening_balance_minor": 100000 }),
    )
    .await;
    let second_id = second["id"].as_i64().unwrap();
    let (_, other) = send_json_as(
        &app,
        2,
        "POST",
        "/api/accounts",
        json!({ "name": "B wallet", "opening_balance_minor": 200000 }),
    )
    .await;
    let other_id = other["id"].as_i64().unwrap();
    let legacy_id = legacy_account(&_pool, "Legacy unassigned", 30000).await;

    let (status, _) = send_json_as(
        &app,
        1,
        "POST",
        "/api/transactions",
        json!({
            "kind": "expense",
            "account_id": first_id,
            "amount_minor": 1000,
            "name": "A expense"
        }),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    let (status, _) = send_json_as(
        &app,
        1,
        "POST",
        "/api/transfers",
        json!({
            "from_account_id": first_id,
            "to_account_id": second_id,
            "amount_minor": 2000,
            "name": "A same-owner transfer"
        }),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);

    let (_, draft) = get_as(&app, 1, "/api/draft").await;
    let revision = draft["revision"].as_i64().unwrap();
    let (status, row) = send_json_as(
        &app,
        1,
        "POST",
        "/api/draft/rows",
        json!({
            "row_id": "cross-member",
            "kind": "transfer",
            "name": "Cross-member transfer",
            "amount_minor": 3000,
            "date": "2026-11-28",
            "account_id": first_id,
            "to_account_id": other_id,
            "manual": true
        }),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{row}");
    let (status, receipt) = send_json_as(
        &app,
        1,
        "POST",
        "/api/draft/save",
        json!({ "revision": revision + 1 }),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{receipt}");
    let request_id = receipt["pending_request_ids"][0].as_i64().unwrap();

    let (status, before) = get_as(&app, 2, "/api/state").await;
    assert_eq!(status, StatusCode::OK, "{before}");
    assert_eq!(before["current_member"]["id"], 2);
    assert_eq!(before["current_member"]["name"], "Member B");
    assert_eq!(before["current_member"]["is_designated"], false);
    assert_eq!(before["household_enabled"], true);
    assert_eq!(before["pending_incoming_requests"], 1);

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

    for (viewer, own_ids) in [(1, vec![first_id, second_id]), (2, vec![other_id])] {
        let (status, state) = get_as(&app, viewer, "/api/state").await;
        assert_eq!(status, StatusCode::OK, "{state}");
        assert_eq!(state["current_member"]["id"], viewer);
        assert_eq!(state["pending_incoming_requests"], 0);
        for account in state["accounts"].as_array().unwrap() {
            let id = account["id"].as_i64().unwrap();
            assert_eq!(
                account["owner_member_id"].as_i64(),
                if id == legacy_id {
                    None
                } else if own_ids.contains(&id) {
                    Some(viewer)
                } else {
                    Some(if viewer == 1 { 2 } else { 1 })
                }
            );
            assert_eq!(account["can_write"], own_ids.contains(&id));
        }
        let cross = state["entries"]
            .as_array()
            .unwrap()
            .iter()
            .find(|entry| entry["name"] == "Cross-member transfer")
            .unwrap();
        assert_eq!(cross["is_cross_member"], true);
        assert_eq!(cross["can_write"], false);
        let same_owner = state["entries"]
            .as_array()
            .unwrap()
            .iter()
            .find(|entry| entry["name"] == "A same-owner transfer")
            .unwrap();
        assert_eq!(same_owner["is_cross_member"], false);
        assert_eq!(same_owner["can_write"], viewer == 1);
    }

    let (status, ledger) = get_as(&app, 1, "/api/ledger").await;
    assert_eq!(status, StatusCode::OK, "{ledger}");
    assert!(ledger["entries"]
        .as_array()
        .unwrap()
        .iter()
        .all(|entry| entry.get("can_write").is_some() && entry.get("is_cross_member").is_some()));
    let (status, history) = get_as(&app, 1, &format!("/api/accounts/{first_id}/history")).await;
    assert_eq!(status, StatusCode::OK, "{history}");
    let history_cross = history["entries"]
        .as_array()
        .unwrap()
        .iter()
        .find(|entry| entry["name"] == "Cross-member transfer")
        .unwrap();
    assert_eq!(history_cross["is_cross_member"], true);
    assert_eq!(history_cross["can_write"], false);
    let (status, detail) = get_as(&app, 1, &format!("/api/transfers/{transfer_id}")).await;
    assert_eq!(status, StatusCode::OK, "{detail}");
    assert_eq!(detail["is_cross_member"], true);
    assert_eq!(detail["can_write"], false);
}

#[tokio::test]
async fn every_catalog_budget_filter_report_and_assignment_route_requires_a_member() {
    let (app, pool, _directory) = setup_household().await;
    let account_id = legacy_account(&pool, "Guard account", 100000).await;
    let (status, state) = get_as(&app, 1, "/api/state").await;
    assert_eq!(status, StatusCode::OK, "{state}");
    let category_id = state["categories"]
        .as_array()
        .unwrap()
        .iter()
        .find(|category| category["kind"] == "expense" && category["name"] == "Dining Out")
        .unwrap()["id"]
        .as_i64()
        .unwrap();
    let routes = [
        ("GET", "/api/categories".to_string(), json!({})),
        ("POST", "/api/categories".to_string(), json!({})),
        ("PUT", format!("/api/categories/{category_id}"), json!({})),
        (
            "DELETE",
            format!("/api/categories/{category_id}"),
            json!({}),
        ),
        (
            "GET",
            "/api/category-budgets?month=2026-11".to_string(),
            json!({}),
        ),
        (
            "PUT",
            format!("/api/category-budgets/{category_id}?month=2026-11"),
            json!({ "amount_minor": 100 }),
        ),
        (
            "DELETE",
            format!("/api/category-budgets/{category_id}?month=2026-11"),
            json!({}),
        ),
        (
            "PUT",
            "/api/overall-budget?month=2026-11".to_string(),
            json!({ "amount_minor": 100 }),
        ),
        (
            "DELETE",
            "/api/overall-budget?month=2026-11".to_string(),
            json!({}),
        ),
        ("GET", "/api/labels".to_string(), json!({})),
        ("POST", "/api/labels".to_string(), json!({})),
        ("PUT", "/api/labels/1".to_string(), json!({})),
        ("GET", "/api/filters".to_string(), json!({})),
        ("POST", "/api/filters".to_string(), json!({})),
        ("PUT", "/api/filters/1".to_string(), json!({})),
        ("DELETE", "/api/filters/1".to_string(), json!({})),
        (
            "GET",
            "/api/reports/net-earnings?month=2026-11".to_string(),
            json!({}),
        ),
        (
            "GET",
            "/api/reports/items-summary?month=2026-11".to_string(),
            json!({}),
        ),
        (
            "GET",
            "/api/reports/labels?month=2026-11".to_string(),
            json!({}),
        ),
        (
            "GET",
            "/api/reports/daily-summary?anchor_date=2026-11-28".to_string(),
            json!({}),
        ),
        (
            "GET",
            "/api/reports/balance-sheet?month=2026-11".to_string(),
            json!({}),
        ),
        (
            "GET",
            "/api/reports/cash-flow-trend?month=2026-11&months=6".to_string(),
            json!({}),
        ),
        (
            "GET",
            format!("/api/reports/credit-card?account_id={account_id}&anchor_date=2026-11-28"),
            json!({}),
        ),
        (
            "POST",
            "/api/household/assignments/propose".to_string(),
            json!({ "proposals": [] }),
        ),
        (
            "POST",
            "/api/household/assignments/confirm".to_string(),
            json!({ "assignments": [] }),
        ),
    ];
    for (method, path, body) in routes {
        let (status, response) = send_json(&app, method, &path, body.clone()).await;
        assert_eq!(
            status,
            StatusCode::UNAUTHORIZED,
            "{method} {path}: {response}"
        );
        let (status, response) = send_json_as(&app, 999, method, &path, body).await;
        assert_eq!(
            status,
            StatusCode::UNAUTHORIZED,
            "unknown member {method} {path}: {response}"
        );
    }

    for path in [
        "/api/categories",
        "/api/category-budgets?month=2026-11",
        "/api/labels",
        "/api/filters",
        "/api/reports/net-earnings?month=2026-11",
        "/api/reports/items-summary?month=2026-11",
        "/api/reports/labels?month=2026-11",
        "/api/reports/daily-summary?anchor_date=2026-11-28",
        "/api/reports/balance-sheet?month=2026-11",
        "/api/reports/cash-flow-trend?month=2026-11&months=6",
    ] {
        let (status, body) = get_as(&app, 1, path).await;
        assert_eq!(status, StatusCode::OK, "{path}: {body}");
    }
}

#[tokio::test]
async fn assignment_proposals_validate_existence_ownership_and_viewer() {
    let (app, pool, _directory) = setup_household().await;
    let account_id = legacy_account(&pool, "Proposal account", 100000).await;

    let (status, body) = send_json_as(
        &app,
        1,
        "POST",
        "/api/household/assignments/propose",
        json!({ "proposals": [{ "account_id": account_id, "owner_member_id": 2 }] }),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let (status, _) = send_json_as(
        &app,
        1,
        "POST",
        "/api/household/assignments/confirm",
        json!({ "assignments": [{ "account_id": account_id, "owner_member_id": 2 }] }),
    )
    .await;
    assert_eq!(status, StatusCode::OK);

    let (status, _) = send_json_as(
        &app,
        1,
        "POST",
        "/api/household/assignments/propose",
        json!({ "proposals": [{ "account_id": account_id, "owner_member_id": 1 }] }),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT);
    let (status, _) = send_json_as(
        &app,
        1,
        "POST",
        "/api/household/assignments/propose",
        json!({ "proposals": [{ "account_id": 999999, "owner_member_id": 1 }] }),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    let unassigned = legacy_account(&pool, "Still unassigned", 10000).await;
    let (status, _) = send_json_as(
        &app,
        1,
        "POST",
        "/api/household/assignments/propose",
        json!({ "proposals": [{ "account_id": unassigned, "owner_member_id": 999 }] }),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn single_member_default_identity_comes_from_the_server() {
    let (_app, pool, _directory) = setup().await;
    let app = build_router_with(
        pool,
        IdentityConfig {
            household_enabled: false,
            shared_token: None,
            default_member_id: 2,
        },
        AssistantClient::default(),
    );
    let (status, created) = send_json(
        &app,
        "POST",
        "/api/accounts",
        json!({ "name": "Default B account", "opening_balance_minor": 1000 }),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{created}");
    let (status, state) = send_json(&app, "GET", "/api/state", json!({})).await;
    assert_eq!(status, StatusCode::OK, "{state}");
    assert_eq!(state["current_member"]["id"], 2);
    assert_eq!(state["current_member"]["name"], "Member B");
    assert_eq!(state["household_enabled"], false);
    assert_eq!(state["accounts"][0]["owner_member_id"], 2);
    assert_eq!(state["accounts"][0]["can_write"], true);
    let (status, draft) = send_json(&app, "GET", "/api/draft", json!({})).await;
    assert_eq!(status, StatusCode::OK, "{draft}");
    assert_eq!(draft["member_id"], 2);
}
