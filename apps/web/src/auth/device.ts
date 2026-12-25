// What a server knows this device by after a sign-in with a password. Attempts that send it have a
// lockout of their own, so a stranger who guesses cannot lock the person out here. It opens nothing
// by itself, and it stays after signing out.

import { serverOrigin } from "@web/config";
import { readItem, writeItem } from "@web/storage";

const key = (username: string) => `copilot.device:${serverOrigin()}:${username.toLowerCase()}`;

export const readDevice = (username: string) => readItem(key(username)) ?? undefined;
export const saveDevice = (username: string, device: string) => writeItem(key(username), device);
