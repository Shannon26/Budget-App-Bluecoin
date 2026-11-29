import { allowApiError, expect, test, type APIRequestContext, type Page } from "./support/test";

function localDateValue(): string {
  const date = new Date();
  const month = `${date.getMonth() + 1}`.padStart(2, "0");
  const day = `${date.getDate()}`.padStart(2, "0");
  return `${date.getFullYear()}-${month}-${day}`;
}

interface SeedRow {
  row_id: string;
  ordinal: number;
  kind: "expense" | "income" | "transfer" | "new_account";
  name: string;
  amount_minor: number | null;
  date: string;
}

/** Full snake_case row: the backend validates every field on write. */
function draftRow(seed: SeedRow) {
  return {
    row_id: seed.row_id,
    ordinal: seed.ordinal,
    kind: seed.kind,
    name: seed.name,
    amount_minor: seed.amount_minor,
    date: seed.date,
    account_id: null,
    account_name: null,
    to_account_id: null,
    to_account_name: null,
    to_proposed_row_id: null,
    category_id: null,
    note: "",
    status: "needs_input",
    issues: ["Choose an account"],
    manual: false,
    source: "assistant",
    proposed_row_id: null,
    account_type: null,
    opening_balance_minor: null,
    current_balance_minor: null,
    opening_date: null,
    credit_limit_minor: null,
    cutoff_day: null,
    due_day: null,
    transfer_request: false,
  };
}

async function freshDraft(request: APIRequestContext) {
  const response = await request.post("/api/draft/discard");
  expect(response.ok()).toBeTruthy();
}

async function createAccount(request: APIRequestContext, name: string): Promise<number> {
  const response = await request.post("/api/accounts", {
    data: {
      name,
      currency: "INR",
      opening_balance_minor: 100000,
      account_type: "checking",
    },
  });
  expect(response.ok()).toBeTruthy();
  return (await response.json()).id as number;
}

/** Verify the complete phone action, including a real hit at its lowest visible edge. */
async function expectPhoneQuestionActionUnobstructed(page: Page, actionTestId: string) {
  const action = page.getByTestId(actionTestId);
  await action.scrollIntoViewIfNeeded();
  await expect(action).toBeInViewport({ ratio: 1 });

  const actionBox = await action.boundingBox();
  const questionBox = await page.getByTestId("cc-question").boundingBox();
  const footerBox = await page.locator(".cc-save-bar").boundingBox();
  const viewport = page.viewportSize();
  expect(viewport).toEqual({ width: 393, height: 510 });
  if (!actionBox || !questionBox || !footerBox || !viewport) {
    throw new Error("Question layout boxes unavailable");
  }

  expect(actionBox.x).toBeGreaterThanOrEqual(0);
  expect(actionBox.y).toBeGreaterThanOrEqual(0);
  expect(actionBox.x + actionBox.width).toBeLessThanOrEqual(viewport.width);
  expect(actionBox.y + actionBox.height).toBeLessThanOrEqual(viewport.height);
  expect(questionBox.y + questionBox.height).toBeLessThanOrEqual(footerBox.y);
  expect(
    await page.locator(".cc-save-bar").evaluate((footer) => getComputedStyle(footer).position),
  ).toBe("static");

  const point = { x: actionBox.x + actionBox.width / 2, y: actionBox.y + actionBox.height - 1 };
  const hitTestId = await page.evaluate(
    ({ x, y }) => document.elementFromPoint(x, y)?.closest("button")?.getAttribute("data-testid"),
    point,
  );
  expect(hitTestId).toBe(actionTestId);
  return point;
}

test.beforeEach(async ({ request }) => {
  await freshDraft(request);
});

