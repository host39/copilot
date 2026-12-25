// Creates an account over HTTP, or signs in to one without a name (OPAQUE, as the web app does
// it), and prints the session token, for the shell tests: curl has no OPAQUE client. The first
// account needs the setup token; later ones need open registration.
//
// Usage: node scripts/tests/e2e/session.mjs <server url> <username> <password> [<name> [setup token]]
import { createHash } from "node:crypto";
import { client, ready } from "@serenity-kit/opaque";

const [server, username, password, displayName, setupToken] = process.argv.slice(2);
if (!server || !username || !password) {
  throw new Error("usage: session.mjs <server url> <username> <password> [<name> [setup token]]");
}

async function post(step, body) {
  const response = await fetch(`${server}/api/auth/opaque/${step}`, {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify(body),
  });
  const text = await response.text();
  if (!response.ok) throw new Error(`${step}: HTTP ${response.status}: ${text}`);
  return JSON.parse(text).data;
}

async function register() {
  const { clientRegistrationState, registrationRequest } = client.startRegistration({ password });
  const { registration, registrationResponse } = await post("register/start", {
    username,
    registrationRequest,
  });
  const { registrationRecord } = client.finishRegistration({
    clientRegistrationState,
    registrationResponse,
    password,
  });
  return post("register/finish", {
    registration,
    displayName,
    ...(setupToken ? { setupToken } : {}),
    registrationRecord,
  });
}

async function signIn() {
  const { clientLoginState, startLoginRequest } = client.startLogin({ password });
  const { login, credentialResponse } = await post("login/start", {
    username,
    credentialRequest: startLoginRequest,
  });
  const proof = client.finishLogin({
    clientLoginState,
    loginResponse: credentialResponse,
    password,
  });
  if (!proof) throw new Error("login/finish: wrong username or password");
  // Made for this server, like `bindToServer` of @rsauth/contracts.
  const value = `${new URL(server).origin}\n${proof.sessionKey}`;
  return post("login/finish", {
    login,
    credentialFinalization: proof.finishLoginRequest,
    serverProof: createHash("sha256").update(value).digest("base64url"),
  });
}

await ready;
const { token } = await (displayName ? register() : signIn());
process.stdout.write(token);
