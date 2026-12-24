// The assistant starts a thread from the main one, Undo takes it back, and a later answer shows
// the card of a thread that is open.

import { expect, test } from "@playwright/test";
import { signIn } from "#steps";

test("the assistant starts a thread, with Undo, and offers it later", async ({ page }) => {
  await signIn(page);
  const field = page.getByRole("textbox", { name: "Message" });
  const say = async (text: string) => {
    await field.fill(text);
    await page.getByRole("button", { name: "Send" }).tap();
  };
  const undo = page.getByRole("button", { name: "Undo" });

  await say('tool start_thread {"name": "Lisbon Trip"}');
  await expect(undo).toBeVisible();
  await undo.tap();
  await expect(undo).toBeHidden();

  await say('tool start_thread {"name": "Lisbon Trip"}');
  await expect(undo).toBeVisible();
  await say('tool show_thread {"name": "Lisbon Trip"}');
  const cards = page.getByRole("link", { name: "Lisbon Trip" });
  await expect(cards).toHaveCount(2);
  await cards.last().tap();
  await expect(page.getByText("Talking about")).toBeVisible();
});
