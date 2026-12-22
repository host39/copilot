// The worker of password sign-in: stretching a password (Argon2id, about half a second) would
// freeze the page. The page terminates it after one flow.

import { type Ask, run } from "@web/auth/opaque/work";

globalThis.addEventListener("message", (event: MessageEvent<Ask>) => {
  void run(event.data).then((answer) => globalThis.postMessage(answer));
});
