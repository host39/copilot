import type { ApprovalMode, AuthMode, Transport } from "@copilot/contracts";
import { useQuery, useQueryClient } from "@tanstack/react-query";
import { keys } from "@web/api/routes/keys";
import { fetchCapabilities } from "@web/api/routes/tool-servers";
import Button from "@web/components/Button/Button";
import { ConfirmDialog } from "@web/components/Dialog/ConfirmDialog";
import { FormAlert } from "@web/components/Form/FormAlert";
import { TextField } from "@web/components/Form/TextField";
import { ApprovalPicker } from "@web/components/Settings/ApprovalPicker";
import { AuthPicker } from "@web/components/Settings/AuthPicker";
import { ClientFields } from "@web/components/Settings/ClientFields";
import { HeaderRows } from "@web/components/Settings/HeaderRows";
import { ProgramFields } from "@web/components/Settings/ProgramFields";
import { ProgramPreview } from "@web/components/Settings/ProgramPreview";
import { SettingsPage } from "@web/components/Settings/SettingsPage";
import { TransportPicker } from "@web/components/Settings/TransportPicker";
import { canRunPrograms } from "@web/devices/programs";
import { text } from "@web/forms";
import { useSubmit } from "@web/hooks/useSubmit";
import path, { link } from "@web/routes/path";
import type { HeaderRow } from "@web/routes/settings/headers";
import { addDeviceServer, deviceServerSchema } from "@web/routes/settings/tool-server/device";
import {
  type Added,
  type AddedState,
  addServer,
  SLUG_MAX_CHARS,
  serverSchema,
} from "@web/routes/settings/tool-server/forms";
import { environment, parseArgs, programErrors } from "@web/routes/settings/tool-server/stdio";
import { useRef, useState } from "react";
import { useNavigate } from "react-router-dom";

/** What the form holds, as `serverSchema` reads it. */
type Values = Record<string, unknown> & {
  command: string;
  args: string;
  envRows: HeaderRow[];
  cwd: string;
};

/** The kinds of server the user can add here. */
function kindsFor(stdioAllowed: boolean): Transport[] {
  const kinds: Transport[] = ["http"];
  if (stdioAllowed) kinds.push("stdio");
  if (canRunPrograms()) kinds.push("device");
  return kinds;
}

/**
 * Settings, Tool servers, Add: registers the server, tests it, and opens its page. An
 * administrator on a server that allows it may add a stdio program instead of an address; the
 * whole command shows while it is entered and again, for a confirmation, before it is saved
 * (the test right after starts it). The Linux app also adds programs on this computer; it asks for
 * the confirmation in a dialog of its own.
 */