test("prompt batch resolves accounts, saves, and appears in the ledger", async ({
  page,
  request,
}) => {
  const accountId = await createAccount(request, `CC batch account ${Date.now()}`);
  const date = localDateValue();
  const lunch = draftRow({
    row_id: "cc-e2e-lunch",
    ordinal: 1,
    kind: "expense",
    name: "Lunch",
    amount_minor: 24000,
    date,
  });
  const coffee = draftRow({
    row_id: "cc-e2e-coffee",
    ordinal: 2,
    kind: "expense",
    name: "Coffee",
    amount_minor: 8000,
    date,
  });
  for (const row of [lunch, coffee]) {
    const response = await request.post("/api/draft/rows", { data: row });
    expect(response.ok()).toBeTruthy();
  }

  // The offline assistant would add no rows. Stub only the prompt response with
  // the rows already held by the reviewed server draft.
  await page.route("**/api/draft/prompt", async (route) => {
    const response = await request.get("/api/draft");
    const draft = await response.json();
    await route.fulfill({
      status: 200,
      contentType: "application/json",
      body: JSON.stringify({
        draft: {
          ...draft,
          prompts: [
            {
              submission_id: "cc-e2e-prompt",
              seq: 1,
              role: "member",
              text: "Yesterday I paid ₹240 for lunch and ₹80 for coffee",
              created_at: new Date().toISOString(),
            },
          ],
        },
        message: "Prepared 2 rows. Choose accounts before saving.",
      }),
    });
  });

  await page.goto("/");
  await expect(page.getByTestId("nav-command-center")).toHaveAttribute("aria-current", "page");
  await expect(page.getByTestId("cc-composer")).toBeVisible();
  await page
    .getByTestId("cc-composer")
    .fill("Yesterday I paid ₹240 for lunch and ₹80 for coffee in cash.");
  await page.getByTestId("cc-prepare").click();

  const rows = page.getByTestId("cc-review-row");
  await expect(rows).toHaveCount(2);
  await expect(page.getByTestId("cc-row-issue").first()).toContainText("Choose an account");
  await expect(page.getByTestId("cc-prompt-history")).toBeVisible();

  await rows.nth(0).getByTestId("cc-row-select").check();
  await rows.nth(1).getByTestId("cc-row-select").check();
  await page.getByTestId("cc-assign-account").selectOption(String(accountId));
  await page.getByRole("button", { name: "Assign to account" }).click();
  await expect(page.getByTestId("cc-row-issue")).toHaveCount(0);

  await expect(page.getByTestId("cc-save")).toBeEnabled();
  await page.getByTestId("cc-save").click();
  await expect(page.getByTestId("cc-receipt")).toBeVisible();
  await expect(page.getByTestId("cc-receipt-saved")).toContainText("2 entries");
  await expect(page.getByTestId("cc-receipt-pending")).toHaveCount(0);
  const batchId = (await page.getByTestId("cc-receipt").innerText()).match(/Batch (\d+:\d+)/)?.[1];
  expect(batchId).toBeTruthy();

  await page.getByRole("button", { name: "View in Ledger", exact: true }).click();
  await expect(page.getByTestId("ledger-batch-banner")).toContainText(`Showing batch ${batchId}`);
  await expect(
    page.locator('[data-testid^="ledger-row-expense-"]').filter({ hasText: "Lunch" }),
  ).toHaveCount(1);
  await expect(
    page.locator('[data-testid^="ledger-row-expense-"]').filter({ hasText: "Coffee" }),
  ).toHaveCount(1);
  await page.locator('[data-testid^="ledger-row-expense-"]').filter({ hasText: "Lunch" }).click();
  await expect(page.getByTestId("ledger-attribution")).toContainText("Saved by Member A");
  await expect(page.getByTestId("ledger-attribution")).toContainText(`Batch ${batchId}`);
  await page.getByRole("button", { name: "Close details" }).click();
  await page.reload();
  await expect(page.getByTestId("ledger-batch-banner")).toContainText(`Showing batch ${batchId}`);
  await expect(
    page.locator('[data-testid^="ledger-row-expense-"]').filter({ hasText: "Lunch" }),
  ).toHaveCount(1);
  await page.getByTestId("clear-ledger-batch").click();
  await expect(page.getByTestId("ledger-batch-banner")).toHaveCount(0);
  await expect(page.getByTestId("ledger-search")).toBeVisible();
});

