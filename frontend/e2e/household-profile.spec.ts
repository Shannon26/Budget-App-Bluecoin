import { allowApiError, expect, test, type APIRequestContext, type Page } from "./support/test";
import { formatMinor } from "../src/shared/money";

const token = process.env.PAISA_E2E_HOUSEHOLD_TOKEN ?? "paisa-household-e2e-token";

function headers(memberId: number) {
  return {
    "x-paisa-member": String(memberId),
    "x-paisa-member-token": token,
    "content-type": "application/json",
  };
}

async function createAccount(request: APIRequestContext, memberId: number, name: string) {
  const response = await request.post("/api/accounts", {
    headers: headers(memberId),
    data: { name, opening_balance_minor: 100000 },
  });
  expect(response.ok()).toBeTruthy();
  return (await response.json()).id as number;
}

async function seedDraft(request: APIRequestContext, memberId: number, rowId: string, name: string) {
  const response = await request.post("/api/draft/rows", {
    headers: headers(memberId),
    data: {
      row_id: rowId,
      ordinal: 1,
      kind: "expense",
      name,
      amount_minor: 100,
      date: "2026-11-28",
      manual: true,
    },
  });
  expect(response.ok()).toBeTruthy();
}

async function createEntry(
  request: APIRequestContext,
  memberId: number,
  accountId: number,
  kind: "income" | "expense",
  amountMinor: number,
  name: string,
) {
  const response = await request.post("/api/transactions", {
    headers: headers(memberId),
    data: {
      kind,
      account_id: accountId,
      amount_minor: amountMinor,
      name,
      occurred_at: "2026-11-29T12:00:00",
    },
  });
  expect(response.ok()).toBeTruthy();
}

async function submitCrossMemberTransfer(
  request: APIRequestContext,
  sourceId: number,
  destinationId: number,
  name = "Browser approval transfer",
  labelIds: number[] = [],
) {
  const draftResponse = await request.get("/api/draft", { headers: headers(1) });
  const draft = await draftResponse.json();
  const rowResponse = await request.post("/api/draft/rows", {
    headers: headers(1),
    data: {
      row_id: "browser-cross-member",
      ordinal: 1,
      kind: "transfer",
      name,
      amount_minor: 5000,
      date: "2026-11-28",
      account_id: sourceId,
      to_account_id: destinationId,
      labels: labelIds,
      manual: true,
    },
  });
  expect(rowResponse.ok()).toBeTruthy();
  const saveResponse = await request.post("/api/draft/save", {
    headers: headers(1),
    data: { revision: draft.revision + 1 },
  });
  expect(saveResponse.ok()).toBeTruthy();
  const receipt = await saveResponse.json();
  expect(receipt.pending_request_ids).toHaveLength(1);
}

async function balances(request: APIRequestContext) {
  const response = await request.get("/api/state", { headers: headers(1) });
  const state = await response.json();
  return Object.fromEntries(
    state.accounts.map((account: { name: string; balance_minor: number }) => [
      account.name,
      account.balance_minor,
    ]),
  ) as Record<string, number>;
}

async function approvalBalances(request: APIRequestContext) {
  const all = await balances(request);
  return {
    source: all["Approval source"],
    destination: all["Approval destination"],
  };
}

async function chooseProfile(page: Page, memberName: "Member A" | "Member B") {
  await page.getByTestId("profile-token").fill(token);
  await page.getByTestId("profile-verify").click();
  await page.getByTestId("profile-member").selectOption({ label: memberName === "Member A" ? "Member A · Designated" : memberName });
  await page.getByTestId("profile-select").click();
  await expect(page.getByTestId("profile-badge")).toContainText(memberName);
}

test.beforeEach(async ({ request }) => {
  for (const memberId of [1, 2]) {
    const draftResponse = await request.post("/api/draft/discard", {
      headers: headers(memberId),
      data: {},
    });
    expect(draftResponse.ok()).toBeTruthy();
    const requestsResponse = await request.get("/api/transfer-requests", {
      headers: headers(memberId),
    });
    const requests = await requestsResponse.json();
    for (const incoming of requests.incoming.filter((item: { status: string }) => item.status === "pending")) {
      const response = await request.post(`/api/transfer-requests/${incoming.id}/decline`, {
        headers: headers(memberId),
        data: {},
      });
      expect(response.ok()).toBeTruthy();
    }
    for (const outgoing of requests.outgoing.filter((item: { status: string }) => item.status === "pending")) {
      const response = await request.post(`/api/transfer-requests/${outgoing.id}/cancel`, {
        headers: headers(memberId),
        data: {},
      });
      expect(response.ok()).toBeTruthy();
    }
  }
});

