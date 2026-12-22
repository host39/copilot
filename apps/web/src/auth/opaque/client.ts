// The page's side of password sign-in: the password goes to a worker of this page and never to
// the server, which gets only OPAQUE messages.

import type { Answer, Ask, StepName, Steps } from "@web/auth/opaque/work";
import { log } from "@web/logging";

/** Runs one OPAQUE step. */
export type Step = <N extends StepName>(
  step: N,
  params: Parameters<Steps[N]>[0]
) => Promise<ReturnType<Steps[N]>>;

type Link = { ask: (ask: Ask) => Promise<Answer>; close: () => void };

function openWorker(): Link {
  // Rsbuild finds the worker's entry in this literal `new URL(..., import.meta.url)`.
  const worker = new Worker(new URL("@web/auth/opaque/worker.ts", import.meta.url), {
    type: "module",
    name: "opaque",
  });
  const ask = (message: Ask) =>
    new Promise<Answer>((resolve) => {
      worker.onmessage = (event: MessageEvent<Answer>) => resolve(event.data);
      worker.onerror = () => resolve({ ok: false });
      worker.postMessage(message);
    });
  return { ask, close: () => worker.terminate() };
}

/** Node has no `Worker`: the tests run the steps on this thread. */
async function openHere(): Promise<Link> {
  const { run } = await import("@web/auth/opaque/work");
  return { ask: run, close: () => undefined };
}

/** Runs a flow with a worker of its own, which ends with it (and forgets the password). */
export async function withOpaque<R>(flow: (step: Step) => Promise<R>): Promise<R> {
  const link = typeof Worker === "undefined" ? await openHere() : openWorker();
  const step = async (name: StepName, params: unknown) => {
    const answer = await link.ask({ step: name, params } as Ask);
    if (!answer.ok) {
      log("error", "web.auth.opaque.failed", { step: name });
      throw new Error("web.auth.opaque.failed");
    }
    return answer.result;
  };
  try {
    return await flow(step as Step);
  } finally {
    link.close();
  }
}
