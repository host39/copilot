// The link that lets the Copilot server use the programs of this computer (`programs.ts`) and the
// plugins of this device (`plugins.ts`). While Copilot is open and has some, it reads
// `GET /devices/link` like the events stream. The server says which tool server to start, the link
// starts that server's own program or plugin, writes the server's messages to it, and posts back
// what it writes. A session's replies are posted one after another, since the server takes them in
// the order they arrive. Every program ends when the link does.

import {
  type DeviceEvent,
  type DeviceReply,
  type DeviceStop,
  deviceEventSchema,
} from "@copilot/contracts";
import { ApiError, apiRequest, apiStream } from "@web/api/client";
import API from "@web/api/endpoints";
import { keepReading } from "@web/api/events";
import { fetchPlugins } from "@web/api/routes/plugins";
import { isNative, serverUrl } from "@web/config";
import { pluginHost } from "@web/devices/plugin-host";
import {
  canRunPlugins,
  followTabs,
  forgetPlugin,
  type Grant,
  listGrants,
  usable,
} from "@web/devices/plugins";
import {
  call,
  canRunPrograms,
  listPrograms,
  onServersChanged,
  setLinked,
} from "@web/devices/programs";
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

const programHost: Host = {
  async start(serverId, session, onEvent) {
    const { Channel } = await import("@tauri-apps/api/core");
    const events = new Channel<ProgramEvent>(onEvent);
    await call("start", { origin: serverUrl(), serverId, session, events });
  },
  send: (session, data) => call("send", { session, data }),
  stop: (session) => call("stop", { session }),
};

/** Runs `plugins` with their own host and everything else as a program. */
export function hostFor(plugins: ReadonlySet<string>, programs: Host, modules: Host): Host {
  const hosts = new Map<string, Host>();
  return {
    start: (serverId, session, onEvent) => {
      const host = plugins.has(serverId) ? modules : programs;
      hosts.set(session, host);
      return host.start(serverId, session, onEvent);
    },
    send: async (session, data) => hosts.get(session)?.send(session, data),
    stop: async (session) => {
      const host = hosts.get(session);
      hosts.delete(session);
      await host?.stop(session);
    },
  };
}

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

/** What this device answers for. */
type Servers = { programs: string[]; plugins: string[] };

/** The plugins allowed here, without those that were upgraded or uninstalled since. */
async function currentGrants(): Promise<Grant[]> {
  const grants = canRunPlugins() ? await listGrants() : [];
  if (grants.length === 0) return [];
  try {
    const plugins = await fetchPlugins();
    const gone = grants.filter((grant) => !plugins.some((plugin) => plugin.id === grant.pluginId));
    for (const { serverId } of gone) await forgetPlugin(serverId);
    return usable(grants, plugins);
  } catch (error) {
    // The digest is checked again before a plugin runs.
    log("warn", "web.plugins.list.failed", { reason: String(error) });
    return grants;
  }
}

async function listServers(): Promise<Servers> {
  const [programs, plugins] = await Promise.all([
    canRunPrograms() ? listPrograms() : [],
    currentGrants(),
  ]);
  return {
    programs: programs.map((program) => program.serverId),
    plugins: plugins.map((grant) => grant.serverId),
  };
}

/** Reads one link for the device's tool servers until it ends. */
async function readLink(
  { programs, plugins }: Servers,
  onOpen: () => void,
  signal: AbortSignal
): Promise<void> {
  const servers = [...programs, ...plugins];
  const host = hostFor(new Set(plugins), programHost, pluginHost());
  const sessions = relay(host, (linkId, body) =>
    apiRequest(API.deviceReplies(linkId), { method: "POST", body })
  );
  try {
    await apiStream(
      API.deviceLink(servers),
      deviceEventSchema,
      (event) => {
        sessions.handle(event);
        if (event.type !== "linked") return;
        setLinked(servers);
        onOpen();
      },
      { signal }
    );
  } finally {
    sessions.end();
    setLinked([]);
  }
}

/**
 * Keeps the link open until `signal` aborts or the session ends, and opens it again when the tool
 * servers of this device change. `onChange` hears when it opened or closed. Of several tabs of a
 * browser, one has the link.
 */
export async function runDeviceLink(signal: AbortSignal, onChange: () => void): Promise<void> {
  if (isNative()) return keepLink(signal, onChange);
  if (!canRunPlugins()) return;
  const unfollow = followTabs();
  try {
    await navigator.locks.request("copilot-device-link", { signal }, () =>
      keepLink(signal, onChange)
    );
  } catch (error) {
    if (!signal.aborted) throw error;
  } finally {
    unfollow();
  }
}

async function keepLink(signal: AbortSignal, onChange: () => void): Promise<void> {
  let round = new AbortController();
  const next = () => round.abort();
  const unsubscribe = onServersChanged(next);
  signal.addEventListener("abort", next, { once: true });
  try {
    while (!signal.aborted) {
      round = new AbortController();
      const current = round.signal;
      const servers = await listServers();
      if (servers.programs.length + servers.plugins.length === 0) {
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
            // The server may notice only now that the link is gone.
            setTimeout(onChange, 1_000);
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