test("clean browser uses token-first profile selection and refreshes member-owned drafts", async ({ page, request }) => {
  const accountAId = await createAccount(request, 1, "Profile A account");
  const accountBId = await createAccount(request, 2, "Profile B account");
  await seedDraft(request, 1, "profile-a-draft", "Member A private draft");
  await seedDraft(request, 2, "profile-b-draft", "Member B private draft");

  const requests: string[] = [];
  page.on("request", (request) => requests.push(request.url()));
  await page.goto("/");
  await expect(page.getByRole("dialog", { name: "Sign in to Paisa" })).toBeVisible();
  expect(requests.some((url) => new URL(url).pathname.endsWith("/api/state"))).toBe(false);

  allowApiError("GET", "/api/household/members", 401);
  await page.getByTestId("profile-token").fill("wrong-synthetic-token");
  await page.getByTestId("profile-verify").click();
  await expect(page.getByRole("alert")).toContainText("valid member token");
  expect(requests.some((url) => new URL(url).pathname.endsWith("/api/state"))).toBe(false);

  await chooseProfile(page, "Member B");
  await expect(page.getByTestId("profile-badge")).not.toContainText("Designated");
  await expect(page.getByTestId("cc-continue-draft")).toContainText("1 row");
  await page.getByTestId("cc-continue-draft").click();
  await expect(page.getByTestId("cc-review-row")).toContainText("Member B private draft");
  await expect(page.getByTestId("cc-review-row")).not.toContainText("Member A private draft");

  await page.reload();
  await expect(page.getByTestId("profile-badge")).toContainText("Member B");
  await expect(page.getByRole("dialog", { name: "Sign in to Paisa" })).toHaveCount(0);

  await page.getByTestId("profile-switch").click();
  await expect(page.getByRole("dialog", { name: "Switch profile" })).toBeVisible();
  await chooseProfile(page, "Member A");
  await expect(page.getByTestId("profile-badge")).toContainText("Designated");
  await expect(page.getByTestId("cc-continue-draft")).toContainText("1 row");
  await page.getByTestId("cc-continue-draft").click();
  await expect(page.getByTestId("cc-review-row")).toContainText("Member A private draft");
  await expect(page.getByTestId("cc-review-row")).not.toContainText("Member B private draft");
  await page.locator(".cc-back").click();

  await page.getByTestId("nav-accounts").click();
  await expect(page.getByTestId("nav-accounts")).toHaveAttribute("aria-current", "page");
  await expect(page.getByTestId("cc-account-owner")).toHaveText("Member A");
  await expect(page.locator(".cc-account-list")).toContainText("Profile A account");
  await expect(page.locator(".cc-account-list")).not.toContainText("Profile B account");
  await expect(page.getByTestId(`cc-account-history-${accountAId}`)).toBeVisible();
  await expect(page.getByTestId("cc-assignment-review")).toHaveCount(0);
  await page.getByTestId("cc-account-owner-select").selectOption("2");
  await expect(page.getByTestId("cc-account-readonly")).toBeVisible();
  await expect(page.locator(".cc-account-list")).toContainText("Profile B account");
  await expect(page.getByTestId("cc-assignment-review")).toHaveCount(0);
  await page.getByTestId(`cc-account-history-${accountBId}`).click();
  await expect(page.locator(".ledger-heading h2")).toHaveText("Profile B account");
  await expect(page.getByTestId(`cc-account-history-${accountAId}`)).toHaveCount(0);

  await page.evaluate(() => {
    localStorage.removeItem("paisa.memberId");
    localStorage.removeItem("paisa.memberToken");
  });
  const requestCountBeforeReload = requests.length;
  await page.reload();
  await expect(page.getByRole("dialog", { name: "Sign in to Paisa" })).toBeVisible();
  expect(requests.slice(requestCountBeforeReload).some((url) => new URL(url).pathname.endsWith("/api/state"))).toBe(false);
});