test("manual rows save a new account and an expense against it", async ({ page }) => {
  const accountName = `CC new wallet ${Date.now()}`;
  await page.goto("/");
  await page.getByTestId("cc-add-accounts").click();
  await expect(page.getByTestId("cc-review-row")).toHaveCount(1);
  await page.getByTestId("cc-row-edit").click();
  await page.getByTestId("cc-edit-name").fill(accountName);
  await page.getByTestId("cc-edit-account-type").selectOption("checking");
  await page.getByTestId("cc-edit-opening-balance").fill("1000");
  await page.getByTestId("cc-edit-save").click();
  await expect(page.getByTestId("cc-review-row")).toContainText(accountName);

  await page.locator(".cc-back").click();
  await page.getByTestId("cc-add-manually").click();
  await expect(page.getByTestId("cc-review-row")).toHaveCount(2);
  await page.getByTestId("cc-review-row").nth(1).getByTestId("cc-row-edit").click();
  await page.getByTestId("cc-edit-name").fill("Coffee from new wallet");
  await page.getByTestId("cc-edit-amount").fill("80");
  await page.getByTestId("cc-edit-account").selectOption({ label: `New: ${accountName}` });
  await page.getByTestId("cc-edit-save").click();

  await expect(page.getByTestId("cc-save")).toBeEnabled();
  await page.getByTestId("cc-save").click();
  await expect(page.getByTestId("cc-receipt-saved")).toContainText("1 account");
  await expect(page.getByTestId("cc-receipt-saved")).toContainText("1 entry");
  await expect(page.getByTestId("cc-receipt")).toContainText(accountName);
});

test("a draft survives reload and continues from the composer", async ({ page, request }) => {
  const response = await request.post("/api/draft/rows", {
    data: draftRow({
      row_id: "cc-e2e-resume",
      ordinal: 1,
      kind: "expense",
      name: "Resumed lunch",
      amount_minor: 1200,
      date: localDateValue(),
    }),
  });
  expect(response.ok()).toBeTruthy();

  await page.goto("/");
  await expect(page.getByTestId("cc-continue-draft")).toContainText("1 row");
  await page.reload();
  await expect(page.getByTestId("cc-continue-draft")).toBeVisible();
  await page.getByTestId("cc-continue-draft").click();
  await expect(page.getByTestId("cc-review-row")).toHaveCount(1);
  await expect(page.getByTestId("cc-review-row")).toContainText("Resumed lunch");
});

test("a failed prompt keeps the text and manual save still works", async ({
  page,
  request,
}) => {
  const accountId = await createAccount(request, `CC recovery account ${Date.now()}`);
  await page.goto("/");
  allowApiError("POST", "/api/draft/prompt", 500);
  await page.route("**/api/draft/prompt", async (route) => {
    await route.fulfill({
      status: 500,
      contentType: "application/json",
      body: JSON.stringify({ error: "assistant offline" }),
    });
  });

  const prompt = "Yesterday I paid ₹240 for lunch from HDFC";
  await page.getByTestId("cc-composer").fill(prompt);
  await page.getByTestId("cc-prepare").click();
  await expect(page.locator(".cc-inline-error")).toHaveCount(1);
  await expect(page.locator(".cc-inline-error")).toContainText("assistant offline");
  await expect(page.locator(".message-error")).toHaveCount(0);
  await expect(page.getByTestId("cc-composer")).toHaveValue(prompt);

  await page.getByTestId("cc-add-manually").click();
  await expect(page.getByTestId("cc-review-row")).toHaveCount(1);
  await page.getByTestId("cc-row-edit").click();
  await page.getByTestId("cc-edit-name").fill("Recovered entry");
  await page.getByTestId("cc-edit-amount").fill("240");
  await page.getByTestId("cc-edit-account").selectOption(String(accountId));
  await page.getByTestId("cc-edit-save").click();

  await expect(page.getByTestId("cc-save")).toBeEnabled();
  await page.getByTestId("cc-save").click();
  await expect(page.getByTestId("cc-receipt-saved")).toContainText("1 entry");
  await page.getByTestId("nav-ledger").click();
  await expect(
    page.locator('[data-testid^="ledger-row-expense-"]').filter({ hasText: "Recovered entry" }),
  ).toHaveCount(1);
});

