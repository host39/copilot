// A tool server on this computer (the Linux app): the Copilot server gets its name and this
// computer's, the program stays here (`@web/devices/programs`). The app asks the user before it
// saves a program, and a new server whose program they refuse is deleted again.

import type { CreateToolServerRequest, ToolServerResponse } from "@copilot/contracts";
import { LocalError } from "@web/api/errors";
import { createToolServer, deleteToolServer, updateToolServer } from "@web/api/routes/tool-servers";
import { computerName, type ProgramToSave, saveProgram, whenLinked } from "@web/devices/programs";
import type { HeaderRow } from "@web/routes/settings/headers";
import { type Added, commonFields, firstTest } from "@web/routes/settings/tool-server/forms";
import { environment, parseArgs, programProblem } from "@web/routes/settings/tool-server/stdio";
import { z } from "zod";

/** What the user reads after refusing the app's dialog. */
export const REFUSED = "The program was not allowed, so nothing was saved.";

const programFields = {
  command: z.string(),
  args: z.string(),
  envRows: z.array(z.custom<HeaderRow>()),
};

type ProgramForm = z.output<z.ZodObject<typeof programFields>>;

function checkProgram(input: ProgramForm, context: z.RefinementCtx): void {
  const problem = programProblem({ ...input, rows: input.envRows, cwd: "" }, "computer");
  if (problem) {
    context.addIssue({ code: "custom", path: [problem.field], message: problem.message });
  }
}

type Program = Pick<ProgramToSave, "command" | "args" | "env">;

/** The add form of a program on this computer. */
export const deviceServerSchema = z
  .object({ ...commonFields, ...programFields })
  .superRefine(checkProgram)
  .transform((input) => ({
    server: {
      name: input.name,
      approval: input.approval,
      headers: {},
      ...(input.slug ? { slug: input.slug } : {}),
    } satisfies CreateToolServerRequest,
    program: {
      command: input.command.trim(),
      args: parseArgs(input.args),
      env: environment(input.envRows),
    } satisfies Program,
  }));

/** Adds the server, saves its program here, and tests it once the server can reach it. */
export async function addDeviceServer({
  server: fields,
  program,
}: z.output<typeof deviceServerSchema>): Promise<Added> {
  const body = { ...fields, transport: "device" as const, device: await computerName() };
  const server = await createToolServer(body);
  let saved = false;
  try {
    saved = await saveProgram({ ...program, serverId: server.id, name: server.name });
  } finally {
    if (!saved) await deleteToolServer(server.id);
  }
  if (!saved) throw new LocalError(REFUSED);
  await whenLinked(server.id);
  return firstTest(server);
}

/**
 * The Program form of a server: variables only when some are entered (they replace every stored
 * one) or `clearEnv` is set.
 */
export function deviceProgramSchema(clearEnv: boolean) {
  return z
    .object(programFields)
    .superRefine(checkProgram)
    .transform((input): Program => {
      const env = environment(input.envRows);
      return {
        command: input.command.trim(),
        args: parseArgs(input.args),
        ...(clearEnv || Object.keys(env).length > 0 ? { env } : {}),
      };
    });
}

/**
 * Saves the server's program on this computer. Naming the computer again also marks the tools for
 * a review, since another program may answer now.
 */
export async function saveDeviceProgram(
  server: ToolServerResponse,
  program: Program
): Promise<ToolServerResponse> {
  if (!(await saveProgram({ ...program, serverId: server.id, name: server.name }))) {
    throw new LocalError(REFUSED);
  }
  return updateToolServer(server.id, { device: await computerName() });
}