test("household and mine scopes update screens, permissions, preferences, and reversal controls", async ({ page, request }) => {
  const beforeHousehold = await (await request.get("/api/state?scope=household", { headers: headers(2) })).json();
  const beforeMine = await (await request.get("/api/state?scope=mine", { headers: headers(2) })).json();
  const householdBaseline = beforeHousehold.accounts.reduce((sum: number, account: { balance_minor: number }) => sum + account.balance_minor, 0);
  const mineBaseline = beforeMine.accounts.reduce((sum: number, account: { balance_minor: number }) => sum + account.balance_minor, 0);
  const now = new Date();
  const month = `${now.getFullYear()}-${String(now.getMonth() + 1).padStart(2, "0")}`;
  const beforeHouseholdReport = await (await request.get(`/api/reports/net-earnings?month=${month}&scope=household`, { headers: headers(2) })).json();
  const beforeMineReport = await (await request.get(`/api/reports/net-earnings?month=${month}&scope=mine`, { headers: headers(2) })).json();
  const beforeBudgets = await (await request.get(`/api/category-budgets?month=${month}`, { headers: headers(2) })).json();
  const aId = await createAccount(request, 1, "Scope UI A");
  const bId = await createAccount(request, 2, "Scope UI B");
  await createEntry(request, 1, aId, "income", 100000, "Scope UI A income");
  await createEntry(request, 1, aId, "expense", 20000, "Scope UI A expense");
  await createEntry(request, 2, bId, "income", 300000, "Scope UI B income");
  await createEntry(request, 2, bId, "expense", 40000, "Scope UI B expense");
  await submitCrossMemberTransfer(request, aId, bId, "Scope UI cross-member transfer");
  const requestsBeforeApproval = await (await request.get("/api/transfer-requests", { headers: headers(2) })).json();
  const requestId = requestsBeforeApproval.incoming[0].id;
  const approval = await request.post(`/api/transfer-requests/${requestId}/approve`, { headers: headers(2), data: {} });
  expect(approval.ok()).toBeTruthy();
  const transferId = (await approval.json()).posted_transfer_id as number;

  await page.goto("/");
  await chooseProfile(page, "Member B");
  await page.getByTestId("nav-overview").click();
  await expect(page.getByTestId("total-balance")).toHaveText(formatMinor(householdBaseline + 540000));
  await expect(page.getByTestId(`account-owner-${aId}`)).toHaveText("Member 1");
  await expect(page.locator(`[data-testid="account-${aId}"]`).getByRole("button", { name: "Edit account" })).toBeDisabled();
  expect(await page.getByTestId("transaction-account").locator("option").allTextContents()).not.toContain("Scope UI A · INR");
  expect(await page.getByTestId("transfer-from").locator("option").allTextContents()).not.toContain("Scope UI A");
  const destinationLabels = await page.getByTestId("transfer-to").locator("option").allTextContents();
  expect(destinationLabels.some((text) => text.startsWith("Scope UI A ("))).toBe(true);
  await page.getByTestId("scope-mine").click();
  await expect(page.getByTestId("total-balance")).toHaveText(formatMinor(mineBaseline + 365000));
  await expect(page.locator(".account-grid")).not.toContainText("Scope UI A");
  await expect(page.locator(".account-grid")).toContainText("Scope UI B");
  expect(await page.getByTestId("transaction-account").locator("option").allTextContents()).not.toContain("Scope UI A · INR");
  expect(await page.getByTestId("transfer-from").locator("option").allTextContents()).not.toContain("Scope UI A");
  const mineDestinationLabels = await page.getByTestId("transfer-to").locator("option").allTextContents();
  expect(mineDestinationLabels.some((text) => text.startsWith("Scope UI A ("))).toBe(true);

  await page.getByTestId("unnamed-transaction-name").fill("Member B preference");
  await page.getByTestId("profile-switch").click();
  await chooseProfile(page, "Member A");
  await page.getByTestId("nav-overview").click();
  await expect(page.getByTestId("unnamed-transaction-name")).toHaveValue("");
  await page.getByTestId("unnamed-transaction-name").fill("Member A preference");
  await page.getByTestId("profile-switch").click();
  await chooseProfile(page, "Member B");
  await page.getByTestId("nav-overview").click();
  await expect(page.getByTestId("unnamed-transaction-name")).toHaveValue("Member B preference");
  await page.reload();
  await page.getByTestId("nav-overview").click();
  await expect(page.getByTestId("unnamed-transaction-name")).toHaveValue("Member B preference");

  await page.getByTestId("nav-ledger").click();
  await expect(page.locator('[data-testid^="ledger-row-income-"]').filter({ hasText: "Scope UI A income" })).toHaveCount(1);
  await page.getByTestId("scope-mine").click();
  await expect(page.locator('[data-testid^="ledger-row-income-"]').filter({ hasText: "Scope UI A income" })).toHaveCount(0);
  await expect(page.locator('[data-testid^="ledger-row-income-"]').filter({ hasText: "Scope UI B income" })).toHaveCount(1);
  const crossRow = page.locator('[data-testid^="ledger-row-transfer-"]').filter({ hasText: "Scope UI cross-member transfer" });
  await expect(crossRow).toHaveCount(1);
  await crossRow.click();
  await expect(page.locator(".detail-card").getByRole("button", { name: "Edit", exact: true })).toHaveCount(0);
  await expect(page.locator(".detail-card").getByRole("button", { name: "Delete", exact: true })).toHaveCount(0);
  await expect(page.getByTestId("ledger-reverse")).toBeVisible();
  await page.getByTestId("ledger-reverse").click();
  const outgoing = await (await request.get("/api/transfer-requests", { headers: headers(2) })).json();
  expect(outgoing.outgoing.some((item: { original_transfer_id: number; status: string }) => item.original_transfer_id === transferId && item.status === "pending")).toBe(true);

  await page.getByTestId("nav-net-earnings").click();
  await expect(page.getByTestId("report-income-current")).toHaveText(formatMinor(beforeHouseholdReport.current.income_minor + 400000));
  await expect(page.getByTestId("report-expense-current")).toHaveText(formatMinor(beforeHouseholdReport.current.expense_minor + 60000));
  await page.getByTestId("scope-mine").click();
  await expect(page.getByTestId("report-income-current")).toHaveText(formatMinor(beforeMineReport.current.income_minor + 300000));
  await expect(page.getByTestId("report-expense-current")).toHaveText(formatMinor(beforeMineReport.current.expense_minor + 40000));

  for (const [nav, reportPath] of [
    ["nav-items-summary", "/api/reports/items-summary"],
    ["nav-label-report", "/api/reports/labels"],
    ["nav-balance-sheet", "/api/reports/balance-sheet"],
    ["nav-cash-flow", "/api/reports/cash-flow-trend"],
  ] as const) {
    await page.getByTestId(nav).click();
    await expect(page.getByTestId("scope-household")).toBeVisible();
    const scopedRequest = page.waitForRequest((candidate) => candidate.url().includes(reportPath) && candidate.url().includes("scope=mine"));
    await page.getByTestId("scope-mine").click();
    await scopedRequest;
  }
  await page.getByTestId("nav-card-summary").click();
  await expect(page.getByTestId("scope-household")).toBeVisible();
  await page.getByTestId("nav-budgets").click();
  await expect(page.getByTestId("scope-household")).toHaveCount(0);
  await expect(page.getByTestId("budget-total-spent")).toHaveText(formatMinor(beforeBudgets.total_spent_minor + 60000));
});

