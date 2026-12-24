// The assistant closes a thread whose subject is done. It leaves the open ones, and Undo or
// Restore brings it back.

import { expect, test } from "@playwright/test";
import { signIn } from "#steps";

test("the assistant closes a thread, and it can be opened again", async ({ page }) => {
  await signIn(page);
  const say = async (text: string) => {
    await page.getByRole("textbox", { name: "Message" }).fill(text);
    await page.getByRole("button", { name: "Send" }).tap();
  };
  await say('tool start_thread {"name": "Porto Trip"}');
  const card = page.getByRole("link", { name: "Porto Trip" });
  await card.tap();
  await expect(page.getByText("Talking about")).toBeVisible();

  await say("tool close_thread {}");
  const line = page.getByText("This thread is closed.");
  await expect(line).toBeVisible();
  await page.getByRole("button", { name: "Undo" }).tap();
  await expect(line).toBeHidden();

  await page.getByRole("button", { name: "Thread Actions" }).tap();
  await page.getByRole("menuitem", { name: "Close Thread" }).tap();
  await expect(line).toBeVisible();

  await page.getByRole("link", { name: /^Back to/ }).tap();
  await expect(page.getByText('"Porto Trip" was closed.')).toBeVisible();
  await page.getByRole("button", { name: "Threads" }).tap();
  const list = page.getByRole("dialog", { name: "Threads" });
  await expect(list.getByRole("heading", { name: "Closed" })).toBeVisible();
  await expect(list.getByText(/until /)).toBeVisible();
  await list.getByRole("button", { name: "Restore" }).tap();
  await expect(list.getByRole("heading", { name: "Closed" })).toBeHidden();
  await expect(list.getByRole("link", { name: "Porto Trip" })).toBeVisible();
});