export function AddToolServer() {
  const client = useQueryClient();
  const navigate = useNavigate();
  const formRef = useRef<HTMLFormElement>(null);
  const [transport, setTransport] = useState<Transport>("http");
  const [approval, setApproval] = useState<ApprovalMode>("ask");
  const [auth, setAuth] = useState<AuthMode>("none");
  const [rows, setRows] = useState<HeaderRow[]>([]);
  const [envRows, setEnvRows] = useState<HeaderRow[]>([]);
  const [draft, setDraft] = useState({ command: "", args: "", cwd: "" });
  const [pending, setPending] = useState<Values>();
  const capabilities = useQuery({
    queryKey: keys.capabilities,
    queryFn: ({ signal }) => fetchCapabilities(signal),
  });
  const stdioAllowed = capabilities.data?.stdioServers === true;
  const stdio = stdioAllowed && transport === "stdio";
  const device = canRunPrograms() && transport === "device";
  const place = device ? "computer" : "server";
  const kinds = kindsFor(stdioAllowed);
  const done = (added: Added) => {
    setPending(undefined);
    void client.invalidateQueries({ queryKey: keys.toolServers });
    const state: AddedState = { test: added.test, problem: added.problem };
    navigate(link.toolServer(added.server.id), { replace: true, state });
  };
  const serverForm = useSubmit(serverSchema, addServer, done);
  const deviceForm = useSubmit(deviceServerSchema, addDeviceServer, done);
  const form = device ? deviceForm : serverForm;

  const read = (element: HTMLFormElement): Values => {
    const data = new FormData(element);
    return {
      name: text(data, "name"),
      slug: text(data, "slug"),
      transport: stdio ? "stdio" : "http",
      url: text(data, "url"),
      approval,
      auth,
      bearer: text(data, "bearer"),
      rows,
      clientId: text(data, "clientId"),
      clientSecret: text(data, "clientSecret"),
      command: text(data, "command"),
      args: String(data.get("args") ?? ""),
      envRows,
      cwd: text(data, "cwd"),
    };
  };

  return (
    <SettingsPage
      title="Add Tool Server"
      back={{ to: path.toolServers, label: "Tool Servers" }}
      description="An MCP server whose tools your threads can use. Copilot tests it by listing its tools; test a server you sign in to once you are signed in."
    >
      <form
        ref={formRef}
        noValidate
        className="max-w-2xl space-y-6"
        onSubmit={(event) => {
          event.preventDefault();
          const values = read(event.currentTarget);
          if (stdio && serverSchema.safeParse(values).success) {
            setPending(values);
            return;
          }
          void form.submit(values);
        }}
      >
        <FormAlert>{form.alert}</FormAlert>
        <TextField
          label="Name"
          name="name"
          autoComplete="off"
          placeholder="GitHub"
          error={form.errors.name}
        />
        <TransportPicker value={transport} kinds={kinds} onChange={setTransport} />
        {stdio || device ? (
          <>
            <ProgramFields
              place={place}
              rows={envRows}
              onRows={setEnvRows}
              errors={programErrors(form.errors)}
              onInput={() => {
                const element = formRef.current;
                if (!element) return;
                const values = read(element);
                setDraft({ command: values.command, args: values.args, cwd: values.cwd });
              }}
            />
            <ProgramPreview
              place={place}
              command={draft.command.trim()}
              args={parseArgs(draft.args)}
              envNames={Object.keys(environment(envRows))}
              cwd={draft.cwd.trim()}
            />
          </>
        ) : (
          <>
            <TextField
              label="Server Address"
              name="url"
              type="url"
              inputMode="url"
              autoComplete="off"
              autoCapitalize="none"
              spellCheck={false}
              placeholder="https://mcp.example.com/mcp"
              error={form.errors.url}
            />
            <AuthPicker value={auth} onChange={setAuth} />
            {auth === "headers" ? (
              <>
                <TextField
                  label="Bearer Token"
                  name="bearer"
                  type="password"
                  autoComplete="off"
                  spellCheck={false}
                  hint="Sent as Authorization: Bearer. Stored encrypted; it is never shown again. Or add headers below."
                  error={form.errors.bearer}
                />
                <HeaderRows rows={rows} onChange={setRows} error={form.errors.headers} />
              </>
            ) : null}
            {auth === "oauth" ? <ClientFields error={form.errors.clientId} /> : null}
          </>
        )}
        <ApprovalPicker value={approval} onChange={setApproval} />
        <TextField
          label="Short Name (Optional)"
          name="slug"
          autoComplete="off"
          autoCapitalize="none"
          spellCheck={false}
          maxLength={SLUG_MAX_CHARS}
          hint={`Prefixes this server's tool names for the model. Up to ${SLUG_MAX_CHARS} lowercase letters or digits; taken from the name when empty.`}
          error={form.errors.slug}
        />
        <div className="flex justify-end">
          <Button type="submit" busy={form.busy} disabled={form.wait > 0}>
            {form.busy ? "Connecting" : "Add and Test"}
          </Button>
        </div>
      </form>
      <ConfirmDialog
        open={pending !== undefined}
        title="Run This Program on the Server?"
        confirm="Add and Test"
        tone="primary"
        busy={form.busy}
        error={form.alert}
        onConfirm={() => {
          if (pending) void form.submit(pending);
        }}
        onCancel={() => setPending(undefined)}
      >
        {pending ? (
          <ProgramPreview
            title="Copilot saves this program and starts it to list its tools:"
            command={pending.command.trim()}
            args={parseArgs(pending.args)}
            envNames={Object.keys(environment(pending.envRows))}
            cwd={pending.cwd.trim()}
          />
        ) : null}
      </ConfirmDialog>
    </SettingsPage>
  );
}