test("saved filters and form preferences stay private across switches and reloads", async ({ page, request }) => {
  await page.goto("/");
  await chooseProfile(page, "Member A");
  await page.getByTestId("nav-overview").click();
  await page.getByTestId("unnamed-transaction-name").fill("Member A private preference");
  await page.getByTestId("nav-ledger").click();
  await page.getByTestId("save-filter-name").fill("Member A private filter");
  await page.getByTestId("save-filter").click();
  await expect(page.getByText("Named filter saved.")).toBeVisible();
  const memberAState = await (await request.get("/api/state", { headers: headers(1) })).json();
  expect(memberAState.saved_filters.map((filter: { name: string }) => filter.name)).toContain("Member A private filter");

  await page.reload();
  await page.getByTestId("nav-overview").click();
  await expect(page.getByTestId("unnamed-transaction-name")).toHaveValue("Member A private preference");
  await page.getByTestId("nav-ledger").click();
  expect(await page.getByTestId("saved-filter").locator("option").allTextContents()).toContain("Member A private filter");

  await page.getByTestId("profile-switch").click();
  await chooseProfile(page, "Member B");
  await page.getByTestId("nav-overview").click();
  await expect(page.getByTestId("unnamed-transaction-name")).toHaveValue("");
  await page.getByTestId("unnamed-transaction-name").fill("Member B private preference");
  await page.getByTestId("nav-ledger").click();
  expect(await page.getByTestId("saved-filter").locator("option").allTextContents()).not.toContain("Member A private filter");
  await page.getByTestId("save-filter-name").fill("Member B private filter");
  await page.getByTestId("save-filter").click();
  await expect(page.getByText("Named filter saved.")).toBeVisible();

  await page.reload();
  await page.getByTestId("nav-overview").click();
  await expect(page.getByTestId("unnamed-transaction-name")).toHaveValue("Member B private preference");
  await page.getByTestId("nav-ledger").click();
  const memberBOptions = await page.getByTestId("saved-filter").locator("option").allTextContents();
  expect(memberBOptions).toContain("Member B private filter");
  expect(memberBOptions).not.toContain("Member A private filter");

  await page.getByTestId("profile-switch").click();
  await chooseProfile(page, "Member A");
  await page.getByTestId("nav-overview").click();
  await expect(page.getByTestId("unnamed-transaction-name")).toHaveValue("Member A private preference");
  await page.getByTestId("nav-ledger").click();
  const reopenedMemberAOptions = await page.getByTestId("saved-filter").locator("option").allTextContents();
  expect(reopenedMemberAOptions).toContain("Member A private filter");
  expect(reopenedMemberAOptions).not.toContain("Member B private filter");
});

test("Overview submits cross-member transfers for approval with labels and no balance change", async ({ page, request }) => {
  const sourceId = await createAccount(request, 1, "Overview request source");
  const destinationId = await createAccount(request, 2, "Overview request destination");
  const labelResponse = await request.post("/api/labels", {
    headers: headers(1),
    data: { name: "Overview request label" },
  });
  expect(labelResponse.ok()).toBeTruthy();
  const labelId = (await labelResponse.json()).id as number;

  await page.goto("/");
  await chooseProfile(page, "Member A");
  await page.getByTestId("nav-overview").click();
  await page.getByTestId("transfer-from").selectOption(String(sourceId));
  await page.getByTestId("transfer-to").selectOption(String(destinationId));
  await expect(
    page.getByTestId("transfer-to").locator(`option[value="${destinationId}"]`),
  ).toHaveText("Overview request destination (Member B · requires approval)");
  await expect(page.getByTestId("transfer-reconciled")).toHaveCount(0);
  await expect(page.getByTestId("transfer-reconciled-hint")).toHaveText(
    "Reconciled status is set after approval",
  );
  await expect(page.getByTestId(`transfer-label-${labelId}`)).toBeEnabled();
  await page.getByTestId(`transfer-label-${labelId}`).check();
  await page.getByTestId("transfer-name").fill("Overview request transfer");
  await page.getByTestId("transfer-amount").fill("50");
  await page.getByTestId("transfer-note").fill("Approval note");
  await page.getByTestId("submit-transfer").click();

  await expect(page.locator(".message-success")).toContainText(
    /Transfer request #\d+ submitted for Member B's approval\./,
  );
  await expect(page.getByTestId("transfer-name")).toHaveValue("");
  await expect(page.getByTestId("transfer-amount")).toHaveValue("");
  await expect(page.getByTestId("transfer-note")).toHaveValue("");
  await expect(page.getByTestId("transfer-from")).toHaveValue("");
  await expect(page.getByTestId("transfer-to")).toHaveValue("");
  await expect(page.getByTestId(`transfer-label-${labelId}`)).not.toBeChecked();

  const beforeApproval = await (await request.get("/api/state", { headers: headers(1) })).json();
  expect(beforeApproval.accounts.find((account: { id: number }) => account.id === sourceId).balance_minor).toBe(100000);
  expect(beforeApproval.accounts.find((account: { id: number }) => account.id === destinationId).balance_minor).toBe(100000);
  const outgoing = await (await request.get("/api/transfer-requests", { headers: headers(1) })).json();
  const pending = outgoing.outgoing.find((item: { name: string; status: string }) => item.name === "Overview request transfer" && item.status === "pending");
  expect(pending).toBeTruthy();
  expect(pending.labels.map((label: { id: number }) => label.id)).toContain(labelId);
  const beforeLedger = await (await request.get("/api/ledger", { headers: headers(1) })).json();
  expect(beforeLedger.entries.some((entry: { name: string }) => entry.name === "Overview request transfer")).toBe(false);

  await page.getByTestId("profile-switch").click();
  await chooseProfile(page, "Member B");
  await expect(page.getByTestId("cc-transfer-badge")).toContainText("1");
  await page.getByTestId("cc-transfer-badge").click();
  const incomingCard = page.getByTestId("cc-transfer-request").filter({ hasText: "Overview request transfer" });
  await expect(incomingCard).toContainText("pending");
  await expect(incomingCard).toContainText("₹50.00");
  await expect(incomingCard).toContainText("Overview request label");
  await incomingCard.getByTestId("cc-approve").click();
  await expect(incomingCard).toContainText("approved");

  const decided = await (await request.get("/api/transfer-requests", { headers: headers(1) })).json();
  const approved = decided.outgoing.find((item: { name: string; status: string }) => item.name === "Overview request transfer" && item.status === "approved");
  expect(approved.labels.map((label: { id: number }) => label.id)).toContain(labelId);
  const afterApproval = await (await request.get("/api/state", { headers: headers(1) })).json();
  expect(afterApproval.accounts.find((account: { id: number }) => account.id === sourceId).balance_minor).toBe(95000);
  expect(afterApproval.accounts.find((account: { id: number }) => account.id === destinationId).balance_minor).toBe(105000);
  const afterLedger = await (await request.get("/api/ledger", { headers: headers(1) })).json();
  const posted = afterLedger.entries.find((entry: { name: string }) => entry.name === "Overview request transfer");
  expect(posted.reconciled).toBe(false);
  expect(posted.labels.map((label: { id: number }) => label.id)).toContain(labelId);

  const postedCard = page.getByTestId("cc-posted-transfer").filter({ hasText: "Overview request transfer" });
  await expect(postedCard).toContainText("Overview request label");
  await postedCard.getByTestId("cc-reverse").click();
  await expect(page.getByTestId("cc-transfer-request").filter({ hasText: "Status: pending" })).toHaveCount(1);
  await page.locator(".cc-back").click();
  await page.getByTestId("profile-switch").click();
  await chooseProfile(page, "Member A");
  await expect(page.getByTestId("cc-transfer-badge")).toContainText("1");
  await page.getByTestId("cc-transfer-badge").click();
  const reversalCard = page.getByTestId("cc-transfer-request").filter({
    hasText: "Overview request destination → Overview request source",
  });
  await reversalCard.getByTestId("cc-approve").click();
  await expect(reversalCard).toContainText("approved");
  const afterReversal = await (await request.get("/api/state", { headers: headers(1) })).json();
  expect(afterReversal.accounts.find((account: { id: number }) => account.id === sourceId).balance_minor).toBe(100000);
  expect(afterReversal.accounts.find((account: { id: number }) => account.id === destinationId).balance_minor).toBe(100000);

  await page.reload();
  await page.getByTestId("profile-switch").click();
  await chooseProfile(page, "Member B");
  await page.getByTestId("cc-transfer-badge").click();
  const reopenedPostedCard = page.getByTestId("cc-posted-transfer").filter({ hasText: "Overview request transfer" });
  await expect(reopenedPostedCard).toBeVisible();
  await expect(reopenedPostedCard.getByTestId("cc-reverse")).toHaveCount(0);
});

