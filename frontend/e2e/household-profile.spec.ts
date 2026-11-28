import { expect, test, type APIRequestContext, type Page } from "@playwright/test";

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

async function submitCrossMemberTransfer(
  request: APIRequestContext,
  sourceId: number,
  destinationId: number,
) {
  const draftResponse = await request.get("/api/draft", { headers: headers(1) });
  const draft = await draftResponse.json();
  const rowResponse = await request.post("/api/draft/rows", {
    headers: headers(1),
    data: {
      row_id: "browser-cross-member",
      ordinal: 1,
      kind: "transfer",
      name: "Browser approval transfer",
      amount_minor: 5000,
      date: "2026-11-28",
      account_id: sourceId,
      to_account_id: destinationId,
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
  expect(requests.some((url) => url.endsWith("/api/state"))).toBe(false);

  await page.getByTestId("profile-token").fill("wrong-synthetic-token");
  await page.getByTestId("profile-verify").click();
  await expect(page.getByRole("alert")).toContainText("valid member token");
  expect(requests.some((url) => url.endsWith("/api/state"))).toBe(false);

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
  expect(requests.slice(requestCountBeforeReload).some((url) => url.endsWith("/api/state"))).toBe(false);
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
  await submitCrossMemberTransfer(request, sourceId, destinationId);
  expect(await approvalBalances(request)).toEqual({ source: 100000, destination: 100000 });

  await page.goto("/");
  await chooseProfile(page, "Member B");
  await expect(page.getByTestId("cc-transfer-badge")).toContainText("1");
  await page.getByTestId("cc-transfer-badge").click();
  await expect(page.getByRole("heading", { name: "Incoming · 1 pending" })).toBeVisible();
  await page.getByTestId("cc-approve").click();
  await expect(
    page.getByTestId("cc-transfer-request").filter({ hasText: "Browser approval transfer" }),
  ).toContainText("approved");
  await page.locator(".cc-back").click();
  await expect(page.getByTestId("cc-transfer-badge")).toContainText("0");
  expect(await approvalBalances(request)).toEqual({ source: 95000, destination: 105000 });

  await page.getByTestId("cc-transfer-badge").click();
  await expect(page.getByTestId("cc-posted-transfer")).toContainText("Approved by You");
  await expect(page.getByTestId("cc-posted-transfer")).toContainText("2026-11-28");
  await expect(page.getByTestId("cc-reverse")).toHaveCount(1);
  await page.getByTestId("cc-reverse").click();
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
  await expect(page.getByTestId("cc-posted-transfer")).toContainText("Approval source");
  await expect(page.getByTestId("cc-reverse")).toHaveCount(0);
  await page.reload();
  await page.getByTestId("cc-transfer-badge").click();
  await expect(page.getByTestId("cc-posted-transfer")).toContainText("Approval source");
  await expect(page.getByTestId("cc-reverse")).toHaveCount(0);
});

test("an expired session returns to token sign-in without a member fallback", async ({ page, request }) => {
  await createAccount(request, 1, "Expired session account");
  await page.goto("/");
  await chooseProfile(page, "Member A");
  await page.getByTestId("nav-overview").click();
  await page.route("**/api/state", async (route) => {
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
  await page.route("**/api/state", async (route) => {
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
