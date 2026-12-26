// A person on a phone (390x844, touch): signs in, opens and closes the drawer, opens Settings and
// Search as full-screen sheets, finds the model picker in the composer beside Send, sends a
// message and reads the streamed answer, turns on a tool server, approves the tool call on its
// card, opens an answer's details as a sheet, gives a thread its own LiteLLM tags in the request
// settings, goes back to the assistant and into the thread again, and closes a dialog the way Android's back does. scripts/tests/e2e.sh prepares the
// account, the fake model connection, and the tool server, and passes them in E2E_* variables.
//
// Android's back gesture sends the open modal <dialog> a close request; desktop Chrome sends the
// same close request for Escape, which is what the headless browser can press.

import { resolve } from "node:path";
import { expect, type Page, test } from "@playwright/test";
import { greeting, signIn } from "#steps";

/** The picture the fake model draws, to attach. */
const picture = resolve(import.meta.dirname, "../../mockllm/assets/drawing.png");

/** The page never scrolls sideways at phone width. */
async function fitsTheScreen(page: Page) {
  const overflow = await page.evaluate(
    () => document.documentElement.scrollWidth - document.documentElement.clientWidth
  );
  expect(overflow).toBeLessThanOrEqual(0);
}

/** A dialog that opens as a sheet covers the whole phone screen. */
async function fillsTheScreen(page: Page, dialog: ReturnType<Page["getByRole"]>) {
  const box = await dialog.boundingBox();
  const size = page.viewportSize();
  expect(box).not.toBeNull();
  if (!box || !size) return;
  expect(Math.round(box.x)).toBe(0);
  expect(Math.round(box.y)).toBe(0);
  expect(Math.round(box.width)).toBe(size.width);
  expect(Math.round(box.height)).toBe(size.height);
}

/** A pop-over that opens as a sheet lies along the bottom of the phone screen, full width. */
async function alongTheBottom(page: Page, panel: ReturnType<Page["getByRole"]>) {
  const box = await panel.boundingBox();
  const size = page.viewportSize();
  expect(box).not.toBeNull();
  if (!box || !size) return;
  expect(Math.round(box.x)).toBe(0);
  expect(Math.round(box.width)).toBe(size.width);
  expect(Math.abs(box.y + box.height - size.height)).toBeLessThan(2);
}

/** The model picker and Send share the composer's bottom row, inside the screen. */
async function pickerBesideSend(page: Page) {
  const picker = await page.getByRole("button", { name: /^Model:/ }).boundingBox();
  const send = await page.getByRole("button", { name: /^(Send|Stop)$/ }).boundingBox();
  const width = page.viewportSize()?.width ?? 0;
  expect(picker).not.toBeNull();
  expect(send).not.toBeNull();
  if (!picker || !send) return;
  expect(Math.abs(picker.y + picker.height / 2 - (send.y + send.height / 2))).toBeLessThan(4);
  expect(picker.x + picker.width).toBeLessThanOrEqual(send.x);
  expect(send.x + send.width).toBeLessThanOrEqual(width);
  // Touch targets stay at least 40px tall.
  expect(picker.height).toBeGreaterThanOrEqual(40);
  expect(send.height).toBeGreaterThanOrEqual(40);
}

/** The visible drawer button (the shell's, or a page's own top bar). */
function menuButton(page: Page) {
  return page.getByRole("button", { name: "Open Menu" }).filter({ visible: true }).first();
}