test("reviewed household batch reopens with labels, attribution, and private aliases", async ({ page, request }) => {
  const sourceId = await createAccount(request, 1, "Combined source");
  const destinationId = await createAccount(request, 2, "Combined destination");
  const labelResponse = await request.post("/api/labels", {
    headers: headers(1),
    data: { name: "Combined request label" },
  });
  expect(labelResponse.ok()).toBeTruthy();
  const labelId = (await labelResponse.json()).id as number;
  const rows = [
    {
      row_id: "combined-account",
      ordinal: 1,
      kind: "new_account",
      name: "Combined wallet",
      amount_minor: null,
      date: "2026-11-29",
      opening_balance_minor: 100000,
      manual: true,
    },
    {
      row_id: "combined-expense",
      ordinal: 2,
      kind: "expense",
      name: "Combined expense",
      amount_minor: 2000,
      date: "2026-11-29",
      proposed_row_id: "combined-account",
      manual: true,
    },
    {
      row_id: "combined-transfer",
      ordinal: 3,
      kind: "transfer",
      name: "Combined request",
      amount_minor: 3000,
      date: "2026-11-29",
      account_id: sourceId,
      account_name: "Combined source nickname",
      to_account_id: destinationId,
      manual: true,
    },
  ];
  for (const row of rows) {
    const response = await request.post("/api/draft/rows", { headers: headers(1), data: row });
    expect(response.ok()).toBeTruthy();
  }

  await page.goto("/");
  await chooseProfile(page, "Member A");
  await page.getByTestId("cc-continue-draft").click();
  await expect(page.getByTestId("cc-review-row")).toHaveCount(3);
  const transferRow = page.getByTestId("cc-review-row").filter({ hasText: "Combined request" });
  await expect(transferRow.getByTestId("cc-row-issue")).toContainText("Pending approval after save");
  await transferRow.getByTestId("cc-row-edit").click();
  await page.getByTestId("cc-remember-alias").click();
  await expect(page.getByTestId("cc-remember-alias")).toContainText("Remembered");
  await page.getByTestId(`cc-edit-label-${labelId}`).check();
  await page.getByTestId("cc-edit-save").click();

  await page.reload();
  await page.getByTestId("cc-continue-draft").click();
  await expect(page.getByTestId("cc-review-row")).toHaveCount(3);
  await expect(page.getByTestId("cc-review-row").filter({ hasText: "Combined request" }).getByTestId("cc-row-issue")).toContainText("Pending approval after save");
  await page.getByTestId("cc-save").click();
  await expect(page.getByTestId("cc-receipt-saved")).toContainText("1 account, 1 entry, 0 transfers");
  await expect(page.getByTestId("cc-receipt-saver")).toHaveText("Saved by Member A");
  await expect(page.getByTestId("cc-receipt-pending")).toContainText("Combined request");
  const batchId = (await page.getByTestId("cc-receipt").innerText()).match(/Batch (\d+:\d+)/)?.[1];
  expect(batchId).toBeTruthy();

  const beforeApproval = await (await request.get("/api/state", { headers: headers(1) })).json();
  expect(beforeApproval.accounts.find((account: { name: string }) => account.name === "Combined source").balance_minor).toBe(100000);
  expect(beforeApproval.accounts.find((account: { name: string }) => account.name === "Combined destination").balance_minor).toBe(100000);
  expect(beforeApproval.accounts.find((account: { name: string }) => account.name === "Combined wallet").balance_minor).toBe(98000);
  const outgoing = await (await request.get("/api/transfer-requests", { headers: headers(1) })).json();
  const pending = outgoing.outgoing.find((item: { name: string; status: string }) => item.name === "Combined request" && item.status === "pending");
  expect(pending.amount_minor).toBe(3000);
  expect(pending.labels.map((label: { id: number }) => label.id)).toContain(labelId);

  await page.getByRole("button", { name: "View in Ledger", exact: true }).click();
  await expect(page.getByTestId("ledger-batch-banner")).toContainText(`Showing batch ${batchId}`);
  await expect(page.locator('[data-testid^="ledger-row-expense-"]').filter({ hasText: "Combined expense" })).toHaveCount(1);
  await expect(page.locator('[data-testid^="ledger-row-transfer-"]').filter({ hasText: "Combined request" })).toHaveCount(0);
  await page.reload();
  await expect(page.getByTestId("ledger-batch-banner")).toContainText(`Showing batch ${batchId}`);
  await page.getByTestId("clear-ledger-batch").click();

  await page.getByTestId("nav-accounts").click();
  await expect(page.getByTestId("cc-alias-list")).toContainText("combined source nickname");
  await page.reload();
  await page.getByTestId("nav-accounts").click();
  await expect(page.getByTestId("cc-alias-list")).toContainText("combined source nickname");
  await page.getByTestId("profile-switch").click();
  await chooseProfile(page, "Member B");
  await page.getByTestId("nav-accounts").click();
  await expect(page.getByTestId("cc-alias-list")).toHaveCount(0);
  await page.getByTestId("nav-command-center").click();

  await expect(page.getByTestId("cc-transfer-badge")).toContainText("1");
  await page.getByTestId("cc-transfer-badge").click();
  const incomingCard = page.getByTestId("cc-transfer-request").filter({ hasText: "Combined request" });
  await expect(incomingCard).toContainText("₹30.00");
  await expect(incomingCard).toContainText("Combined request label");
  await incomingCard.getByTestId("cc-approve").click();
  await expect(incomingCard).toContainText("approved");
  const afterApproval = await (await request.get("/api/state", { headers: headers(1) })).json();
  expect(afterApproval.accounts.find((account: { name: string }) => account.name === "Combined source").balance_minor).toBe(97000);
  expect(afterApproval.accounts.find((account: { name: string }) => account.name === "Combined destination").balance_minor).toBe(103000);
  expect(afterApproval.accounts.find((account: { name: string }) => account.name === "Combined wallet").balance_minor).toBe(98000);
  const afterLedger = await (await request.get("/api/ledger", { headers: headers(1) })).json();
  const posted = afterLedger.entries.find((entry: { name: string }) => entry.name === "Combined request");
  expect(posted.labels.map((label: { id: number }) => label.id)).toContain(labelId);
  expect(posted.reconciled).toBe(false);

  await page.reload();
  await page.getByTestId("profile-switch").click();
  await chooseProfile(page, "Member A");
  await page.getByTestId("nav-accounts").click();
  await page.getByTestId("cc-clear-alias-combined source nickname").click();
  await expect(page.getByTestId("cc-alias-list")).toHaveCount(0);
  const aliases = await (await request.get("/api/draft/aliases", { headers: headers(1) })).json();
  expect(aliases).toEqual([]);
});