test("proposed accounts can be remembered as personal aliases", async ({ page, request }) => {
  await request.post("/api/draft/rows", {
    data: {
      row_id: "alias-proposed-account",
      ordinal: 1,
      kind: "new_account",
      name: "Proposed alias account",
      amount_minor: null,
      date: localDateValue(),
      manual: true,
      account_type: "cash",
      opening_balance_minor: 100000,
    },
  });
  await request.post("/api/draft/rows", {
    data: {
      ...draftRow({
        row_id: "alias-proposed-expense",
        ordinal: 2,
        kind: "expense",
        name: "Proposed alias expense",
        amount_minor: 100,
        date: localDateValue(),
      }),
      account_name: "Draft Nickname",
      proposed_row_id: "alias-proposed-account",
    },
  });
  await page.goto("/");
  await page.getByTestId("cc-continue-draft").click();
  await page.getByTestId("cc-review-row").nth(1).getByTestId("cc-row-edit").click();
  await expect(page.getByTestId("cc-remember-alias")).toBeVisible();
  await page.getByTestId("cc-remember-alias").click();
  const aliases = await (await request.get("/api/draft/aliases")).json();
  expect(aliases).toEqual([
    expect.objectContaining({
      alias: "draft nickname",
      proposed_row_id: "alias-proposed-account",
      account_id: null,
    }),
  ]);
});

test("new-account editor exposes all types, card metadata, and backend-matching balance previews", async ({ page, request }) => {
  const accountName = `P1 card ${Date.now()}`;
  await page.goto("/");
  await page.getByTestId("cc-add-accounts").click();
  await page.getByTestId("cc-row-edit").click();
  await expect(page.getByTestId("cc-edit-kind")).toBeDisabled();
  await expect(page.getByTestId("cc-edit-kind").locator("option")).toHaveCount(1);
  await expect(page.getByTestId("cc-edit-opening-date")).toBeVisible();
  await expect(page.getByTestId("cc-edit-account-type").locator("option")).toHaveCount(15);
  await page.getByTestId("cc-edit-name").fill(accountName);
  await page.getByTestId("cc-edit-account-type").selectOption("credit_card");
  await page.getByTestId("cc-edit-current-balance").fill("5000");
  await page.getByTestId("cc-edit-credit-limit").fill("10000");
  await page.getByTestId("cc-edit-cutoff-day").fill("18");
  await page.getByTestId("cc-edit-due-day").fill("2");
  await page.getByTestId("cc-edit-save").click();
  await expect(page.getByTestId("cc-review-row")).toContainText("Current ₹5,000.00 → Opening ₹5,000.00");
  await expect(page.getByTestId("cc-review-row")).not.toContainText("Amount needed");

  await page.locator(".cc-back").click();
  await page.getByTestId("cc-add-manually").click();
  await page.getByTestId("cc-review-row").nth(1).getByTestId("cc-row-edit").click();
  await page.getByTestId("cc-edit-name").fill("P1 card lunch");
  await page.getByTestId("cc-edit-amount").fill("200");
  await page.getByTestId("cc-edit-account").selectOption({ label: `New: ${accountName}` });
  await page.getByTestId("cc-edit-kind").selectOption("transfer");
  await page.getByTestId("cc-edit-kind").selectOption("expense");
  await expect(page.getByTestId("cc-edit-account").locator("option:checked")).toHaveText(`New: ${accountName}`);
  expect(await page.getByTestId("cc-edit-category").locator("option").allTextContents()).not.toContain("Salary");
  await page.getByTestId("cc-edit-save").click();
  await expect(page.getByTestId("cc-review-row").first()).toContainText("Current ₹5,000.00 → Opening ₹5,200.00");
  await expect(page.getByTestId("cc-save")).toBeEnabled();
  await page.getByTestId("cc-save").click();
  await expect(page.getByTestId("cc-receipt-saved")).toContainText("1 account");
  await expect(page.getByTestId("cc-receipt-saved")).toContainText("1 entry");

  const state = await (await request.get("/api/state")).json();
  const account = state.accounts.find((candidate: { name: string }) => candidate.name === accountName);
  expect(account).toMatchObject({
    opening_balance_minor: 520000,
    balance_minor: 500000,
    opening_date: null,
    credit_limit_minor: 1000000,
    cutoff_day: 18,
    due_day: 2,
  });
});

