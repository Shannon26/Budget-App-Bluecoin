use super::*;

async fn owned_account(app: &Router, member: i64, name: &str, opening: i64) -> i64 {
    let (status, body) = send_json_as(
        app,
        member,
        "POST",
        "/api/accounts",
        json!({ "name": name, "opening_balance_minor": opening }),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    body["id"].as_i64().unwrap()
}

async fn entry(app: &Router, member: i64, account: i64, kind: &str, amount: i64, name: &str) {
    let date = chrono::Utc::now().format("%Y-%m-%d").to_string();
    let (status, body) = send_json_as(
        app,
        member,
        "POST",
        "/api/transactions",
        json!({
            "kind": kind,
            "account_id": account,
            "amount_minor": amount,
            "name": name,
            "occurred_at": format!("{date}T12:00:00")
        }),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
}

#[tokio::test]
async fn state_ledger_and_reports_scope_values_to_the_selected_member() {
    let (app, _pool, _directory) = setup_household().await;
    let a = owned_account(&app, 1, "Scope A", 100000).await;
    let a2 = owned_account(&app, 1, "Scope A savings", 100000).await;
    let b = owned_account(&app, 2, "Scope B", 100000).await;
    entry(&app, 1, a, "income", 100000, "Scope A income").await;
    entry(&app, 1, a, "expense", 20000, "Scope A expense").await;
    entry(&app, 2, b, "income", 300000, "Scope B income").await;
    entry(&app, 2, b, "expense", 40000, "Scope B expense").await;
    let (status, _) = send_json_as(
        &app,
        1,
        "POST",
        "/api/transfers",
        json!({ "from_account_id": a, "to_account_id": a2, "amount_minor": 5000, "name": "Scope same-owner" }),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);

    let (_, draft) = get_as(&app, 1, "/api/draft").await;
    let revision = draft["revision"].as_i64().unwrap();
    let (status, _) = send_json_as(
        &app,
        1,
        "POST",
        "/api/draft/rows",
        json!({
            "row_id": "scope-cross",
            "kind": "transfer",
            "name": "Scope cross-member",
            "amount_minor": 10000,
            "date": "2026-11-28",
            "account_id": a,
            "to_account_id": b,
            "manual": true
        }),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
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
    let (status, _) = send_json_as(
        &app,
        2,
        "POST",
        &format!("/api/transfer-requests/{request_id}/approve"),
        json!({}),
    )
    .await;
    assert_eq!(status, StatusCode::OK);

    let month = chrono::Utc::now().format("%Y-%m").to_string();
    let anchor = chrono::Utc::now().format("%Y-%m-%d").to_string();
    let (status, all_state) = get_as(&app, 2, "/api/state?scope=household").await;
    assert_eq!(status, StatusCode::OK, "{all_state}");
    assert_eq!(all_state["accounts"].as_array().unwrap().len(), 3);
    assert_eq!(all_state["totals"]["income_minor"], 400000);
    assert_eq!(all_state["totals"]["expense_minor"], 60000);
    let (status, mine_state) = get_as(&app, 2, "/api/state?scope=mine").await;
    assert_eq!(status, StatusCode::OK, "{mine_state}");
    assert_eq!(mine_state["accounts"].as_array().unwrap().len(), 1);
    assert_eq!(mine_state["accounts"][0]["id"], b);
    assert_eq!(mine_state["totals"]["income_minor"], 300000);
    assert_eq!(mine_state["totals"]["expense_minor"], 40000);

    let (status, all_ledger) = get_as(&app, 2, "/api/ledger?scope=household").await;
    assert_eq!(status, StatusCode::OK);
    let all_names = all_ledger["entries"]
        .as_array()
        .unwrap()
        .iter()
        .map(|entry| entry["name"].as_str().unwrap())
        .collect::<HashSet<_>>();
    assert!(all_names.contains("Scope A income"));
    assert!(all_names.contains("Scope B income"));
    assert!(all_names.contains("Scope cross-member"));
    let (status, mine_ledger) = get_as(&app, 2, "/api/ledger?scope=mine").await;
    assert_eq!(status, StatusCode::OK);
    let mine_names = mine_ledger["entries"]
        .as_array()
        .unwrap()
        .iter()
        .map(|entry| entry["name"].as_str().unwrap())
        .collect::<HashSet<_>>();
    assert!(mine_names.contains("Scope B income"));
    assert!(mine_names.contains("Scope cross-member"));
    assert!(!mine_names.contains("Scope A income"));
    assert!(!mine_names.contains("Scope same-owner"));
    let cross = mine_ledger["entries"]
        .as_array()
        .unwrap()
        .iter()
        .find(|entry| entry["name"] == "Scope cross-member")
        .unwrap();
    assert_eq!(cross["can_write"], false);
    assert_eq!(cross["is_cross_member"], true);
    assert_eq!(cross["can_reverse"], true);

    let report_paths = [
        format!("/api/reports/net-earnings?month={month}&scope="),
        format!("/api/reports/items-summary?month={month}&scope="),
        format!("/api/reports/labels?month={month}&scope="),
        format!("/api/reports/daily-summary?anchor_date={anchor}&scope="),
    ];
    for path in report_paths {
        let (status, all) = get_as(&app, 2, &format!("{path}household")).await;
        assert_eq!(status, StatusCode::OK, "{path}: {all}");
        let (status, mine) = get_as(&app, 2, &format!("{path}mine")).await;
        assert_eq!(status, StatusCode::OK, "{path}: {mine}");
        if path.contains("daily-summary") {
            assert_eq!(all["average_30_minor"], 2000);
            assert_eq!(mine["average_30_minor"], 1333);
        } else {
            assert_eq!(all["current"]["income_minor"], 400000);
            assert_eq!(all["current"]["expense_minor"], 60000);
            assert_eq!(mine["current"]["income_minor"], 300000);
            assert_eq!(mine["current"]["expense_minor"], 40000);
        }
    }

    let (status, all_balance) = get_as(
        &app,
        2,
        &format!("/api/reports/balance-sheet?month={month}&scope=household"),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{all_balance}");
    let (status, mine_balance) = get_as(
        &app,
        2,
        &format!("/api/reports/balance-sheet?month={month}&scope=mine"),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{mine_balance}");
    assert_eq!(
        mine_balance["groups"]
            .as_array()
            .unwrap()
            .iter()
            .map(|group| group["accounts"].as_array().unwrap().len())
            .sum::<usize>(),
        1
    );
    assert_eq!(mine_balance["current_net_worth_minor"], 370000);
    assert_eq!(all_balance["current_net_worth_minor"], 640000);

    let (status, all_trend) = get_as(
        &app,
        2,
        &format!("/api/reports/cash-flow-trend?month={month}&months=2&scope=household"),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{all_trend}");
    let (status, mine_trend) = get_as(
        &app,
        2,
        &format!("/api/reports/cash-flow-trend?month={month}&months=2&scope=mine"),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{mine_trend}");
    assert_eq!(mine_trend["points"][1]["net_worth_minor"], 370000);
    assert_eq!(all_trend["points"][1]["net_worth_minor"], 640000);
}

#[tokio::test]
async fn card_scope_is_enforced_and_budgets_remain_household_wide() {
    let (app, _pool, _directory) = setup_household().await;
    let a = owned_account(&app, 1, "Scope card A", 0).await;
    let b = owned_account(&app, 2, "Scope card B", 0).await;
    for (member, id) in [(1, a), (2, b)] {
        let (status, _) = send_json_as(
            &app,
            member,
            "PUT",
            &format!("/api/accounts/{id}"),
            json!({ "account_type": "credit_card", "credit_limit_minor": 100000, "cutoff_day": 18, "due_day": 2 }),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
    }
    entry(&app, 1, a, "expense", 1000, "Card A expense").await;
    entry(&app, 2, b, "expense", 2000, "Card B expense").await;
    let anchor = chrono::Utc::now().format("%Y-%m-%d").to_string();
    let month = chrono::Utc::now().format("%Y-%m").to_string();
    let (status, own_card) = get_as(
        &app,
        1,
        &format!("/api/reports/credit-card?account_id={a}&anchor_date={anchor}&scope=mine"),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{own_card}");
    assert_eq!(own_card["account_id"], a);
    let (status, _) = get_as(
        &app,
        1,
        &format!("/api/reports/credit-card?account_id={b}&anchor_date={anchor}&scope=mine"),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (status, other_card) = get_as(
        &app,
        1,
        &format!("/api/reports/credit-card?account_id={b}&anchor_date={anchor}&scope=household"),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{other_card}");

    let (status, first) = get_as(&app, 1, &format!("/api/category-budgets?month={month}")).await;
    assert_eq!(status, StatusCode::OK, "{first}");
    let (status, second) = get_as(&app, 2, &format!("/api/category-budgets?month={month}")).await;
    assert_eq!(status, StatusCode::OK, "{second}");
    assert_eq!(first["total_spent_minor"], 3000);
    assert_eq!(second["total_spent_minor"], 3000);
}
