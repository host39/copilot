import { TextArea } from "@web/components/Form/TextArea";
import { TextField } from "@web/components/Form/TextField";
import { HeaderRows } from "@web/components/Settings/HeaderRows";
import type { HeaderRow } from "@web/routes/settings/headers";
import type { Place } from "@web/routes/settings/tool-server/stdio";

type ProgramFieldsProps = {
  /** Where it runs: a program on the user's computer is looked up in PATH and has no directory. */
  place?: Place;
  rows: HeaderRow[];
  onRows: (rows: HeaderRow[]) => void;
  /** Field errors by name (`command`, `args`, `env`, `cwd`). */
  errors: Partial<Record<string, string>>;
  /** Called on every change, so a preview can follow the fields. */
  onInput?: () => void;
  defaults?: { command: string; args: string; cwd?: string };
  /** The hint of the variables when some are stored already. */
  envHint?: string;
};

/** A stdio program: its path, its arguments, its environment, its directory. */
export function ProgramFields({
  place = "server",
  rows,
  onRows,
  errors,
  onInput,
  defaults,
  envHint,
}: ProgramFieldsProps) {
  const local = place === "computer";
  return (
    <div className="space-y-4" onInput={onInput}>
      <TextField
        label="Program"
        name="command"
        autoComplete="off"
        autoCapitalize="none"
        spellCheck={false}
        placeholder={local ? "npx" : "/usr/local/bin/my-mcp-server"}
        defaultValue={defaults?.command}
        hint={
          local
            ? "Its name, or its path on this computer. The app asks you to allow the whole command before it is saved."
            : "Its absolute path on the Copilot server. It starts without PATH, so a bare name like npx is not looked up."
        }
        error={errors.command}
      />
      <TextArea
        label="Arguments (Optional)"
        name="args"
        autoComplete="off"
        autoCapitalize="none"
        spellCheck={false}
        rows={3}
        placeholder={local ? "-y\nmy-mcp-server" : "--root\n/srv/data"}
        defaultValue={defaults?.args}
        hint="One argument per line, passed exactly as written. Nothing is expanded or split."
        error={errors.args}
      />
      <HeaderRows
        kind="variables"
        rows={rows}
        onChange={(next) => {
          onRows(next);
          onInput?.();
        }}
        error={errors.env}
        hint={
          envHint ??
          (local
            ? "Added to your own environment, such as an API key the program needs. Kept on this computer; values are never shown again."
            : undefined)
        }
      />
      {local ? null : (
        <TextField
          label="Working Directory (Optional)"
          name="cwd"
          autoComplete="off"
          autoCapitalize="none"
          spellCheck={false}
          placeholder="github"
          defaultValue={defaults?.cwd}
          hint="A folder inside the server's stdio directory (MCP_STDIO_DIR), made when the program first starts. Empty: a folder of its own."
          error={errors.cwd}
        />
      )}
    </div>
  );
}
