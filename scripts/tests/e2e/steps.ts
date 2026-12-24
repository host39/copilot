// What the browser tests share: the account that scripts/tests/e2e.sh prepared.

import { expect, type Page } from "@playwright/test";

const username = process.env.E2E_USERNAME ?? "";
const password = process.env.E2E_PASSWORD ?? "";
if (!process.env.E2E_BASE_URL || !username || !password)
  throw new Error("Run through scripts/tests/e2e.sh, which sets E2E_BASE_URL and the account");

/** The empty main thread's greeting ("Good Evening, Ada"). */
export function greeting(page: Page) {
  return page.getByRole("heading", { level: 1, name: /^Good (Morning|Afternoon|Evening)/ });
}

export async function signIn(page: Page) {
  await page.goto("/");
  await expect(page).toHaveURL(/\/login/);
  await page.getByRole("textbox", { name: "Username" }).fill(username);
  await page.getByRole("textbox", { name: "Password" }).fill(password);
  await page.getByRole("button", { name: "Sign In" }).tap();
  await expect(page.getByRole("textbox", { name: "Message" })).toBeVisible();
}