test("account-only household receipt opens the created account history", async ({ page }) => {
  await page.goto("/");
  await chooseProfile(page, "Member A");
  await page.getByTestId("cc-add-accounts").click();
  await page.getByTestId("cc-row-edit").click();
  await page.getByTestId("cc-edit-name").fill("Household receipt account");
  await page.getByTestId("cc-edit-account-type").selectOption("checking");
  await page.getByTestId("cc-edit-opening-balance").fill("1000");
  await page.getByTestId("cc-edit-save").click();
  await page.getByTestId("cc-save").click();
  await expect(page.getByTestId("cc-receipt-saved")).toContainText("1 account, 0 entries, 0 transfers");
  await page.getByRole("button", { name: "View in Ledger", exact: true }).click();
  await expect(page.getByRole("heading", { name: "Household receipt account" })).toBeVisible();
  await expect(page.getByTestId("ledger-batch-banner")).toHaveCount(0);
});

test("personal aliases are member-scoped and clear from Accounts", async ({ page, request }) => {
  const accountId = await createAccount(request, 1, "Alias UI account");
  const remembered = await request.post("/api/draft/remember-alias", {
    headers: headers(1),
    data: { alias: "Browser Nickname", account_id: accountId, target_role: "source" },
  });
  expect(remembered.ok()).toBeTruthy();
  await page.goto("/");
  await chooseProfile(page, "Member A");
  await page.getByTestId("nav-accounts").click();
  await expect(page.getByTestId("cc-alias-list")).toContainText("browser nickname");
  await page.reload();
  await page.getByTestId("nav-accounts").click();
  await expect(page.getByTestId("cc-alias-list")).toContainText("browser nickname");
  await page.getByTestId("cc-clear-alias-browser nickname").click();
  await expect(page.getByTestId("cc-alias-list")).toHaveCount(0);
  const aliases = await (await request.get("/api/draft/aliases", { headers: headers(1) })).json();
  expect(aliases).toEqual([]);
  await page.getByTestId("profile-switch").click();
  await chooseProfile(page, "Member B");
  await page.getByTestId("nav-accounts").click();
  await expect(page.getByTestId("cc-alias-list")).toHaveCount(0);
});