test("a phone signs in, chats, approves a tool call, and closes dialogs with back", async ({
  page,
}) => {
  await signIn(page);
  await expect(page.locator('meta[name="viewport"]')).toHaveAttribute(
    "content",
    /interactive-widget=resizes-content/
  );
  expect(await page.evaluate(() => matchMedia("(pointer: coarse)").matches)).toBe(true);
  await fitsTheScreen(page);
  // The app opens on the first assistant and its main thread, still empty.
  await expect(page).toHaveURL(/:\d+\/$/);
  await expect(greeting(page)).toBeVisible();

  // The sidebar is a drawer on a phone: closed until the menu button opens it, and a close
  // request (Android's back) closes it again.
  const drawer = page.locator("dialog#drawer");
  await expect(drawer).not.toBeVisible();
  await menuButton(page).tap();
  await expect(drawer).toBeVisible();
  await expect(drawer.getByRole("link", { name: "New Thread with Copilot" })).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(drawer).not.toBeVisible();

  // Settings opens from the drawer's account menu as a full-screen sheet: the sections first,
  // then one section with a back button to the list; a close request (back) closes it.
  await menuButton(page).tap();
  await drawer.getByRole("button", { name: "Account" }).tap();
  await page.getByRole("menuitem", { name: "Settings" }).tap();
  const settings = page.getByRole("dialog", { name: "Settings" });
  await expect(settings).toBeVisible();
  await expect(drawer).not.toBeVisible();
  await expect(page).toHaveURL(/\/settings$/);
  await fillsTheScreen(page, settings);
  await settings.getByRole("link", { name: "Providers" }).tap();
  await expect(page).toHaveURL(/\/settings\/providers$/);
  await expect(settings.getByRole("heading", { name: "Providers" })).toBeVisible();
  // The list makes room for the section on a phone.
  await expect(settings.getByRole("link", { name: "Tool Servers" })).not.toBeVisible();
  await fitsTheScreen(page);
  await settings.getByRole("link", { name: "Back to Settings" }).tap();
  await expect(page).toHaveURL(/\/settings$/);
  await expect(settings.getByRole("link", { name: "Tool Servers" })).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(settings).not.toBeVisible();
  await expect(greeting(page)).toBeVisible();

  // Search is a full-screen palette on a phone: the field, the results, and a Close button.
  await menuButton(page).tap();
  await drawer.getByRole("link", { name: "Search" }).tap();
  const palette = page.getByRole("dialog", { name: "Search" });
  await expect(palette).toBeVisible();
  await fillsTheScreen(page, palette);
  await expect(palette.getByRole("combobox", { name: "Search Threads" })).toBeFocused();
  await expect(palette.getByRole("option", { name: /New Thread/ })).toBeVisible();
  await palette.getByRole("button", { name: "Close" }).tap();
  await expect(palette).not.toBeVisible();
  await expect(page).not.toHaveURL(/\/search/);

  // The model picker sits in the composer, beside Send, and opens the model sheet; a close
  // request (back) closes the sheet.
  await pickerBesideSend(page);
  await page.getByRole("button", { name: /^Model:/ }).tap();
  const sheet = page.getByRole("dialog", { name: "Choose a Model" });
  await expect(sheet).toBeVisible();
  await expect(sheet.getByRole("radio").first()).toBeVisible();
  await alongTheBottom(page, sheet);
  await page.keyboard.press("Escape");
  await expect(sheet).not.toBeVisible();

  // On a touch screen Enter adds a line; the Send button sends.
  const composer = page.getByRole("textbox", { name: "Message" });
  await composer.tap();
  await composer.pressSequentially("hello");
  await composer.press("Enter");
  await composer.pressSequentially("from a phone");
  await expect(composer).toHaveValue("hello\nfrom a phone");
  await page.getByRole("button", { name: "Send" }).tap();
  await expect(page.getByText("You said: hello from a phone")).toBeVisible();
  await expect(greeting(page)).not.toBeVisible();
  await fitsTheScreen(page);
  // In the conversation the picker stays in the composer, not in the top bar.
  await pickerBesideSend(page);
  await expect(page.locator("header").getByRole("button", { name: /^Model:/ })).toHaveCount(0);

  // Back dismisses only the actions sheet and returns focus to its message.
  const more = page.getByRole("button", { name: "More Actions" });
  await more.tap();
  const actions = page.getByRole("dialog", { name: "More Actions" });
  await expect(actions.getByRole("menuitem").first()).toBeFocused();
  await alongTheBottom(page, actions);
  await page.keyboard.press("Escape");
  await expect(actions).not.toBeVisible();
  await expect(more).toBeFocused();

  // The tool server goes on for the assistant in the composer's tools menu; the call waits on its
  // approval card until the person taps Approve. The main thread never ends, so nothing can be
  // approved for all of it.
  await page.getByRole("button", { name: "Tools" }).tap();
  // The assistant stores the choice, and the box shows it once the server has it.
  const tools = page.getByRole("checkbox", { name: "Fake tools" });
  await tools.tap();
  await expect(tools).toBeChecked();
  const toolSheet = page.getByRole("dialog", { name: "Tools" });
  await alongTheBottom(page, toolSheet);
  await toolSheet.getByRole("button", { name: "Close", exact: true }).tap();
  await composer.tap();
  await composer.fill('tool echo {"text": "from the phone"}');
  await page.getByRole("button", { name: "Send" }).tap();
  const approvals = page.getByRole("region", { name: "Tool Approvals" });
  await expect(approvals).toBeVisible();
  await expect(page).toHaveTitle(/^\(!\)/);
  await expect(approvals.getByRole("button", { name: "Approve for This Thread" })).toHaveCount(0);
  await approvals.getByRole("button", { name: "Approve", exact: true }).tap();
  await expect(page.getByText("Tool said: from the phone")).toBeVisible();
  await expect(approvals).not.toBeVisible();
  await fitsTheScreen(page);

  // A written answer has a details button, and a tap on it opens how it was served as a sheet
  // along the bottom; a close request (back) closes it.
  const info = page.getByRole("button", { name: "Answer Details" }).last();
  await info.tap();
  const details = page.getByRole("dialog", { name: "Answer Details" });
  await expect(details).toBeVisible();
  await expect(details.getByText("Routing")).toBeVisible();
  await expect(details.getByText("Speed and Cost")).toBeVisible();
  // The fake is no LiteLLM proxy: no cost, and the hint says where one comes from.
  await expect(details.getByText("Not Reported")).toBeVisible();
  await alongTheBottom(page, details);
  await fitsTheScreen(page);
  await page.keyboard.press("Escape");
  await expect(details).not.toBeVisible();

  // A thread keeps one subject apart: it starts with its first message, and the tag above the
  // message field says what is talked about.
  await menuButton(page).tap();
  await drawer.getByRole("link", { name: "New Thread with Copilot" }).tap();
  await expect(drawer).not.toBeVisible();
  await expect(page.getByRole("heading", { level: 1, name: "New Thread" })).toBeVisible();
  await composer.tap();
  await composer.fill("the garden");
  await page.getByRole("button", { name: "Send" }).tap();
  await expect(page).toHaveURL(/\/chats\/[0-9a-f-]+$/);
  await expect(page.getByText("You said: the garden")).toBeVisible();
  await expect(page.getByText("Talking about: the garden")).toBeVisible();
  await fitsTheScreen(page);

  // The request settings give the thread its own LiteLLM tags; the next answer request carries
  // them (the fake's `tags` keyword answers with the x-litellm-tags header it got).
  await page.getByRole("button", { name: "Request Settings", exact: true }).tap();
  const request = page.getByRole("dialog", { name: "Request Settings" });
  await expect(request).toBeVisible();
  await alongTheBottom(page, request);
  // The radio itself is visually hidden inside its card: a person taps the card's label.
  await request.getByText("Use These Tags", { exact: true }).tap();
  await expect(request.getByRole("radio", { name: "Use These Tags" })).toBeChecked();
  const tagField = request.getByRole("textbox", { name: "Thread Tags" });
  await tagField.tap();
  await tagField.pressSequentially("no spaces");
  await tagField.press("Enter");
  await expect(request.getByRole("alert")).toContainText("may contain only ASCII letters");
  await tagField.fill("");
  await tagField.pressSequentially("phone-test");
  await tagField.press("Enter");
  await expect(request.getByRole("button", { name: "Remove phone-test" })).toBeVisible();
  await fitsTheScreen(page);
  await page.keyboard.press("Escape");
  await expect(request).not.toBeVisible();
  await expect(page.getByRole("button", { name: "Request Settings (1 Thread Tag)" })).toBeVisible();
  await composer.tap();
  await composer.fill("tags");
  await page.getByRole("button", { name: "Send" }).tap();
  await expect(page.getByText("Tags: phone-test")).toBeVisible();

  // Back closes the drawer over a thread too, and leaves the thread where it was.
  await menuButton(page).tap();
  await expect(drawer).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(drawer).not.toBeVisible();
  await expect(page).toHaveURL(/\/chats\/[0-9a-f-]+$/);
  await expect(page.getByText("Tags: phone-test")).toBeVisible();

  // The tag leads back to the assistant, where the thread is a card and in the list of threads.
  await page.getByRole("link", { name: "Back to Copilot" }).tap();
  await expect(page).toHaveURL(/\/assistants\/[0-9a-f-]+$/);
  await expect(page.getByText("Tool said: from the phone")).toBeVisible();
  await expect(page.getByRole("link", { name: "the garden" })).toBeVisible();
  await page.getByRole("button", { name: /^Threads/ }).tap();
  const threads = page.getByRole("dialog", { name: "Threads" });
  await fillsTheScreen(page, threads);
  await threads.getByRole("link", { name: "the garden" }).tap();
  await expect(threads).not.toBeVisible();
  await expect(page.getByText("Talking about: the garden")).toBeVisible();
});

