import type { ToolServerResponse } from "@copilot/contracts";
import { useQuery, useQueryClient } from "@tanstack/react-query";
import { Badge } from "@web/components/Badge/Badge";
import Button from "@web/components/Button/Button";
import { FormAlert } from "@web/components/Form/FormAlert";
import { FormNotice } from "@web/components/Form/FormNotice";
import { Switch } from "@web/components/Form/Switch";
import { ProgramFields } from "@web/components/Settings/ProgramFields";
import { ProgramPreview } from "@web/components/Settings/ProgramPreview";
import { Section } from "@web/components/Settings/Section";
import {
  canRunPrograms,
  type LocalProgram,
  listPrograms,
  PROGRAMS_KEY,
} from "@web/devices/programs";
import { text } from "@web/forms";
import { useSubmit } from "@web/hooks/useSubmit";
import type { HeaderRow } from "@web/routes/settings/headers";
import { deviceProgramSchema, saveDeviceProgram } from "@web/routes/settings/tool-server/device";
import { programErrors } from "@web/routes/settings/tool-server/stdio";
import { useState } from "react";

type DeviceProgramProps = {
  server: ToolServerResponse;
  /** Takes the saved server. */
  store: (saved: ToolServerResponse) => void;
};

/**
 * A tool server on one of the user's computers: which one and whether it is connected, and in the
 * app on that computer the program itself. On another computer that can run programs, saving one
 * moves the server there.
 */
export function DeviceProgram({ server, store }: DeviceProgramProps) {
  const here = canRunPrograms();
  const programs = useQuery({ queryKey: PROGRAMS_KEY, queryFn: listPrograms, enabled: here });
  const program = programs.data?.find((entry) => entry.serverId === server.id);
  const device = server.device;
  if (!device) return null;

  return (
    <Section
      title="Program"
      description="The Copilot app on your computer starts this program for each thread that uses the server, and for each test, and ends it afterwards."
    >
      <div className="space-y-6">
        <p className="flex flex-wrap items-center gap-2 text-sm">
          <span className="break-words font-medium">{device.name}</span>
          {device.online ? <Badge tone="ok">Connected</Badge> : <Badge>Not Connected</Badge>}
        </p>
        {device.online ? null : (
          <p className="text-sm text-muted">
            Its tools work while the Copilot app is open and signed in on that computer.
          </p>
        )}
        {program ? (
          <ProgramPreview
            place="computer"
            command={program.command}
            args={program.args}
            envNames={program.envNames}
          />
        ) : (
          <p className="text-sm text-muted">
            The program is kept on that computer only, and can be seen and changed in the app there.
          </p>
        )}
        <FormAlert>
          {programs.error ? "The programs of this computer cannot be read." : null}
        </FormAlert>
        {here && programs.data ? (
          <ProgramForm key={server.updatedAt} server={server} program={program} store={store} />
        ) : null}
      </div>
    </Section>
  );
}

/** Changes the program on this computer; the app shows it again before it is saved. */
function ProgramForm({ server, program, store }: DeviceProgramProps & { program?: LocalProgram }) {
  const client = useQueryClient();
  const [rows, setRows] = useState<HeaderRow[]>([]);
  const [clearEnv, setClearEnv] = useState(false);
  const [notice, setNotice] = useState<string>();
  const form = useSubmit(
    deviceProgramSchema(clearEnv),
    (next) => saveDeviceProgram(server, next),
    (saved) => {
      void client.invalidateQueries({ queryKey: PROGRAMS_KEY });
      store(saved);
      setNotice("Saved. Test the server to list the tools of the new program.");
    }
  );
  const stored = program?.envNames ?? [];

  return (
    <form
      noValidate
      className="space-y-4 border-t border-line pt-4"
      onSubmit={(event) => {
        event.preventDefault();
        setNotice(undefined);
        const data = new FormData(event.currentTarget);
        void form.submit({
          command: text(data, "command"),
          args: String(data.get("args") ?? ""),
          envRows: rows,
        });
      }}
    >
      {program ? null : (
        <p className="text-sm text-muted">
          To run it on this computer instead, enter its program here.
        </p>
      )}
      <FormAlert>{form.alert}</FormAlert>
      <FormNotice>{notice}</FormNotice>
      <ProgramFields
        place="computer"
        rows={rows}
        onRows={setRows}
        errors={programErrors(form.errors)}
        defaults={program ? { command: program.command, args: program.args.join("\n") } : undefined}
        envHint={
          stored.length > 0
            ? `Stored: ${stored.join(", ")}. Variables entered here replace them all; leave this empty to keep them.`
            : undefined
        }
      />
      {stored.length > 0 ? (
        <Switch
          label="Remove the Stored Variables"
          hint="When no variables are entered above, the program gets only your own environment."
          checked={clearEnv}
          onChange={(event) => setClearEnv(event.target.checked)}
        />
      ) : null}
      <div className="flex justify-end">
        <Button type="submit" busy={form.busy} disabled={form.wait > 0}>
          {program ? "Save Program" : "Run on This Computer"}
        </Button>
      </div>
    </form>
  );
}
