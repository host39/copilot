// The OPAQUE client's four steps (RFC 9807, rsauth ADR-011) on `@serenity-kit/opaque` with its
// default suite, which is the server's. Its WebAssembly loads with this module, so only the
// worker imports it (and Node, where the tests run).

import { client, ready } from "@serenity-kit/opaque";

const steps = {
  startLogin: client.startLogin,
  finishLogin: client.finishLogin,
  startRegistration: client.startRegistration,
  finishRegistration: client.finishRegistration,
};

export type Steps = typeof steps;
export type StepName = keyof Steps;

/** One step to run: its name and its parameters. */
export type Ask = { [N in StepName]: { step: N; params: Parameters<Steps[N]>[0] } }[StepName];

/** What the worker answers: the step's result, or that it failed. */
export type Answer = { ok: true; result: unknown } | { ok: false };

export async function run(ask: Ask): Promise<Answer> {
  try {
    await ready;
    const step = steps[ask.step] as (params: Ask["params"]) => unknown;
    return { ok: true, result: step(ask.params) };
  } catch {
    // Never the cause: it could name what the step was given.
    return { ok: false };
  }
}
