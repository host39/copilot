// A person installs the plugin kit's example and allows it on their phone, and a chat uses it: the
// plugin runs in a worker of the page, stores a note, and reads a page of the person's own server
// with their token. The browser then forgets it.

import { expect, type Page, test } from "@playwright/test";
import { signIn } from "#steps";

const plugins = process.env.E2E_PLUGINS ?? "";

/** Asks the fake model to call a tool, approves the call, and expects its answer. */
async function callTool(page: Page, call: string, answer: string) {
  await page.getByRole("textbox", { name: "Message" }).fill(`tool ${call}`);
  await page.getByRole("button", { name: "Send" }).tap();
  const approvals = page.getByRole("region", { name: "Tool Approvals" });
  await approvals.getByRole("button", { name: "Approve", exact: true }).tap();
  await expect(page.getByText(`Tool said: ${answer}`)).toBeVisible();
}

test("a plugin runs in the browser once the person allows it there", async ({ page }) => {
  const refused: string[] = [];
  page.on("console", (message) => {
    if (message.text().includes("Content Security Policy")) refused.push(message.text());
  });
  await signIn(page);

  await page.goto("/settings/plugins/browse");
  await page.getByRole("button", { name: "Review Example" }).tap();
  const review = page.getByRole("dialog", { name: "Install Example?" });
  await expect(review.getByText("https://example.com", { exact: true })).toBeVisible();
  await expect(review.getByText("Save Note (save_note)")).toBeVisible();
  await review.getByRole("button", { name: "Install" }).tap();

  // Its tool server opens, where the person allows it on this device.
  await expect(page).toHaveURL(/\/settings\/tools\/[0-9a-f-]+$/);
  await expect(page.getByText("Not Allowed")).toBeVisible();
  await page.getByRole("button", { name: "Allow on This Device" }).tap();
  await expect(page.getByText("Enter a full address")).toBeVisible();
  await page.getByRole("textbox", { name: "The address of your pages" }).fill(`${plugins}/pages/`);
  await page.getByRole("textbox", { name: "Access Token" }).fill("opensesame");
  await page.getByRole("button", { name: "Allow on This Device" }).tap();
  await expect(page.getByText("Saved on this device.")).toBeVisible();
  await expect(page.getByText("Connected", { exact: true })).toBeVisible();

  await page.keyboard.press("Escape");
  const composer = page.getByRole("textbox", { name: "Message" });
  await composer.fill("hello");
  await page.getByRole("button", { name: "Send" }).tap();
  await expect(page.getByText("You said: hello")).toBeVisible();
  await page.getByRole("button", { name: "Tools" }).tap();
  const tools = page.getByRole("checkbox", { name: "Example" });
  await tools.tap();
  await expect(tools).toBeChecked();
  await page
    .getByRole("dialog", { name: "Tools" })
    .getByRole("button", { name: "Close", exact: true })
    .tap();
  await callTool(page, 'save_note {"text": "Water the plants."}', "Saved.");
  await callTool(page, "read_note {}", "Water the plants.");
  await callTool(page, 'read_own_page {"path": "hello"}', "Hello from your own server.");
  const chat = page.url();

  // A reload keeps the note and the address, and forgets the token.
  await page.reload();
  await callTool(page, 'read_own_page {"path": "hello"}', "Enter the token first.");
  expect(refused).toEqual([]);

  await page.goto("/settings/plugins");
  await page.getByRole("link", { name: "Open Tool Server" }).tap();
  await expect(page.getByText("The plugin needs a secret")).toBeVisible();
  await page.getByRole("button", { name: "Forget on This Device" }).tap();
  await expect(page.getByText("Not Allowed")).toBeVisible();
  await expect(page.getByText("Not Connected")).toBeVisible();

  // The chat goes on without it.
  await page.goto(chat);
  await page.getByRole("textbox", { name: "Message" }).fill("still here");
  await page.getByRole("button", { name: "Send" }).tap();
  await expect(page.getByText("You said: still here")).toBeVisible();
});