// What a model gives back on a phone: a picture it draws shows in the answer and downloads, and a
// file it writes waits under the answer. The picture a person attaches shows too.
test("a phone gets a picture and a file from the model", async ({ page }) => {
  await signIn(page);
  await page.getByRole("button", { name: /^Model:/ }).tap();
  const sheet = page.getByRole("dialog", { name: "Choose a Model" });
  await sheet.getByText("Fake Artist").tap();
  await page.keyboard.press("Escape");
  await expect(sheet).not.toBeVisible();
  const composer = page.getByRole("textbox", { name: "Message" });
  const send = page.getByRole("button", { name: "Send" });

  await page.locator('input[type="file"]').first().setInputFiles(picture);
  await composer.fill("draw a hill");
  await send.tap();
  await expect(page.getByText("Tell me what to change.")).toBeVisible();
  const drawn = page.getByRole("img", { name: "image.png" });
  await expect(drawn).toBeVisible();
  await expect(page.getByRole("img", { name: "drawing.png" })).toBeVisible();
  expect(await drawn.evaluate((image: HTMLImageElement) => image.naturalWidth)).toBe(480);
  // The conversation still shows its end once the pictures made it longer.
  await expect(page.getByText("Tell me what to change.")).toBeInViewport();
  await fitsTheScreen(page);
  const download = page.waitForEvent("download");
  await page.getByRole("button", { name: "Download image.png" }).tap();
  expect((await download).suggestedFilename()).toBe("image.png");

  await composer.fill('tool create_file {"name": "notes.md", "content": "# Notes"}');
  await send.tap();
  const file = page.waitForEvent("download");
  await page.getByRole("button", { name: "notes.md" }).tap();
  expect((await file).suggestedFilename()).toBe("notes.md");
  await fitsTheScreen(page);
});

