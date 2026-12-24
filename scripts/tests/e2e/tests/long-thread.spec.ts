// A long thread loads in parts: it opens at its newest turns, Show Earlier Messages adds the ones
// before without moving what is being read, and an address of an old message loads up to it.

import { expect, test } from "@playwright/test";
import { signIn } from "#steps";

const TURNS = 24;

test("a long thread opens at its end and loads earlier turns", async ({ page }) => {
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
    return response;
  };
  const models = await (await call("GET", "/models")).json();
  const modelId = models.items.find((model: { remoteId: string }) =>
    model.remoteId.includes("fake-chat")
  )?.id;
  const chat = (await (await call("POST", "/chats", { modelId })).json()).data;
  for (let turn = 1; turn <= TURNS; turn += 1) {
    await (await call("POST", `/chats/${chat.id}/messages`, { text: `question ${turn}.` })).body();
  }
  const answer = (turn: number) => page.getByText(`You said: question ${turn}.`, { exact: true });

  await page.goto(`/chats/${chat.id}`);
  await expect(answer(TURNS)).toBeInViewport();
  await expect(answer(5)).toBeAttached();
  await expect(answer(4)).not.toBeAttached();

  const more = page.getByRole("button", { name: "Show Earlier Messages" });
  await more.scrollIntoViewIfNeeded();
  const before = await answer(5).boundingBox();
  await more.tap();
  await expect(answer(1)).toBeAttached();
  await expect(more).not.toBeAttached();
  const after = await answer(5).boundingBox();
  // The button's own row is gone.
  expect(Math.abs((after?.y ?? 0) - (before?.y ?? 0))).toBeLessThan(80);

  const messages = await (await call("GET", `/chats/${chat.id}/messages?before=${chat.id}`)).json();
  expect(messages).toEqual({ items: [], earlier: false });
  const all = await (await call("GET", `/chats/${chat.id}/messages`)).json();
  const rest = await (
    await call("GET", `/chats/${chat.id}/messages?before=${all.items[0].id}`)
  ).json();
  await page.goto("/");
  await page.goto(`/chats/${chat.id}#message-${rest.items[3].id}`);
  await expect(answer(2)).toBeInViewport();
  await expect(answer(TURNS)).toBeAttached();
});