test("account-only receipts open the created account history", async ({ page }) => {
  const accountName = `Account-only receipt ${Date.now()}`;
  await page.goto("/");
  await page.getByTestId("cc-add-accounts").click();
  await page.getByTestId("cc-row-edit").click();
  await page.getByTestId("cc-edit-name").fill(accountName);
  await page.getByTestId("cc-edit-opening-balance").fill("1000");
  await page.getByTestId("cc-edit-save").click();
  await page.getByTestId("cc-save").click();
  await expect(page.getByTestId("cc-receipt-saved")).toContainText("1 account");
  await page.getByRole("button", { name: "View in Ledger", exact: true }).click();
  await expect(page.locator(".ledger-heading h2")).toHaveText(accountName);
  await expect(page.getByTestId("ledger-batch-banner")).toHaveCount(0);
});

test.describe("phone draft question layout", () => {
  test.use({ hasTouch: true });

  test("first-use question, account answer, and correction update one draft row", async ({
    page,
    request,
  }) => {
    const accountId = await createAccount(request, `First-use HDFC ${Date.now()}`);
    const ledgerBefore = (await (await request.get("/api/ledger")).json()).total_count as number;
    await page.setViewportSize({ width: 393, height: 510 });
    await page.goto("/");
    await expect(page.getByTestId("cc-ledger-status")).toContainText("Nothing is posted to Ledger");
    await page.getByTestId("cc-composer").fill("I spent ₹250.");
    await page.getByRole("button", { name: "Prepare draft", exact: true }).click();

    await expect(page.getByTestId("cc-question")).toContainText(
      "Which account did you pay from?",
    );
    await expect(page.getByTestId("cc-question-account").filter({ hasText: "HDFC" })).toBeVisible();
    await expect(page.getByTestId("cc-question-context")).toContainText("I spent ₹250.");
    await expect(page.getByTestId("cc-question-context")).toContainText("₹250.00");
    await expect(page.getByTestId("cc-review-row")).toHaveCount(1);
    await expect(page.getByTestId("cc-save")).toBeDisabled();
    await expect(page.getByTestId("cc-save")).toContainText("Save unavailable");

    await page.setViewportSize({ width: 1280, height: 800 });
    await expect(page.locator(".cc-save-bar")).toHaveCSS("position", "sticky");
    await page.setViewportSize({ width: 393, height: 510 });
    await page.reload();
    await page.getByTestId("cc-continue-draft").click();
    await expect(page.getByTestId("cc-question")).toContainText(
      "Which account did you pay from?",
    );
    const before = await (await request.get("/api/draft")).json();
    const rowId = before.rows[0].row_id as string;

    const reply = page.getByTestId("cc-add-details");
    await reply.fill("HDFC");
    const context = page.getByTestId("cc-question-context");
    await context.scrollIntoViewIfNeeded();
    await expect(context).toBeInViewport();
    await reply.scrollIntoViewIfNeeded();
    await expect(reply).toBeFocused();
    await expect(reply).toHaveValue("HDFC");
    await expect(reply).toBeInViewport();
    await expectPhoneQuestionActionUnobstructed(page, "cc-add-details-submit");
    if (process.env.PAISA_E2E_PHONE_SCREENSHOT) {
      await page.screenshot({ path: process.env.PAISA_E2E_PHONE_SCREENSHOT });
    }

    const discard = page.getByRole("button", { name: "Discard draft", exact: true });
    await discard.scrollIntoViewIfNeeded();
    await expect(discard).toBeEnabled();
    await expect(discard).toBeInViewport({ ratio: 1 });
    const discardBox = await discard.boundingBox();
    if (!discardBox) throw new Error("Discard layout box unavailable");
    expect(
      await page.evaluate(
        ({ x, y }) => document.elementFromPoint(x, y)?.closest("button")?.textContent?.trim(),
        { x: discardBox.x + discardBox.width / 2, y: discardBox.y + discardBox.height / 2 },
      ),
    ).toBe("Discard draft");

    await page.getByTestId("cc-question").evaluate((question) => {
      question.scrollIntoView({ block: "start" });
    });
    await reply.focus();
    await expect(reply).toBeFocused();
    const tapPoint = await expectPhoneQuestionActionUnobstructed(page, "cc-add-details-submit");
    await page.touchscreen.tap(tapPoint.x, tapPoint.y);

    await expect(page.getByTestId("cc-question")).toHaveCount(0);
    await expect(page.getByTestId("cc-review-row")).toContainText("HDFC");
    await expect(page.getByTestId("cc-review-row")).toContainText("₹250.00");
    await expect(page.getByTestId("cc-save")).toBeEnabled();
    await expect(page.getByTestId("cc-save")).toContainText("Save to Ledger");
    await expect(page.locator(".cc-save-bar")).toHaveCSS("position", "sticky");
    let current = await (await request.get("/api/draft")).json();
    expect(current.rows).toHaveLength(1);
    expect(current.rows[0]).toMatchObject({
      row_id: rowId,
      amount_minor: 25000,
      account_id: accountId,
    });
    expect((await (await request.get("/api/ledger")).json()).total_count).toBe(ledgerBefore);

    await page.setViewportSize({ width: 393, height: 852 });
    await page.getByTestId("cc-add-details").fill("Actually, make that ₹200.");
    await page.getByTestId("cc-add-details-submit").click();
    await expect(page.getByTestId("cc-review-row")).toContainText("₹200.00");
    await expect(page.getByTestId("cc-correct-request")).toBeVisible();
    current = await (await request.get("/api/draft")).json();
    expect(current.rows).toHaveLength(1);
    expect(current.rows[0]).toMatchObject({
      row_id: rowId,
      amount_minor: 20000,
      account_id: accountId,
    });
    expect((await (await request.get("/api/ledger")).json()).total_count).toBe(ledgerBefore);

    await page.getByTestId("cc-save").click();
    await expect(page.getByTestId("cc-receipt-saved")).toContainText("1 entry");
    await expect(page.getByTestId("cc-receipt-items")).toContainText("I spent");
    await expect(page.getByTestId("cc-receipt-items")).toContainText("₹200.00");
    expect((await (await request.get("/api/ledger")).json()).total_count).toBe(ledgerBefore + 1);

    await page.getByRole("button", { name: "Start another request", exact: true }).click();
    await expect(page.getByTestId("cc-composer")).toHaveValue("");
    await expect(page.getByTestId("cc-receipt")).toHaveCount(0);
    await expect(page.getByTestId("cc-question")).toHaveCount(0);
    await expect(page.getByTestId("cc-continue-draft")).toHaveCount(0);
    await expect(page.locator(".message-success")).toHaveCount(0);
  });
});