// An assistant's icon on a phone: the field opens the emoji picker as a sheet along the bottom of
// the screen, a search narrows it, a tap picks, Clear empties the field, and the assistant saves
// with the emoji the person tapped. The New Assistant dialog opens by its address.
test("a phone picks an assistant's icon from the emoji sheet", async ({ page }) => {
  await signIn(page);
  await page.goto("/assistants/new");
  const dialog = page.getByRole("dialog", { name: "New Assistant" });
  await expect(dialog).toBeVisible();
  await expect(page.locator("main")).toBeAttached();
  const icon = dialog.getByRole("button", { name: /^Icon/ });
  await expect(icon).toHaveAccessibleName("Icon none, choose one");

  await icon.tap();
  const picker = page.getByRole("dialog", { name: "Choose an Icon" });
  await expect(picker).toBeVisible();
  const box = await picker.boundingBox();
  const size = page.viewportSize();
  expect(box).not.toBeNull();
  if (box && size) {
    expect(Math.round(box.x)).toBe(0);
    expect(Math.round(box.width)).toBe(size.width);
    expect(Math.round(box.y + box.height)).toBe(size.height);
  }
  // Touch targets stay at least 40px tall.
  const option = await picker.getByRole("option").first().boundingBox();
  expect(option?.height ?? 0).toBeGreaterThanOrEqual(40);
  await fitsTheScreen(page);
  await picker.getByRole("searchbox", { name: "Search Emoji" }).tap();
  await picker.getByRole("searchbox", { name: "Search Emoji" }).fill("rocket");
  await expect(picker.getByRole("option")).toHaveCount(1);
  await picker.getByRole("option", { name: "🚀" }).tap();
  await expect(picker).not.toBeVisible();
  await expect(icon).toHaveAccessibleName("Icon 🚀");

  await dialog.getByRole("button", { name: "Clear" }).tap();
  await expect(icon).toHaveAccessibleName("Icon none, choose one");
  await icon.tap();
  await expect(picker).toBeVisible();
  await picker.getByRole("option", { name: "🌍" }).tap();
  await expect(icon).toHaveAccessibleName("Icon 🌍");

  await dialog.getByRole("textbox", { name: "Name" }).fill("Trips");
  await dialog.getByRole("button", { name: "Create Assistant" }).tap();
  await expect(page).toHaveURL(/\/assistants\/[0-9a-f-]+$/);
  await expect(page.getByRole("heading", { level: 1, name: "Trips" })).toBeVisible();
  await fitsTheScreen(page);
});

