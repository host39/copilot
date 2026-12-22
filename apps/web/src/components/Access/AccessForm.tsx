import type { ChatAccess, ChatAccessMode } from "@copilot/contracts";
import { useMutation, useQueries, useQuery, useQueryClient } from "@tanstack/react-query";
import { describeError } from "@web/api/errors";
import {
  type AccessOwner,
  accessKey,
  fetchAccess,
  resetAccess,
  saveAccess,
} from "@web/api/routes/access";
import { fetchChat } from "@web/api/routes/chats";
import { keys } from "@web/api/routes/keys";
import Button from "@web/components/Button/Button";
import { chatTitle } from "@web/components/Chats/ChatRow";
import { useChatPages } from "@web/components/Chats/pages";
import { useModalBusy } from "@web/components/Dialog/Modal";
import { FormAlert } from "@web/components/Form/FormAlert";
import { Select } from "@web/components/Form/Select";
import { QueryState } from "@web/components/Settings/QueryState";
import { useSettingsQuery } from "@web/hooks/useSwitches";
import path from "@web/routes/path";
import { useId, useState } from "react";
import { LuX } from "react-icons/lu";
import { Link } from "react-router-dom";

/** The modes in words. `project` is only for a chat or project that has one. */
export const ACCESS_LABELS: Record<ChatAccessMode, string> = {
  none: "None",
  selected: "Selected Chats",
  project: "This Project",
  account: "All Chats",
};

/** The modes to offer, each once. */
export function accessModes(inProject: boolean): ChatAccessMode[] {
  return inProject ? ["none", "selected", "project", "account"] : ["none", "selected", "account"];
}

/** Which other chats may be read: a mode, and the picked chats as chips. */
export function AccessPicker({
  value,
  onChange,
  inProject,
  self,
}: {
  value: ChatAccess;
  onChange: (value: ChatAccess) => void;
  inProject: boolean;
  /** The chat this is for, which is not offered. */
  self?: string;
}) {
  const name = useId();
  const recent = useChatPages({ scheduled: false }, value.mode === "selected");
  // Picked chats that are not on the first page are read one by one, for their titles.
  const listed = new Map(recent.chats.map((chat) => [chat.id, chatTitle(chat)]));
  const others = value.chatIds.filter((id) => recent.isSuccess && !listed.has(id));
  const found = useQueries({
    queries: others.map((id) => ({
      queryKey: keys.chat(id),
      queryFn: ({ signal }: { signal: AbortSignal }) => fetchChat(id, signal),
    })),
  });
  const title = (id: string) => {
    const chat = found[others.indexOf(id)]?.data;
    return listed.get(id) ?? (chat ? chatTitle(chat) : "Chat");
  };
  const offered = recent.chats.filter(
    (chat) => chat.id !== self && !value.chatIds.includes(chat.id)
  );

  return (
    <fieldset className="space-y-2.5">
      <legend className="field-label mb-1.5">Access to Other Chats</legend>
      <div className="segments">
        {accessModes(inProject).map((mode) => (
          <label key={mode} className="segment">
            <input
              type="radio"
              name={name}
              value={mode}
              checked={value.mode === mode}
              onChange={() => onChange({ mode, chatIds: mode === "selected" ? value.chatIds : [] })}
              className="sr-only"
            />
            {ACCESS_LABELS[mode]}
          </label>
        ))}
      </div>
      {value.mode === "selected" ? (
        <>
          <ul className="flex flex-wrap gap-1.5 empty:hidden">
            {value.chatIds.map((id) => (
              <li key={id} className="chip bg-raised pr-1 font-medium">
                <span className="truncate">{title(id)}</span>
                <button
                  type="button"
                  aria-label={`Remove ${title(id)}`}
                  className="flex size-5 items-center justify-center rounded hover:bg-line pointer-coarse:size-8"
                  onClick={() =>
                    onChange({ ...value, chatIds: value.chatIds.filter((item) => item !== id) })
                  }
                >
                  <LuX aria-hidden />
                </button>
              </li>
            ))}
          </ul>
          <Select
            label="Add Chat"
            value=""
            disabled={offered.length === 0}
            onChange={(event) =>
              onChange({ ...value, chatIds: [...value.chatIds, event.target.value] })
            }
          >
            <option value="">Choose a chat</option>
            {offered.map((chat) => (
              <option key={chat.id} value={chat.id}>
                {chatTitle(chat)}
              </option>
            ))}
          </Select>
          {recent.hasNextPage ? (
            <button
              type="button"
              className="text-link text-sm"
              disabled={recent.isFetchingNextPage}
              onClick={() => void recent.fetchNextPage()}
            >
              Load Older Chats
            </button>
          ) : null}
        </>
      ) : null}
    </fieldset>
  );
}

function Form({
  owner,
  access,
  inProject,
  onDone,
}: {
  owner: AccessOwner;
  access: ChatAccess;
  inProject: boolean;
  onDone?: () => void;
}) {
  const client = useQueryClient();
  const [value, setValue] = useState(access);
  const done = (saved: ChatAccess) => {
    client.setQueryData(accessKey(owner), saved);
    setValue(saved);
    onDone?.();
  };
  const save = useMutation({ mutationFn: () => saveAccess(owner, value), onSuccess: done });
  const reset = useMutation({ mutationFn: () => resetAccess(owner), onSuccess: done });
  const busy = save.isPending || reset.isPending;
  const failure = save.error ?? reset.error;
  useModalBusy(busy);
  return (
    <form
      className="space-y-4"
      onSubmit={(event) => {
        event.preventDefault();
        save.mutate();
      }}
    >
      <AccessPicker
        value={value}
        onChange={setValue}
        inProject={inProject}
        self={"chatId" in owner ? owner.chatId : undefined}
      />
      <FormAlert>{failure ? describeError(failure).message : null}</FormAlert>
      <div className="flex flex-wrap gap-2">
        <Button type="submit" busy={save.isPending} disabled={busy}>
          Save Access
        </Button>
        <Button
          variant="secondary"
          busy={reset.isPending}
          disabled={busy}
          onClick={() => reset.mutate()}
        >
          {"chatId" in owner && inProject ? "Use the Project's" : "Use the Default"}
        </Button>
      </div>
    </form>
  );
}

/** Which other chats a model may read from a chat, or from a project's chats. */
export default function AccessForm({
  owner,
  inProject,
  onDone,
}: {
  owner: AccessOwner;
  inProject: boolean;
  onDone?: () => void;
}) {
  const settings = useSettingsQuery().data;
  const access = useQuery({
    queryKey: accessKey(owner),
    queryFn: ({ signal }) => fetchAccess(owner, signal),
  });
  return (
    <QueryState query={access}>
      <div className="space-y-4">
        <p className="text-sm text-muted">
          Chats a model may look things up in. It reads them only when an answer needs it.
        </p>
        {settings && !settings.search ? (
          <p className="form-warning">
            Search is off for you, so no chat reads another one.{" "}
            <Link to={path.features} className="underline">
              Open Features
            </Link>
          </p>
        ) : null}
        {access.data ? (
          <Form owner={owner} access={access.data} inProject={inProject} onDone={onDone} />
        ) : null}
      </div>
    </QueryState>
  );
}
