import type {
  BuiltinTool,
  SharedToolServerResponse,
  ToolOverride,
  ToolServerResponse,
} from "@copilot/contracts";
import { Badge } from "@web/components/Badge/Badge";
import { BUILTIN, builtinOn, serverRows, setBuiltin, setServer } from "@web/components/Chat/tools";
import { ChoicePanel } from "@web/components/Dialog/ChoicePanel";
import path, { link } from "@web/routes/path";
import { type KeyboardEvent, useEffect, useId, useRef, useState } from "react";
import { LuPlug, LuPlus, LuTriangleAlert } from "react-icons/lu";
import { Link } from "react-router-dom";

/** Room the menu keeps to the window's edge. */
const EDGE_PX = 12;

/** On the side of the button with more room, so that every tool can be reached. */
function placement(button: HTMLElement): Place {
  const { top, bottom } = button.getBoundingClientRect();
  const under = window.innerHeight - bottom;
  return top >= under
    ? { side: "bottom-full mb-1", maxHeight: top - EDGE_PX }
    : { side: "top-full mt-1", maxHeight: under - EDGE_PX };
}

type Place = { side: string; maxHeight: number };

/** What a chat (or the new chat draft) chooses on top of its assistant or agent. */
export type ToolChoice = { toolOverrides: ToolOverride[]; builtinTools: BuiltinTool[] | null };

type ToolsMenuProps = {
  servers: ToolServerResponse[] | undefined;
  /** The servers shared with a regular user. */
  shared?: SharedToolServerResponse[];
  persona: { toolServerIds: string[]; builtinTools: BuiltinTool[] } | null | undefined;
  choice: ToolChoice;
  /** Stores a change; the menu shows it at once. */
  onChange: (choice: ToolChoice) => void;
  /** Tools are on but the model cannot call them. */
  warning: boolean;
  disabled?: boolean;
};

/**
 * The composer's tools button (a plug) and its menu: the tool servers and the built-in
 * tools with checkboxes, the assistant's or agent's servers checked and labeled "by default"
 * (unchecking one stores a chat override), and "Add Tool Server…" last. The button shows a
 * warning badge while the model cannot call the tools that are on.
 */
export function ToolsMenu({
  servers,
  shared,
  persona,
  choice,
  onChange,
  warning,
  disabled = false,
}: ToolsMenuProps) {
  const [open, setOpen] = useState(false);
  const [place, setPlace] = useState<Place>();
  const root = useRef<HTMLDivElement>(null);
  const button = useRef<HTMLButtonElement>(null);
  const id = useId();
  const rows = serverRows(servers, persona, choice.toolOverrides, shared);
  const builtin = builtinOn(choice.builtinTools, persona);

  useEffect(() => {
    if (!open) return;
    root.current?.querySelector<HTMLInputElement>("input")?.focus();
    const outside = (event: PointerEvent) => {
      if (!root.current?.contains(event.target as Node)) setOpen(false);
    };
    document.addEventListener("pointerdown", outside);
    return () => document.removeEventListener("pointerdown", outside);
  }, [open]);

  function keys(event: KeyboardEvent<HTMLFieldSetElement>) {
    if (event.key !== "Escape") return;
    // The menu takes the key, so Escape never also stops the answer.
    event.preventDefault();
    setOpen(false);
    button.current?.focus();
  }

  const label = warning ? "Tools (the model cannot call them)" : "Tools";
  return (
    <div ref={root} className="relative">
      <button
        ref={button}
        type="button"
        aria-label={label}
        title={label}
        aria-expanded={open}
        aria-controls={open ? id : undefined}
        disabled={disabled}
        onClick={(event) => {
          setPlace(placement(event.currentTarget));
          setOpen((value) => !value);
        }}
        className="icon-button relative"
      >
        <LuPlug aria-hidden className="size-[1.125rem]" />
        {warning ? (
          <LuTriangleAlert
            aria-hidden
            className="absolute -top-0.5 -right-0.5 size-3.5 text-warn"
          />
        ) : null}
      </button>
      {open ? (
        <ChoicePanel
          title="Tools"
          onClose={() => setOpen(false)}
          style={{ maxHeight: place?.maxHeight }}
          className={`absolute left-0 z-20 w-72 overflow-y-auto ${place?.side} max-w-[calc(100vw-2rem)] rounded-md border border-line bg-canvas p-1 shadow-sm`}
        >
          <fieldset id={id} onKeyDown={keys}>
            <legend className="sr-only">Tools</legend>
            {rows.length === 0 ? (
              <p className="px-3 py-2 text-sm text-muted">No tool servers yet.</p>
            ) : null}
            {rows.map((row) => (
              <div key={row.id}>
                <label className="flex min-h-10 cursor-pointer items-center gap-3 rounded-md px-3 text-sm hover:bg-raised">
                  <input
                    type="checkbox"
                    checked={row.on}
                    onChange={(event) =>
                      onChange({
                        ...choice,
                        toolOverrides: setServer(
                          persona,
                          choice.toolOverrides,
                          row.id,
                          event.target.checked
                        ),
                      })
                    }
                  />
                  <span className="row-label">{row.name}</span>
                  {row.review ? <span className="text-xs text-warn">Review</span> : null}
                  {row.shared ? <Badge tone="accent">Shared</Badge> : null}
                  {row.fromPersona ? <span className="text-xs text-muted">by default</span> : null}
                </label>
                {row.setup ? (
                  <p className="px-3 pb-1.5 pl-9 text-xs text-warn">
                    Needs your own credentials or sign-in.{" "}
                    <Link
                      to={link.toolServer(row.id)}
                      className="text-link"
                      onClick={() => setOpen(false)}
                    >
                      Set Up
                    </Link>
                  </p>
                ) : null}
              </div>
            ))}
            {BUILTIN.map((tool) => (
              <label
                key={tool.name}
                className="flex min-h-10 cursor-pointer items-center gap-3 rounded-md px-3 text-sm hover:bg-raised"
              >
                <input
                  type="checkbox"
                  checked={builtin.includes(tool.name)}
                  onChange={(event) =>
                    onChange({
                      ...choice,
                      builtinTools: setBuiltin(builtin, tool.name, event.target.checked),
                    })
                  }
                />
                <span className="min-w-0 flex-1">{tool.label}</span>
                <span className="text-xs text-muted">Built-in</span>
              </label>
            ))}
            <div className="my-1 h-px bg-line" />
            <Link
              to={path.toolServerNew}
              onClick={() => setOpen(false)}
              className="flex min-h-10 items-center gap-3 rounded-md px-3 text-sm hover:bg-raised"
            >
              <LuPlus aria-hidden className="text-muted" />
              Add Tool Server…
            </Link>
          </fieldset>
        </ChoicePanel>
      ) : null}
    </div>
  );
}