test("draft transfer hints, writable selection, and same-account validation match Save", async ({ page, request }) => {
  const sourceId = await createAccount(request, 1, "Draft source");
  const destinationId = await createAccount(request, 2, "Draft destination");
  await page.goto("/");
  await chooseProfile(page, "Member A");
  await page.getByTestId("cc-add-manually").click();
  await page.getByTestId("cc-row-edit").click();
  await page.getByTestId("cc-edit-name").fill("Draft cross-member transfer");
  await page.getByTestId("cc-edit-amount").fill("100");
  await page.getByTestId("cc-edit-kind").selectOption("transfer");
  expect(await page.getByTestId("cc-edit-account").locator("option").allTextContents()).not.toContain("Draft destination");
  await page.getByTestId("cc-edit-account").selectOption(String(sourceId));
  await page.getByTestId("cc-edit-to-account").selectOption(String(sourceId));
  await page.getByTestId("cc-edit-save").click();
  await expect(page.getByRole("alert")).toContainText("two different");
  await page.getByTestId("cc-edit-to-account").selectOption(String(destinationId));
  await page.getByTestId("cc-edit-save").click();
  await expect(
    page.getByTestId("cc-row-issue").filter({ hasText: "Pending approval after save" }),
  ).toHaveCount(1);
  expect(await page.getByTestId("cc-assign-account").locator("option").allTextContents()).not.toContain("Draft destination");
  await expect(page.getByTestId("cc-save")).toBeEnabled();
  let releaseRequests!: () => void;
  const requestGate = new Promise<void>((resolve) => {
    releaseRequests = resolve;
  });
  await page.route("**/api/transfer-requests", async (route) => {
    await requestGate;
    await route.continue();
  });
  await page.getByTestId("cc-save").click();
  await expect(page.getByTestId("cc-receipt-saver")).toHaveText("Saved by Member A");
  await expect(page.getByTestId("cc-receipt-pending")).toContainText("Loading pending transfers");
  releaseRequests();
  await expect(page.getByTestId("cc-receipt-pending")).toContainText("Request #");
  const state = await (await request.get("/api/state", { headers: headers(1) })).json();
  expect(state.accounts.find((account: { id: number }) => account.id === sourceId).balance_minor).toBe(100000);
  expect(state.accounts.find((account: { id: number }) => account.id === destinationId).balance_minor).toBe(100000);
});

test("assignment review only exposes unassigned accounts and never proposes member zero", async ({ page }) => {
  await page.route("**/api/household/assignments", async (route) => {
    await route.fulfill({
      status: 200,
      contentType: "application/json",
      json: {
        can_assign: true,
        accounts: [
          { account_id: 9001, account_name: "Unassigned legacy", current_owner_member_id: null, proposed_owner_member_id: null, confirmed_owner_member_id: null },
          { account_id: 9002, account_name: "Confirmed legacy", current_owner_member_id: 1, proposed_owner_member_id: 1, confirmed_owner_member_id: 1 },
        ],
      },
    });
  });
  let proposal: { proposals: Array<{ account_id: number; owner_member_id: number }> } | null = null;
  await page.route("**/api/household/assignments/propose", async (route) => {
    proposal = route.request().postDataJSON();
    await route.fulfill({
      status: 200,
      contentType: "application/json",
      json: {
        can_assign: true,
        accounts: [
          { account_id: 9001, account_name: "Unassigned legacy", current_owner_member_id: null, proposed_owner_member_id: 2, confirmed_owner_member_id: null },
        ],
      },
    });
  });
  await page.goto("/");
  await chooseProfile(page, "Member A");
  await page.getByTestId("nav-accounts").click();
  await expect(page.getByTestId("cc-assignment-review")).toBeVisible();
  await expect(page.getByTestId("cc-assignment-select")).toHaveCount(1);
  await expect(page.getByTestId("cc-assignment-review")).not.toContainText("Confirmed legacy");
  await page.getByTestId("cc-assignment-owner-9001").selectOption("");
  await expect(page.getByTestId("cc-assignment-propose")).toBeDisabled();
  await page.getByTestId("cc-assignment-owner-9001").selectOption("2");
  await expect(page.getByTestId("cc-assignment-propose")).toBeEnabled();
  await page.getByTestId("cc-assignment-propose").click();
  expect(proposal).toEqual({ proposals: [{ account_id: 9001, owner_member_id: 2 }] });
  await page.getByTestId("cc-account-owner-select").selectOption("2");
  await expect(page.getByTestId("cc-assignment-review")).toHaveCount(0);
});

