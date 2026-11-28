use super::*;

#[tokio::test]
async fn aliases_are_private_normalized_and_role_scoped() {
    let (app, _pool, _directory) = setup_household().await;
    let (_, source) = send_json_as(
        &app,
        1,
        "POST",
        "/api/accounts",
        json!({ "name": "Alias source", "opening_balance_minor": 100000 }),
    )
    .await;
    let (_, destination) = send_json_as(
        &app,
        2,
        "POST",
        "/api/accounts",
        json!({ "name": "Alias destination", "opening_balance_minor": 100000 }),
    )
    .await;
    let source_id = source["id"].as_i64().unwrap();
    let destination_id = destination["id"].as_i64().unwrap();

    let (status, _) = send_json_as(
        &app,
        1,
        "POST",
        "/api/draft/remember-alias",
        json!({ "alias": "  My   Bank  ", "account_id": source_id, "target_role": "source" }),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let (status, aliases) = get_as(&app, 1, "/api/draft/aliases").await;
    assert_eq!(status, StatusCode::OK, "{aliases}");
    assert_eq!(aliases[0]["alias"], "my bank");
    let (status, other_aliases) = get_as(&app, 2, "/api/draft/aliases").await;
    assert_eq!(status, StatusCode::OK);
    assert!(other_aliases.as_array().unwrap().is_empty());

    let (status, expense) = send_json_as(
        &app,
        1,
        "POST",
        "/api/draft/rows",
        json!({
            "row_id": "alias-expense",
            "kind": "expense",
            "name": "Alias lunch",
            "amount_minor": 100,
            "date": "2026-11-28",
            "account_name": "  MY   bank ",
            "manual": true
        }),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{expense}");
    assert_eq!(expense["rows"][0]["account_id"], source_id);
    assert_eq!(expense["rows"][0]["account_name"], Value::Null);
    send_json_as(&app, 1, "POST", "/api/draft/discard", json!({})).await;

    let (status, _) = send_json_as(
        &app,
        1,
        "POST",
        "/api/draft/remember-alias",
        json!({ "alias": "Other Wallet", "account_id": destination_id, "target_role": "destination" }),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let (status, transfer) = send_json_as(
        &app,
        1,
        "POST",
        "/api/draft/rows",
        json!({
            "row_id": "alias-transfer",
            "kind": "transfer",
            "name": "Alias transfer",
            "amount_minor": 100,
            "date": "2026-11-28",
            "account_id": source_id,
            "to_account_name": " other   WALLET ",
            "manual": true
        }),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{transfer}");
    assert_eq!(transfer["rows"][0]["to_account_id"], destination_id);
    assert_eq!(transfer["rows"][0]["transfer_request"], true);
    send_json_as(&app, 1, "POST", "/api/draft/discard", json!({})).await;

    let (status, invalid_source) = send_json_as(
        &app,
        1,
        "POST",
        "/api/draft/rows",
        json!({
            "row_id": "invalid-alias-source",
            "kind": "expense",
            "name": "Invalid alias source",
            "amount_minor": 100,
            "date": "2026-11-28",
            "account_name": "OTHER wallet",
            "manual": true
        }),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{invalid_source}");
    assert_eq!(invalid_source["rows"][0]["status"], "needs_input");
    assert!(invalid_source["rows"][0]["issues"]
        .as_array()
        .unwrap()
        .iter()
        .any(|issue| issue.as_str().unwrap().contains("transfer destination")));
    let (status, _) = send_json_as(
        &app,
        1,
        "POST",
        "/api/draft/remember-alias",
        json!({ "alias": "Not allowed", "account_id": destination_id, "target_role": "source" }),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT);

    let (status, _) = send_json_as(
        &app,
        1,
        "DELETE",
        "/api/draft/aliases?alias=%20MY%20%20bank%20",
        json!({}),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let (status, aliases) = get_as(&app, 1, "/api/draft/aliases").await;
    assert_eq!(status, StatusCode::OK);
    assert!(!aliases
        .as_array()
        .unwrap()
        .iter()
        .any(|alias| alias["alias"] == "my bank"));
}

#[tokio::test]
async fn proposed_aliases_promote_to_created_accounts_and_resolve_future_rows() {
    let (app, _pool, _directory) = setup_household().await;
    let (status, created) = send_json_as(
        &app,
        1,
        "POST",
        "/api/draft/rows",
        json!({
            "row_id": "alias-new-account",
            "kind": "new_account",
            "name": "Alias proposed account",
            "date": "2026-11-28",
            "opening_balance_minor": 100000,
            "manual": true
        }),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{created}");
    let (status, _) = send_json_as(
        &app,
        1,
        "POST",
        "/api/draft/remember-alias",
        json!({ "alias": "Proposed Wallet", "proposed_row_id": "alias-new-account", "target_role": "source" }),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let (status, draft) = send_json_as(
        &app,
        1,
        "POST",
        "/api/draft/rows",
        json!({
            "row_id": "alias-proposed-expense",
            "kind": "expense",
            "name": "Proposed alias expense",
            "amount_minor": 100,
            "date": "2026-11-28",
            "account_name": " proposed   wallet ",
            "manual": true
        }),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{draft}");
    let expense = draft["rows"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["row_id"] == "alias-proposed-expense")
        .unwrap();
    assert_eq!(expense["proposed_row_id"], "alias-new-account");
    let (status, receipt) = send_json_as(
        &app,
        1,
        "POST",
        "/api/draft/save",
        json!({ "revision": draft["revision"] }),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{receipt}");
    let account_id = receipt["accounts_created"][0].as_i64().unwrap();
    let (status, aliases) = get_as(&app, 1, "/api/draft/aliases").await;
    assert_eq!(status, StatusCode::OK, "{aliases}");
    assert_eq!(aliases[0]["account_id"], account_id);
    assert_eq!(aliases[0]["proposed_row_id"], Value::Null);

    let (status, future) = send_json_as(
        &app,
        1,
        "POST",
        "/api/draft/rows",
        json!({
            "row_id": "alias-future-expense",
            "kind": "expense",
            "name": "Future alias expense",
            "amount_minor": 100,
            "date": "2026-11-28",
            "account_name": "PROPOSED WALLET",
            "manual": true
        }),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{future}");
    assert_eq!(future["rows"][0]["account_id"], account_id);
}

#[tokio::test]
async fn household_assistant_context_labels_other_accounts_receiving_only() {
    let (app, pool, _directory) = setup_household().await;
    let (_, own) = send_json_as(
        &app,
        1,
        "POST",
        "/api/accounts",
        json!({ "name": "Context own", "opening_balance_minor": 100000 }),
    )
    .await;
    let (_, other) = send_json_as(
        &app,
        2,
        "POST",
        "/api/accounts",
        json!({ "name": "Context other", "opening_balance_minor": 100000 }),
    )
    .await;
    assert!(own["id"].is_i64());
    assert!(other["id"].is_i64());
    let store = Store::new(pool);
    let draft = store.load_draft(1, true).await.unwrap();
    let (accounts, _) = store.draft_context(1, &draft, true).await.unwrap();
    let own = accounts
        .iter()
        .find(|account| account.name == "Context own")
        .unwrap();
    let other = accounts
        .iter()
        .find(|account| account.name == "Context other")
        .unwrap();
    assert_eq!(own.read_only, false);
    assert_eq!(own.owner_name.as_deref(), Some("Member A"));
    assert_eq!(other.read_only, true);
    assert_eq!(other.owner_name.as_deref(), Some("Member B"));
}