// The page a native app's tool server sign-in returns to, in the phone's browser: it offers the
// code to the app in a `copilot://` link and always shows it with a copy button. Its one
// automatic try to open the app must leave the page in place where no app takes the link (this
// browser has none), so the code stays readable.
test("the page a native sign-in returns to offers the app link and the code to copy", async ({
  context,
  page,
}) => {
  const base = new URL(process.env.E2E_BASE_URL ?? "");
  await context.grantPermissions(["clipboard-read", "clipboard-write"], { origin: base.origin });
  const server = "0196f6a4-7c1e-7d2a-9b3c-4d5e6f708100";
  const state = "ZTJlLW5hdGl2ZS1saW5rLXN0YXRl";
  const done = `/oauth/done?result=confirm&server=${server}&link=${state}#BCDF-GHJK`;
  await page.goto(done);
  await expect(page.getByRole("heading", { name: "Back to the Copilot App" })).toBeVisible();
  await expect(page.getByRole("link", { name: "Open Copilot" })).toHaveAttribute(
    "href",
    `copilot://oauth/done?server=${server}&state=${state}#BCDF-GHJK`
  );
  await expect(page.getByText("BCDF-GHJK")).toBeVisible();
  await expect(page.getByRole("button", { name: "Open the Tool Server" })).toHaveCount(0);
  await expect(page).toHaveURL(/\/oauth\/done\?/);
  await fitsTheScreen(page);

  // The same page once its one try is spent (as after a reload or Back): the code copies. The
  // try's navigation to a scheme nobody handles stays pending in the test browser and holds
  // Playwright's input there, so this half starts on a fresh page that has already tried.
  const again = await context.newPage();
  await again.addInitScript(
    (key) => sessionStorage.setItem(key, "1"),
    `copilot.sign-in.opened.${state}`
  );
  await again.goto(done);
  await expect(again.getByText("BCDF-GHJK")).toBeVisible();
  await again.getByRole("button", { name: "Copy Code" }).tap();
  await expect(again.getByRole("button", { name: "Copied" })).toBeVisible();
  expect(await again.evaluate(() => navigator.clipboard.readText())).toBe("BCDF-GHJK");
});

// A native sign-in someone else started, opened in a browser signed in to this Copilot: whoever
// starts a sign-in chooses its link state, so the link must not skip the ownership check. The
// account has no tool server with this id, so the page says the sign-in belongs to another
// account and offers neither the code nor the app link.
test("a signed-in browser shows another account's native sign-in without its code", async ({
  page,
}) => {
  await signIn(page);
  const server = "0196f6a4-7c1e-7d2a-9b3c-4d5e6f708199";
  const state = "ZTJlLW90aGVyLWFjY291bnQtc3RhdGU";
  await page.goto(`/oauth/done?result=confirm&server=${server}&link=${state}#BCDF-GHJK`);
  await expect(page.getByRole("heading", { name: "Sign-in not finished" })).toBeVisible();
  await expect(page.getByText("BCDF-GHJK")).toHaveCount(0);
  await expect(page.getByRole("link", { name: "Open Copilot" })).toHaveCount(0);
  await expect(page.locator('a[href^="copilot:"]')).toHaveCount(0);
  await expect(page).toHaveURL(/\/oauth\/done\?/);
  await fitsTheScreen(page);
});

/** A PDF with one line of text on each page. */
function pdf(lines: string[]): Buffer {
  const stream = (text: string) => `<< /Length ${text.length} >>\nstream\n${text}\nendstream`;
  const kids = lines.map((_, index) => `${4 + index * 2} 0 R`).join(" ");
  const objects = [
    "<< /Type /Catalog /Pages 2 0 R >>",
    `<< /Type /Pages /Kids [${kids}] /Count ${lines.length} /MediaBox [0 0 612 792] /Resources << /Font << /F1 3 0 R >> >> >>`,
    "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>",
    ...lines.flatMap((line, index) => [
      `<< /Type /Page /Parent 2 0 R /Contents ${5 + index * 2} 0 R >>`,
      stream(`BT /F1 12 Tf 72 720 Td (${line}) Tj ET`),
    ]),
  ];
  let file = "%PDF-1.7\n";
  const offsets = objects.map((object, index) => {
    const offset = file.length;
    file += `${index + 1} 0 obj\n${object}\nendobj\n`;
    return `${String(offset).padStart(10, "0")} 00000 n \n`;
  });
  const xref = file.length;
  const size = objects.length + 1;
  file += `xref\n0 ${size}\n0000000000 65535 f \n${offsets.join("")}`;
  file += `trailer\n<< /Size ${size} /Root 1 0 R >>\nstartxref\n${xref}\n%%EOF\n`;
  return Buffer.from(file, "latin1");
}

