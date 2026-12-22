import { commandLine, type Place } from "@web/routes/settings/tool-server/stdio";

type ProgramPreviewProps = {
  command: string;
  args: readonly string[];
  /** The environment variable names (their values never show). */
  envNames: readonly string[];
  /** The working directory under the server's stdio folder; blank: the server's own. */
  cwd?: string;
  /** Where it runs. */
  place?: Place;
  title?: string;
};

/**
 * A stdio program exactly as it will run: the command and every argument, wrapped but never
 * shortened, with its environment variable names and working directory.
 */
export function ProgramPreview({
  command,
  args,
  envNames,
  cwd = "",
  place = "server",
  title = "The program Copilot runs",
}: ProgramPreviewProps) {
  return (
    <div className="space-y-2">
      <p className="field-label">{title}</p>
      <pre className="program-line">{commandLine(command, args)}</pre>
      <ul className="space-y-1 text-sm text-muted">
        {place === "computer" ? (
          <OnComputer envNames={envNames} />
        ) : (
          <OnServer envNames={envNames} cwd={cwd} />
        )}
      </ul>
    </div>
  );
}

function OnComputer({ envNames }: { envNames: readonly string[] }) {
  return (
    <>
      <li>
        Run directly, without a shell, as you, in your home folder: it can reach what you can.
        Quotes only show where an argument starts and ends.
      </li>
      <li>
        {envNames.length === 0
          ? "Environment: your own."
          : `Environment: your own, and ${envNames.join(", ")}.`}
      </li>
    </>
  );
}

function OnServer({ envNames, cwd }: { envNames: readonly string[]; cwd: string }) {
  return (
    <>
      <li>
        Run directly, without a shell, as the Copilot server's own user. Quotes only show where an
        argument starts and ends.
      </li>
      <li>
        {envNames.length === 0
          ? "Environment: empty (none of the server's own variables)."
          : `Environment: only ${envNames.join(", ")}.`}
      </li>
      <li>
        {cwd === ""
          ? "Working directory: its own folder under the server's stdio directory."
          : `Working directory: ${cwd} under the server's stdio directory.`}
      </li>
    </>
  );
}
