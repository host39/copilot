// A schedule's run works in a chat of its own, and its answer arrives in the open main thread.

import { expect, test } from "@playwright/test";
import { signIn } from "#steps";

test("a scheduled run reports in the main thread", async ({ page }) => {
  const signed = page.waitForRequest((request) => "authorization" in request.headers());
  await signIn(page);
  const { authorization = "" } = (await signed).headers();
  const call = async (method: string, url: string, data?: object) => {
    const response = await page.request.fetch(`/api${url}`, {
      method,
      data,
      headers: { authorization },
    });
    expect(response.ok()).toBe(true);
    return await response.json();
  };
  const models = await call("GET", "/models");
  const modelId = models.items.find((model: { remoteId: string }) =>
    model.remoteId.includes("fake-chat")
  )?.id;
  const run = async (prompt: string) => {
    const rule = { cron: "0 9 1 1 *", timezone: "UTC" };
    const schedule = await call("POST", "/schedules", { name: "Rain", prompt, modelId, ...rule });
    return (await call("POST", `/schedules/${schedule.data.id}/run`)).data.chatId;
  };

  const personas = await call("GET", "/personas");
  const home = personas.items.find((persona: { privileged: boolean }) => persona.privileged).id;
  await page.goto(`/assistants/${home}`);
  const chat = await run("take an umbrella.");
  const report = page.getByRole("region", { name: /^Report: Rain/ });
  await expect(report).toContainText("You said: take an umbrella.");
  await report.getByRole("link", { name: "Show Run" }).tap();
  await expect(page).toHaveURL(new RegExp(`/chats/${chat}$`));
});
