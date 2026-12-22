// Creates an account over HTTP (OPAQUE, as the web app does it) and prints its session token, for
// the shell tests: curl has no OPAQUE client. The first account needs the setup token; later ones
// need open registration.
//
// Usage: node scripts/tests/e2e/session.mjs <server url> <username> <password> <name> [setup token]
import { client, ready } from "@serenity-kit/opaque";

const [server, username, password, displayName, setupToken] = process.argv.slice(2);
if (!server || !username || !password || !displayName) {
  throw new Error("usage: session.mjs <server url> <username> <password> <name> [setup token]");
}

async function post(step, body) {
  const response = await fetch(`${server}/api/auth/opaque/register/${step}`, {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify(body),
  });
  const text = await response.text();
  if (!response.ok) throw new Error(`register/${step}: HTTP ${response.status}: ${text}`);
  return JSON.parse(text).data;
}

await ready;
const { clientRegistrationState, registrationRequest } = client.startRegistration({ password });
const { registration, registrationResponse } = await post("start", {
  username,
  registrationRequest,
});
const { registrationRecord } = client.finishRegistration({
  clientRegistrationState,
  registrationResponse,
  password,
});
const { token } = await post("finish", {
  registration,
  displayName,
  ...(setupToken ? { setupToken } : {}),
  registrationRecord,
});
process.stdout.write(token);
