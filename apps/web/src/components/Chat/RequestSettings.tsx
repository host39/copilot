import type { ModelResponse, ReasoningLevel } from "@copilot/contracts";
import { useAnchored } from "@web/components/Popover/anchored";
import { tagMode } from "@web/components/Tags/tags";
import { lazy, Suspense, useId } from "react";
import { LuSlidersHorizontal } from "react-icons/lu";

const RequestPanel = lazy(() => import("@web/components/Chat/RequestPanel"));

type RequestSettingsProps = {
  /** The chat's (or the new chat draft's) LiteLLM tags: `null` uses the connection's. */
  tags: string[] | null;
  /** Stores a new choice (`null`, `[]`, or a list), as `PATCH /chats/{id}` takes it. */
  onChange: (tags: string[] | null) => void;
  /** The connection of the chat's model, whose tags `null` sends. */
  providerId: string | null | undefined;
  /** The chat's model, whose reasoning levels the panel offers; none without reasoning. */
  model: ModelResponse | undefined;
  /** The chat's reasoning level (`null`: the default). */
  reasoning: ReasoningLevel | null;
  onReasoning: (level: ReasoningLevel | null) => void;
  /** Tools are on for the next turn (some connections then turn reasoning off). */
  toolsOn: boolean;
  disabled?: boolean;
};

/** The button's name, with what the chat sends when it is not the connection's tags. */
export function settingsLabel(tags: readonly string[] | null): string {
  const mode = tagMode(tags);
  if (mode === "none") return "Request settings (no tags sent)";
  if (mode === "own") {
    const count = tags?.length ?? 0;
    return `Request settings (${count} thread ${count === 1 ? "tag" : "tags"})`;
  }
  return "Request Settings";
}

/**
 * The composer's request settings button (sliders) and its pop-over, like the Settings of
 * LiteLLM's playground: the chat's reasoning level and LiteLLM tags (`RequestPanel`, loaded when
 * first opened). A count on the button shows the chat's own tags, a dot that it sends none.
 */
export function RequestSettings({
  tags,
  onChange,
  providerId,
  model,
  reasoning,
  onReasoning,
  toolsOn,
  disabled,
}: RequestSettingsProps) {
  const { button, panel, open, show, hide, popover, attributes, frame } = useAnchored("start");
  const id = useId();
  const mode = tagMode(tags);
  const label = settingsLabel(tags);
  return (
    <>
      <button
        ref={button}
        type="button"
        popoverTarget={popover ? id : undefined}
        onClick={popover ? undefined : () => (open ? hide() : show())}
        disabled={disabled}
        aria-label={label}
        title={label}
        aria-expanded={open}
        className="icon-button relative"
      >
        <LuSlidersHorizontal aria-hidden className="size-[1.125rem]" />
        {mode === "own" ? (
          <span aria-hidden className="count-badge absolute -top-0.5 -right-0.5">
            {tags?.length}
          </span>
        ) : null}
        {mode === "none" ? (
          <span aria-hidden className="absolute top-1 right-1 size-2 rounded-full bg-accent" />
        ) : null}
      </button>
      <div
        ref={panel}
        id={id}
        {...attributes}
        role="dialog"
        aria-label="Request Settings"
        className={`pop-panel sm:w-80 ${frame}`}
      >
        {open ? (
          <Suspense fallback={<p className="p-3 text-sm text-muted">Loading...</p>}>
            <RequestPanel
              tags={tags}
              onChange={onChange}
              providerId={providerId}
              model={model}
              reasoning={reasoning}
              onReasoning={onReasoning}
              toolsOn={toolsOn}
              onClose={hide}
            />
          </Suspense>
        ) : null}
      </div>
    </>
  );
}