test("pending counts, approval timestamps, and reversal eligibility survive reopening", async ({ page, request }) => {
  const sourceId = await createAccount(request, 1, "Approval source");
  const destinationId = await createAccount(request, 2, "Approval destination");
  const labelResponse = await request.post("/api/labels", {
    headers: headers(1),
    data: { name: "Draft approval label" },
  });
  expect(labelResponse.ok()).toBeTruthy();
  const labelId = (await labelResponse.json()).id as number;
  await submitCrossMemberTransfer(request, sourceId, destinationId, "Browser approval transfer", [labelId]);
  expect(await approvalBalances(request)).toEqual({ source: 100000, destination: 100000 });

  await page.goto("/");
  await chooseProfile(page, "Member B");
  await expect(page.getByTestId("cc-transfer-badge")).toContainText("1");
  await page.getByTestId("cc-transfer-badge").click();
  await expect(page.getByRole("heading", { name: "Incoming · 1 pending" })).toBeVisible();
  const draftRequestCard = page.getByTestId("cc-transfer-request").filter({ hasText: "Browser approval transfer" });
  await expect(draftRequestCard).toContainText("₹50.00");
  await expect(draftRequestCard).toContainText("Draft approval label");
  await draftRequestCard.getByTestId("cc-approve").click();
  await expect(draftRequestCard).toContainText("approved");
  await page.locator(".cc-back").click();
  await expect(page.getByTestId("cc-transfer-badge")).toContainText("0");
  expect(await approvalBalances(request)).toEqual({ source: 95000, destination: 105000 });

  await page.getByTestId("cc-transfer-badge").click();
  const approvedRequest = page.getByTestId("cc-posted-transfer").filter({ hasText: "Browser approval transfer" });
  await expect(approvedRequest).toContainText("Approved by You");
  await expect(approvedRequest).toContainText("2026-11-28");
  await expect(approvedRequest.getByTestId("cc-reverse")).toHaveCount(1);
  await approvedRequest.getByTestId("cc-reverse").click();
  await expect(
    page.getByTestId("cc-transfer-request").filter({ hasText: "Status: pending" }),
  ).toHaveCount(1);
  await page.locator(".cc-back").click();
  await expect(page.getByTestId("cc-transfer-badge")).toContainText("0");
  expect(await approvalBalances(request)).toEqual({ source: 95000, destination: 105000 });

  await page.getByTestId("profile-switch").click();
  await chooseProfile(page, "Member A");
  await expect(page.getByTestId("cc-transfer-badge")).toContainText("1");
  await page.getByTestId("cc-transfer-badge").click();
  await expect(page.getByRole("heading", { name: "Incoming · 1 pending" })).toBeVisible();
  await page.getByTestId("cc-approve").click();
  await expect(
    page.getByTestId("cc-transfer-request").filter({ hasText: "Status: pending" }),
  ).toHaveCount(0);
  expect(await approvalBalances(request)).toEqual({ source: 100000, destination: 100000 });

  await page.getByTestId("profile-switch").click();
  await chooseProfile(page, "Member B");
  await page.getByTestId("cc-transfer-badge").click();
  const postedApprovalTransfers = page.getByTestId("cc-posted-transfer").filter({ hasText: "Approval source" });
  await expect(postedApprovalTransfers.first()).toBeVisible();
  await expect(postedApprovalTransfers.getByTestId("cc-reverse")).toHaveCount(0);
  await page.reload();
  await page.getByTestId("cc-transfer-badge").click();
  const reopenedApprovalTransfers = page.getByTestId("cc-posted-transfer").filter({ hasText: "Approval source" });
  await expect(reopenedApprovalTransfers.first()).toBeVisible();
  await expect(reopenedApprovalTransfers.getByTestId("cc-reverse")).toHaveCount(0);
});

test("an expired session returns to token sign-in without a member fallback", async ({ page, request }) => {
  await createAccount(request, 1, "Expired session account");
  await page.goto("/");
  await chooseProfile(page, "Member A");
  await page.getByTestId("nav-overview").click();
  allowApiError("GET", "/api/state", 401);
  await page.route(/\/api\/state(?:\?|$)/, async (route) => {
    await route.fulfill({
      status: 401,
      contentType: "application/json",
      json: { error: "a valid member token is required" },
    });
  });
  await page.getByRole("button", { name: "Refresh", exact: true }).click();
  await expect(page.getByRole("dialog", { name: "Sign in to Paisa" })).toBeVisible();
  const stored = await page.evaluate(() => ({
    memberId: localStorage.getItem("paisa.memberId"),
    token: localStorage.getItem("paisa.memberToken"),
  }));
  expect(stored).toEqual({ memberId: null, token: null });
});

test("a late state response from the previous profile cannot replace the selected profile", async ({ page, request }) => {
  await createAccount(request, 1, "Stale A account");
  await createAccount(request, 2, "Stale B account");
  await seedDraft(request, 1, "stale-a-draft", "Stale Member A draft");
  await seedDraft(request, 2, "stale-b-draft", "Stale Member B draft");

  await page.goto("/");
  await chooseProfile(page, "Member A");
  await page.getByTestId("nav-overview").click();

  let releasePrevious!: () => void;
  let markPreviousStarted!: () => void;
  const previousGate = new Promise<void>((resolve) => {
    releasePrevious = resolve;
  });
  const previousStarted = new Promise<void>((resolve) => {
    markPreviousStarted = resolve;
  });
  await page.route(/\/api\/state(?:\?|$)/, async (route) => {
    if (route.request().headers()["x-paisa-member"] === "1") {
      markPreviousStarted();
      await previousGate;
    }
    await route.continue();
  });

  await page.getByRole("button", { name: "Refresh", exact: true }).click();
  await previousStarted;
  await page.getByTestId("profile-switch").click();
  await chooseProfile(page, "Member B");
  await expect(page.getByTestId("cc-continue-draft")).toContainText("1 row");
  await page.getByTestId("cc-continue-draft").click();
  await expect(page.getByTestId("cc-review-row")).toContainText("Stale Member B draft");

  releasePrevious();
  await page.waitForTimeout(250);
  await expect(page.getByTestId("profile-badge")).toContainText("Member B");
  await expect(page.getByTestId("cc-review-row")).toContainText("Stale Member B draft");
  await expect(page.getByTestId("cc-review-row")).not.toContainText("Stale Member A draft");
});