// A PDF on a phone: turns on Read Documents, uploads one to an assistant, waits until it is read, asks
// about it, and opens the cited passage from the number in the answer by touch and from the list
// under it by keyboard.
test("a phone asks about a PDF and opens the page an answer cites", async ({ page }) => {
  await signIn(page);
  await page.goto("/settings/features");
  for (const name of [/^Search in Files and Threads/, /^Read Documents/]) {
    const feature = page.getByRole("switch", { name });
    if (!(await feature.isChecked())) await feature.tap();
    await expect(feature).toBeChecked();
  }

  await page.goto("/assistants/new");
  const dialog = page.getByRole("dialog", { name: "New Assistant" });
  await dialog.getByRole("textbox", { name: "Name" }).fill("Machine");
  await dialog.getByRole("button", { name: "Create Assistant" }).tap();
  await expect(page.getByRole("heading", { level: 1, name: "Machine" })).toBeVisible();
  await page.getByRole("tab", { name: "Details" }).tap();
  await page.getByRole("button", { name: "Manage Files" }).tap();
  const picking = page.waitForEvent("filechooser");
  await page.getByRole("button", { name: "Upload Files" }).tap();
  await (await picking).setFiles({
    name: "manual.pdf",
    mimeType: "application/pdf",
    buffer: pdf(["Contents", "The valve closes at 80 degrees."]),
  });
  await expect(page.getByText("Ready to Search")).toBeVisible();
  // Only a file that is not in every prompt is searched.
  const include = page.getByRole("switch", { name: "Include manual.pdf in context" });
  await include.tap();
  await expect(include).not.toBeChecked();
  await fitsTheScreen(page);
  await page.keyboard.press("Escape");

  await page.getByRole("main").getByRole("link", { name: "New Thread", exact: true }).tap();
  const composer = page.getByRole("textbox", { name: "Message" });
  await composer.tap();
  await composer.fill('tool search_files {"query": "valve"}');
  await page.getByRole("button", { name: "Send" }).tap();
  await expect(page).toHaveURL(/\/chats\/[0-9a-f-]+$/);
  const sources = page.getByRole("list", { name: "Sources" });
  await expect(sources.getByRole("listitem")).toHaveCount(1);
  await expect(page.getByText("[[00000000:1]]")).toHaveCount(0);
  await fitsTheScreen(page);

  const passage = page.getByRole("dialog", { name: "manual.pdf" });
  const cited = page.getByRole("button", { name: "Source 1: manual.pdf, page 2" });
  await cited.first().tap();
  await expect(passage.getByText("Page 2")).toBeVisible();
  await expect(passage.getByText("The valve closes at 80 degrees.")).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(passage).not.toBeVisible();

  await sources.getByRole("button").focus();
  await page.keyboard.press("Enter");
  await expect(passage.getByText("The valve closes at 80 degrees.")).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(passage).not.toBeVisible();
  await expect(sources.getByRole("button")).toBeFocused();
});

test("clearing a memory filter preserves the other choice and restores focus", async ({ page }) => {
  await signIn(page);
  await page.goto("/settings/memory");
  const level = page.getByRole("combobox", { name: "Used In" });
  const source = page.getByRole("combobox", { name: "Source" });
  await level.selectOption("user");
  await source.selectOption("proposed");
  const clear = page.getByRole("button", { name: "Clear Source Filter" });
  await expect(clear).toBeVisible();
  expect((await clear.boundingBox())?.height).toBeGreaterThanOrEqual(40);
  await fitsTheScreen(page);
  await clear.tap();
  await expect(clear).not.toBeVisible();
  await expect(source).toBeFocused();
  await expect(source).toHaveValue("any");
  await expect(level).toHaveValue("user");
});