test("required account question offers Add accounts when none are eligible", async ({ page, request }) => {
  const state = await (await request.get("/api/state")).json();
  for (const account of state.accounts) {
    await request.put(`/api/accounts/${account.id}`, {
      data: { hide_from_selection: true, hide_from_reports: true },
    });
  }
  await page.goto("/");
  await page.getByTestId("cc-composer").fill("I spent ₹250.");
  await page.getByTestId("cc-prepare").click();
  await expect(page.getByTestId("cc-question")).toContainText("No eligible accounts yet.");
  await page.getByTestId("cc-question").getByRole("button", { name: "Add accounts", exact: true }).click();
  await expect(page.getByTestId("cc-question")).toHaveCount(0);
  await expect(page.getByTestId("cc-review-row")).toHaveCount(2);
  await expect(page.getByTestId("cc-save")).toBeDisabled();
});

test("target choices wait for an explicit item and retain the correction", async ({
  page,
  request,
}) => {
  const accountId = await createAccount(request, `Choice account ${Date.now()}`);
  const ledgerBefore = (await (await request.get("/api/ledger")).json()).total_count as number;
  for (const seed of [
    { row_id: "choice-lunch", name: "Lunch", amount_minor: 25000, ordinal: 1 },
    { row_id: "choice-coffee", name: "Coffee", amount_minor: 8000, ordinal: 2 },
  ]) {
    const response = await request.post("/api/draft/rows", {
      data: {
        ...draftRow({ ...seed, kind: "expense", date: localDateValue() }),
        account_id: accountId,
        manual: true,
        status: "ready",
        issues: [],
      },
    });
    expect(response.ok()).toBeTruthy();
  }
  await page.setViewportSize({ width: 393, height: 852 });
  await page.goto("/");
  await page.getByTestId("cc-continue-draft").click();
  await page.getByTestId("cc-add-details").fill("Actually, make that ₹200.");
  await page.getByTestId("cc-add-details-submit").click();

  await expect(page.getByTestId("cc-question")).toContainText("Which item should be ₹200.00?");
  await expect(page.getByTestId("cc-question-target")).toHaveCount(2);
  const questionBox = await page.getByTestId("cc-question").boundingBox();
  const actionBox = await page.getByTestId("cc-add-details-submit").boundingBox();
  const saveBox = await page.getByTestId("cc-save").boundingBox();
  expect(questionBox?.y).toBeGreaterThanOrEqual(0);
  expect((actionBox?.y ?? 0) + (actionBox?.height ?? 0)).toBeLessThanOrEqual(saveBox?.y ?? 0);
  await expect(page.getByTestId("cc-save")).toBeDisabled();
  await expect(page.getByTestId("cc-save")).toContainText("Save unavailable");
  await page.getByTestId("cc-save").evaluate((button: HTMLButtonElement) => button.click());
  let current = await (await request.get("/api/draft")).json();
  expect(current.rows.map((row: { amount_minor: number }) => row.amount_minor)).toEqual([25000, 8000]);

  await page.setViewportSize({ width: 393, height: 510 });
  const reply = page.getByTestId("cc-add-details");
  await reply.fill("the lunch one");
  await expect(reply).toBeFocused();
  await expectPhoneQuestionActionUnobstructed(page, "cc-add-details-submit");
  await expect(page.getByTestId("cc-question-target")).toHaveCount(2);
  await expect(page.getByTestId("cc-save")).toBeDisabled();
  await page.getByTestId("cc-save").evaluate((button: HTMLButtonElement) => button.click());
  current = await (await request.get("/api/draft")).json();
  expect(current.rows.map((row: { amount_minor: number }) => row.amount_minor)).toEqual([25000, 8000]);

  await page.setViewportSize({ width: 393, height: 852 });
  await page.getByTestId("cc-question-target").first().click();
  await expect(page.getByTestId("cc-question")).toHaveCount(0);
  await expect(page.getByTestId("cc-save")).toBeEnabled();
  await expect(page.locator(".cc-save-bar")).toHaveCSS("position", "sticky");
  current = await (await request.get("/api/draft")).json();
  expect(current.rows).toHaveLength(2);
  expect(current.rows.find((row: { row_id: string }) => row.row_id === "choice-lunch")).toMatchObject({
    amount_minor: 20000,
    account_id: accountId,
  });
  expect(current.rows.find((row: { row_id: string }) => row.row_id === "choice-coffee")).toMatchObject({
    amount_minor: 8000,
    account_id: accountId,
  });
  expect((await (await request.get("/api/ledger")).json()).total_count).toBe(ledgerBefore);
});

