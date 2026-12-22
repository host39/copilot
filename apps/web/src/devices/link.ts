// The link that lets the Copilot server use the programs of this computer (`programs.ts`). While
// the app is open and has programs, it reads `GET /devices/link` like the events stream. The
// server says which tool server to start, the link starts that server's own program, writes the
// server's messages to it, and posts back what it writes. A session's replies are posted one after
// another, since the server takes them in the order they arrive. Every program ends when the link
// does.

import {
  type DeviceEvent,
  type DeviceReply,
  type DeviceStop,
  deviceEventSchema,
} from "@copilot/contracts";
import { ApiError, apiRequest, apiStream } from "@web/api/client";
import API from "@web/api/endpoints";
import { keepReading } from "@web/api/events";
import { serverUrl } from "@web/config";
import { call, listPrograms, onProgramsChanged, setLinked } from "@web/devices/programs";
import { log } from "@web/logging";

/** What a running program tells the page (`Event` in the app). */
export type ProgramEvent =
  { type: "message"; data: string } | { type: "closed"; reason: DeviceStop };

/** The app's side of a session, behind an interface so tests need no app. */
export type Host = {
  /** Starts the program; rejects with a `DeviceStop` when it cannot. */
  start(
    serverId: string,
    session: string,
    onEvent: (event: ProgramEvent) => void
  ): Promise<unknown>;
  send(session: string, data: string): Promise<unknown>;
  stop(session: string): Promise<unknown>;
};

const app: Host = {
  async start(serverId, session, onEvent) {
    const { Channel } = await import("@tauri-apps/api/core");
    const events = new Channel<ProgramEvent>(onEvent);
    await call("start", { origin: serverUrl(), serverId, session, events });
  },
  send: (session, data) => call("send", { session, data }),
  stop: (session) => call("stop", { session }),
};

const STOPS: readonly unknown[] = ["unknown", "not_found", "not_started", "exited"];

function stopReason(error: unknown): DeviceStop {
  return STOPS.includes(error) ? (error as DeviceStop) : "not_started";
}

type Session = {
  /** What the program is being told, in order; starts with its start. */
  input: Promise<unknown>;
  /** What is being posted, in order. */
  output: Promise<void>;
};

/**
 * Follows one link's events: starts, feeds, and stops programs through `host` and sends their
 * replies with `post`. `end` stops them all.
 */
export function relay(host: Host, post: (linkId: string, reply: DeviceReply) => Promise<unknown>) {
  const sessions = new Map<string, Session>();
  let linkId = "";

  const stop = (id: string) => {
    const session = sessions.get(id);
    if (!session) return;
    sessions.delete(id);
    // After its start, or the app would not know it yet.
    session.input = session.input
      .then(() => host.stop(id))
      .catch((error: unknown) => {
        log("warn", "web.devices.stop.failed", { reason: String(error) });
      });
  };

  const reply = (id: string, body: DeviceReply) => {
    const session = sessions.get(id);
    if (!session) return;
    session.output = session.output.then(async () => {
      if (sessions.get(id) !== session) return;
      try {
        await post(linkId, body);
      } catch (error) {
        // The server is done with the session, or lost a line of it: either way it is over.
        if (!(error instanceof ApiError && error.status === 404)) {
          log("warn", "web.devices.reply.failed", { reason: String(error) });
        }
        stop(id);
        return;
      }
      if (body.type === "closed") sessions.delete(id);
    });
  };

  const open = (id: string, serverId: string) => {
    const started = host.start(serverId, id, (event) => {
      reply(
        id,
        event.type === "message"
          ? { type: "message", sessionId: id, data: event.data }
          : { type: "closed", sessionId: id, reason: event.reason }
      );
    });
    sessions.set(id, {
      output: Promise.resolve(),
      input: started.catch((error: unknown) => {
        reply(id, { type: "closed", sessionId: id, reason: stopReason(error) });
      }),
    });
  };

  return {
    handle(event: DeviceEvent): void {
      switch (event.type) {
        case "linked":
          linkId = event.linkId;
          return;
        case "open":
          open(event.sessionId, event.serverId);
          return;
        case "message": {
          const session = sessions.get(event.sessionId);
          if (!session) return;
          session.input = session.input
            .then(() => host.send(event.sessionId, event.data))
            .catch((error: unknown) => {
              log("warn", "web.devices.send.failed", { reason: String(error) });
            });
          return;
        }
        case "close":
          stop(event.sessionId);
      }
    },
    end(): void {
      for (const id of [...sessions.keys()]) stop(id);
    },
  };
}

/** Reads one link for `servers` until it ends. */
async function readLink(
  servers: readonly string[],
  onOpen: () => void,
  signal: AbortSignal
): Promise<void> {
  const programs = relay(app, (linkId, body) =>
    apiRequest(API.deviceReplies(linkId), { method: "POST", body })
  );
  try {
    await apiStream(
      API.deviceLink(servers),
      deviceEventSchema,
      (event) => {
        programs.handle(event);
        if (event.type !== "linked") return;
        setLinked(servers);
        onOpen();
      },
      { signal }
    );
  } finally {
    programs.end();
    setLinked([]);
  }
}

/**
 * Keeps the link open until `signal` aborts or the session ends, and opens it again when the saved
 * programs change. `onChange` hears when it opened or closed.
 */
export async function runDeviceLink(signal: AbortSignal, onChange: () => void): Promise<void> {
  let round = new AbortController();
  const next = () => round.abort();
  const unsubscribe = onProgramsChanged(next);
  signal.addEventListener("abort", next, { once: true });
  try {
    while (!signal.aborted) {
      round = new AbortController();
      const current = round.signal;
      const servers = (await listPrograms()).map((program) => program.serverId);
      if (servers.length === 0) {
        await new Promise<void>((resolve) => {
          if (signal.aborted || current.aborted) resolve();
          else current.addEventListener("abort", () => resolve(), { once: true });
        });
        continue;
      }
      if (signal.aborted) return;
      await keepReading({
        signal: current,
        onOpen: onChange,
        read: async (opened, reading) => {
          try {
            await readLink(servers, opened, reading);
          } finally {
            onChange();
          }
        },
      });
      // Ended by itself: the session is over.
      if (!current.aborted) return;
    }
  } finally {
    unsubscribe();
    signal.removeEventListener("abort", next);
  }
}
