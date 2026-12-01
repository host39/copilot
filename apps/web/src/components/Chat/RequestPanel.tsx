// The content of the composer's request settings pop-over, loaded the first time it opens: the
// chat's LiteLLM tags as a three-way choice.

import { useQuery } from "@tanstack/react-query";
import { keys } from "@web/api/routes/keys";
import { fetchProviders } from "@web/api/routes/providers";
import { TagEditor } from "@web/components/Tags/TagEditor";
import { type TagMode, tagMode, tagsLine, tagsValue } from "@web/components/Tags/tags";
import { type ReactNode, useEffect, useId, useRef, useState } from "react";
import { LuX } from "react-icons/lu";

/** The line under the choices. */
export const CHAT_TAGS_HINT =
  "Sent as x-litellm-tags with this chat's answer requests. Changes apply from the next message.";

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
    <label className="flex min-h-10 cursor-pointer items-start gap-3 rounded-md px-2 py-2 text-sm hover:bg-raised">
      <input
        type="radio"
        name={name}
        value={value}
        checked={mode === value}
        onChange={() => onPick(value)}
        className="size-4 shrink-0"
      />
      <span className="min-w-0">
        {label}
        {detail ? <span className="block text-xs break-all text-muted">{detail}</span> : null}
      </span>
    </label>
  );
}

/**
 * The chat's LiteLLM tags: "Use the connection's tags" (shown read-only), "Use these tags" (a tag
 * field, which starts from the connection's), or "Send no tags". Each change is stored at once
 * (`onChange`), and applies from the next message.
 */
export default function RequestPanel({
  tags,
  onChange,
  providerId,
  onClose,
}: {
  tags: string[] | null;
  onChange: (tags: string[] | null) => void;
  providerId: string | null | undefined;
  onClose: () => void;
}) {
  const providers = useQuery({
    queryKey: keys.providers,
    queryFn: ({ signal }) => fetchProviders(signal),
  });
  const connection = providers.data?.find((item) => item.id === providerId);
  const [mode, setMode] = useState(() => tagMode(tags));
  const [list, setList] = useState<string[]>(() => tags ?? []);
  const name = useId();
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

  const connectionTags = providers.isPending
    ? "Loading..."
    : `${connection ? `${connection.name}: ` : ""}${tagsLine(connection?.tags)}`;

  return (
    <div ref={box} className="space-y-2 p-3">
      <div className="flex items-center justify-between gap-2">
        <h2 className="text-sm font-semibold">Request settings</h2>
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
      <fieldset>
        <legend className="mb-1 text-xs font-medium text-muted uppercase">LiteLLM tags</legend>
        <Choice
          name={name}
          value="connection"
          mode={mode}
          onPick={pick}
          label="Use the connection's tags"
          detail={connectionTags}
        />
        <Choice name={name} value="own" mode={mode} onPick={pick} label="Use these tags" />
        {mode === "own" ? (
          <div className="pb-1 pl-8">
            <TagEditor
              label="Chat tags"
              hideLabel
              value={list}
              onChange={edit}
              hint={
                list.length === 0
                  ? "Without a tag this chat sends none."
                  : "Enter or a comma adds a tag."
              }
            />
          </div>
        ) : null}
        <Choice name={name} value="none" mode={mode} onPick={pick} label="Send no tags" />
      </fieldset>
      <p className="text-xs text-muted">{CHAT_TAGS_HINT}</p>
    </div>
  );
}