test("failed prompt retry reuses the same client id and retained text", async ({ page, request }) => {
  await createAccount(request, `Retry account ${Date.now()}`);
  const submissionIds: string[] = [];
  let attempts = 0;
  allowApiError("POST", "/api/draft/prompt", 500);
  await page.route("**/api/draft/prompt", async (route) => {
    submissionIds.push(route.request().postDataJSON().client_prompt_id);
    if (attempts++ === 0) {
      await route.fulfill({
        status: 500,
        contentType: "application/json",
        body: JSON.stringify({ error: "assistant offline" }),
      });
    } else {
      await route.continue();
    }
  });
  await page.goto("/");
  await page.getByTestId("cc-composer").fill("I spent ₹250.");
  await page.getByTestId("cc-prepare").click();
  await expect(page.locator(".cc-inline-error")).toContainText("assistant offline");
  await expect(page.getByTestId("cc-composer")).toHaveValue("I spent ₹250.");
  await page.getByRole("button", { name: "Retry Prepare draft", exact: true }).click();
  await expect(page.getByTestId("cc-question")).toBeVisible();
  expect(submissionIds).toHaveLength(2);
  expect(submissionIds[0]).toBe(submissionIds[1]);
});

test("lost prompt response after server processing retries without a duplicate draft", async ({
  page,
  request,
}) => {
  await createAccount(request, `Lost prompt account ${Date.now()}`);
  const submissionIds: string[] = [];
  let attempts = 0;
  await page.route("**/api/draft/prompt", async (route) => {
    submissionIds.push(route.request().postDataJSON().client_prompt_id);
    const serverResponse = await route.fetch();
    if (attempts++ === 0) await route.abort("failed");
    else await route.fulfill({ response: serverResponse });
  });
  await page.goto("/");
  await page.getByTestId("cc-composer").fill("I spent ₹250.");
  await page.getByTestId("cc-prepare").click();
  await expect(page.locator(".cc-inline-error")).toContainText("Could not reach Paisa");
  await expect(page.getByTestId("cc-composer")).toHaveValue("I spent ₹250.");
  await page.getByRole("button", { name: "Retry Prepare draft", exact: true }).click();
  await expect(page.getByTestId("cc-question")).toBeVisible();
  expect(submissionIds).toHaveLength(2);
  expect(submissionIds[0]).toBe(submissionIds[1]);
  const draft = await (await request.get("/api/draft")).json();
  expect(draft.rows).toHaveLength(1);
  expect(
    draft.prompts.filter(
      (prompt: { submission_id: string; role: string }) =>
        prompt.submission_id === submissionIds[0] && prompt.role === "member",
    ),
  ).toHaveLength(1);
});

