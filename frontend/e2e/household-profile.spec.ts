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

async function chooseProfile(page: Page, memberName: "Member A" | "Member B") {
  await page.getByTestId("profile-token").fill(token);
  await page.getByTestId("profile-verify").click();
  await page.getByTestId("profile-member").selectOption({ label: memberName === "Member A" ? "Member A · Designated" : memberName });
  await page.getByTestId("profile-select").click();
  await expect(page.getByTestId("profile-badge")).toContainText(memberName);
}

test.beforeEach(async ({ request }) => {
  for (const memberId of [1, 2]) {
    const response = await request.post("/api/draft/discard", {
      headers: headers(memberId),
      data: {},
    });
    expect(response.ok()).toBeTruthy();
  }
});

test("clean browser uses token-first profile selection and refreshes member-owned drafts", async ({ page, request }) => {
  await createAccount(request, 1, "Profile A account");
  await createAccount(request, 2, "Profile B account");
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

  await page.locator(".cc-secondary-links button").filter({ hasText: "Accounts" }).click();
  await expect(page.getByTestId("cc-account-owner")).toHaveText("Member A");
  await expect(page.locator(".cc-account-list")).toContainText("Profile A account");
  await expect(page.locator(".cc-account-list")).not.toContainText("Profile B account");

  await page.evaluate(() => {
    localStorage.removeItem("paisa.memberId");
    localStorage.removeItem("paisa.memberToken");
  });
  const requestCountBeforeReload = requests.length;
  await page.reload();
  await expect(page.getByRole("dialog", { name: "Sign in to Paisa" })).toBeVisible();
  expect(requests.slice(requestCountBeforeReload).some((url) => url.endsWith("/api/state"))).toBe(false);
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
