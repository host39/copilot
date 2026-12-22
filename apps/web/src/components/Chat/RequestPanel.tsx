// The content of the composer's request settings pop-over, loaded the first time it opens: the
// chat's LiteLLM tags as a three-way choice.

import type { ModelResponse, ReasoningLevel } from "@copilot/contracts";
import { useQuery } from "@tanstack/react-query";
import { keys } from "@web/api/routes/keys";
import { fetchProviders } from "@web/api/routes/providers";
import { isAdmin, useUser } from "@web/auth/session";
import { fitLevel, levelLabel, reasoningLevels } from "@web/components/ModelPicker/models";
import { TagEditor } from "@web/components/Tags/TagEditor";
import { type TagMode, tagMode, tagsLine, tagsValue } from "@web/components/Tags/tags";
import { InfoTooltip } from "@web/components/Tooltip/InfoTooltip";
import { type ReactNode, useEffect, useId, useRef, useState } from "react";
import { LuX } from "react-icons/lu";

function Choice({
  name,
  value,
  mode,
  onPick,
  label,
  detail,
}: {
  name: string;
  value: TagMode;
  mode: TagMode;
  onPick: (mode: TagMode) => void;
  label: string;
  detail?: ReactNode;
}) {
  return (
    <label className="choice-card flex-col gap-0.5">
      <input
        type="radio"
        name={name}
        value={value}
        checked={mode === value}
        onChange={() => onPick(value)}
        className="sr-only"
      />
      <span className="font-medium">{label}</span>
      {detail ? <span className="text-xs break-all text-muted">{detail}</span> : null}
    </label>
  );
}

/** One reasoning level as a card, like the tag choices. */
function Level({
  name,
  level,
  model,
  current,
  onPick,
}: {
  name: string;
  level: ReasoningLevel | null;
  model: ModelResponse;
  current: ReasoningLevel | null;
  onPick: (level: ReasoningLevel | null) => void;
}) {
  return (
    <label className="choice-card">
      <input
        type="radio"
        name={name}
        value={level ?? ""}
        checked={current === level}
        onChange={() => onPick(level)}
        className="sr-only"
      />
      <span className="font-medium">{levelLabel(level, model)}</span>
    </label>
  );
}

/**
 * The chat's reasoning level (for a model that reasons) and its LiteLLM tags: "Use the Connection's Tags" (shown read-only), "Use These Tags" (a tag
 * field, which starts from the connection's), or "Send No Tags". Each change is stored at once
 * (`onChange`), and applies from the next message.
 */
export default function RequestPanel({
  tags,
  onChange,
  providerId,
  model,
  reasoning,
  onReasoning,
  toolsOn,
  onClose,
}: {
  tags: string[] | null;
  onChange: (tags: string[] | null) => void;
  providerId: string | null | undefined;
  /** The chat's model; its reasoning levels are offered, none without reasoning. */
  model: ModelResponse | undefined;
  reasoning: ReasoningLevel | null;
  onReasoning: (level: ReasoningLevel | null) => void;
  /** Tools are on for the next turn (some connections then turn reasoning off). */
  toolsOn: boolean;
  onClose: () => void;
}) {
  // Only administrators may see a connection's tags.
  const admin = isAdmin(useUser());
  const providers = useQuery({
    queryKey: keys.providers,
    queryFn: ({ signal }) => fetchProviders(signal),
    enabled: admin,
  });
  const connection = providers.data?.find((item) => item.id === providerId);
  const [mode, setMode] = useState(() => tagMode(tags));
  const [list, setList] = useState<string[]>(() => tags ?? []);
  const name = useId();
  const levels = model ? reasoningLevels(model) : [];
  const box = useRef<HTMLDivElement>(null);

  // Opening puts focus on the chosen option, so the arrows move between the three.
  useEffect(() => {
    box.current?.querySelector<HTMLInputElement>("input[type=radio]:checked")?.focus();
  }, []);

  function pick(next: TagMode) {
    setMode(next);
    if (next !== "own") {
      onChange(tagsValue(next, list));
      return;
    }
    // Own tags start from the connection's; with none yet, nothing changes until one is added.
    const start = list.length > 0 ? list : (connection?.tags ?? []);
    setList(start);
    if (start.length > 0) onChange(tagsValue("own", start));
  }

  function edit(next: string[]) {
    setList(next);
    onChange(tagsValue("own", next));
  }

  const connectionTags = !admin
    ? undefined
    : providers.isPending
      ? "Loading..."
      : `${connection ? `${connection.name}: ` : ""}${tagsLine(connection?.tags)}`;

  return (
    <div ref={box}>
      <div className="flex items-center justify-between gap-2 border-b border-line px-4 py-2.5">
        <h2 className="text-sm font-semibold">Request Settings</h2>
        <button
          type="button"
          onClick={onClose}
          aria-label="Close"
          title="Close"
          className="quiet-button"
        >
          <LuX aria-hidden />
        </button>
      </div>
      {model && levels.length > 0 ? (
        <div className="p-4 pb-0">
          <fieldset className="space-y-2">
            <legend className="mb-2 p-0 text-xs font-medium tracking-wide text-muted uppercase">
              Reasoning
            </legend>
            {toolsOn && model.reasoningOffWithTools ? (
              <p className="form-warning">
                This connection turns reasoning off while tools are on in the chat.
              </p>
            ) : null}
            <div className="grid grid-cols-2 gap-2">
              {[null, ...levels].map((level) => (
                <Level
                  key={level ?? "default"}
                  name={`${name}-reasoning`}
                  level={level}
                  model={model}
                  current={fitLevel(model, reasoning)}
                  onPick={onReasoning}
                />
              ))}
            </div>
          </fieldset>
        </div>
      ) : null}
      <div className="p-4">
        <fieldset className="space-y-2">
          <legend className="mb-2 p-0">
            <span className="flex items-center gap-1 text-xs font-medium tracking-wide text-muted uppercase">
              LiteLLM tags
              <InfoTooltip label="About LiteLLM Tags">
                <p>Under Use these tags, press Enter or type a comma to add a tag.</p>
              </InfoTooltip>
            </span>
          </legend>
          <Choice
            name={name}
            value="connection"
            mode={mode}
            onPick={pick}
            label="Use the Connection's Tags"
            detail={connectionTags}
          />
          <Choice name={name} value="own" mode={mode} onPick={pick} label="Use These Tags" />
          {mode === "own" ? (
            <div className="rounded-md border border-line bg-surface p-3">
              <TagEditor label="Chat Tags" hideLabel value={list} onChange={edit} />
            </div>
          ) : null}
          <Choice name={name} value="none" mode={mode} onPick={pick} label="Send No Tags" />
        </fieldset>
      </div>
    </div>
  );
}