test("lost save response stays unconfirmed and retries without duplicating", async ({
  page,
  request,
}) => {
  const accountId = await createAccount(request, `Save retry ${Date.now()}`);
  const ledgerBefore = (await (await request.get("/api/ledger")).json()).total_count as number;
  const response = await request.post("/api/draft/rows", {
    data: {
      ...draftRow({
        row_id: "save-retry-row",
        ordinal: 1,
        kind: "expense",
        name: "Lunch",
        amount_minor: 20000,
        date: localDateValue(),
      }),
      account_id: accountId,
      manual: true,
      status: "ready",
      issues: [],
    },
  });
  expect(response.ok()).toBeTruthy();
  let saveAttempts = 0;
  await page.route("**/api/draft/save", async (route) => {
    const serverResponse = await route.fetch();
    if (saveAttempts++ === 0) await route.abort("failed");
    else await route.fulfill({ response: serverResponse });
  });
  await page.goto("/");
  await page.getByTestId("cc-continue-draft").click();
  await page.getByTestId("cc-save").click();
  await expect(page.locator(".cc-inline-error")).toContainText("Save is unconfirmed");
  await expect(page.getByTestId("cc-receipt")).toHaveCount(0);
  await expect(page.getByTestId("cc-review-row")).toHaveCount(1);
  await page.getByRole("button", { name: "Retry Save to Ledger", exact: true }).click();
  await expect(page.getByTestId("cc-receipt-saved")).toContainText("1 entry");
  expect((await (await request.get("/api/ledger")).json()).total_count).toBe(ledgerBefore + 1);
});

test("accounts is main navigation and single-member mode hides household clutter", async ({ page, request }) => {
  const accountName = `CC accounts ${Date.now()}`;
  const accountId = await createAccount(request, accountName);
  await page.goto("/");
  await page.getByTestId("nav-accounts").click();
  await expect(page.getByTestId("nav-accounts")).toHaveAttribute("aria-current", "page");
  await expect(page.getByTestId("cc-accounts")).toBeVisible();
  await expect(page.getByTestId("cc-account-owner-select")).toHaveCount(0);
  await expect(page.getByTestId("cc-assignment-review")).toHaveCount(0);
  await expect(page.locator(".cc-account-list")).toContainText(accountName);
  await page.getByTestId(`cc-account-history-${accountId}`).click();
  await expect(page.locator(".ledger-heading h2")).toHaveText(accountName);
});
