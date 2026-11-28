import {
  test as base,
  expect,
  type APIRequestContext,
  type Page,
  type Request,
} from "@playwright/test";

export { expect };
export type { APIRequestContext, Page, Request };

interface ApiErrorObservation {
  method: string;
  path: string;
  status: number;
}

/** Declare a deliberately exercised browser API failure for the auto guard. */
export function allowApiError(method: string, path: string, status: number): void {
  test.info().annotations.push({
    type: "expected-api-error",
    description: JSON.stringify({ method, path, status }),
  });
}

export const test = base.extend<{ apiErrorGuard: void }>({
  apiErrorGuard: [
    async ({ page }, use) => {
      const observed: ApiErrorObservation[] = [];
      const listener = (response: import("@playwright/test").Response) => {
        const url = new URL(response.url());
        if (!url.pathname.startsWith("/api/") || response.status() < 400) return;
        observed.push({
          method: response.request().method(),
          path: url.pathname,
          status: response.status(),
        });
      };
      page.on("response", listener);
      await use();
      page.off("response", listener);

      const expected = test
        .info()
        .annotations.filter((annotation) => annotation.type === "expected-api-error")
        .map((annotation) => JSON.parse(annotation.description) as ApiErrorObservation);
      const unexpected = observed.filter(
        (error) =>
          !expected.some(
            (allowed) =>
              allowed.method === error.method &&
              allowed.path === error.path &&
              allowed.status === error.status,
          ),
      );
      expect(unexpected, "Unexpected browser API 4xx/5xx responses").toEqual([]);
    },
    { auto: true },
  ],
});
