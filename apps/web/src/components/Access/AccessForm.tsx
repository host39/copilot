import type { ChatAccess, ChatAccessMode } from "@copilot/contracts";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { describeError } from "@web/api/errors";
import {
  type AccessOwner,
  accessKey,
  fetchAccess,
  resetAccess,
  saveAccess,
} from "@web/api/routes/access";
import Button from "@web/components/Button/Button";
import { ChatPicks } from "@web/components/Chats/ChatPicks";
import { useModalBusy } from "@web/components/Dialog/Modal";
import { FormAlert } from "@web/components/Form/FormAlert";
import { QueryState } from "@web/components/Settings/QueryState";
import { useSettingsQuery } from "@web/hooks/useSwitches";
import path from "@web/routes/path";
import { useId, useState } from "react";
import { Link } from "react-router-dom";

/** The modes in words. `persona` is the chats of the same assistant or agent. */
export const ACCESS_LABELS: Record<ChatAccessMode, string> = {
  none: "None",
  selected: "Selected Threads",
  persona: "Its Own Threads",
  account: "All Threads",
};

const MODES: ChatAccessMode[] = ["none", "selected", "persona", "account"];

/** Which other chats may be read: a mode, and the picked chats as chips. */
export function AccessPicker({
  value,
  onChange,
  self,
}: {
  value: ChatAccess;
  onChange: (value: ChatAccess) => void;
  /** The chat this is for, which is not offered. */
  self?: string;
}) {
  const name = useId();
  return (
    <fieldset className="space-y-2.5">
      <legend className="field-label mb-1.5">Access to Other Threads</legend>
      <div className="segments">
        {MODES.map((mode) => (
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
        <ChatPicks
          value={value.chatIds}
          onChange={(chatIds) => onChange({ ...value, chatIds })}
          self={self}
        />
      ) : null}
    </fieldset>
  );
}

function Form({
  owner,
  access,
  onDone,
}: {
  owner: AccessOwner;
  access: ChatAccess;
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
          Use the Default
        </Button>
      </div>
    </form>
  );
}

/** Which other chats a model may read from a chat, or from an assistant's or agent's chats. */
export default function AccessForm({ owner, onDone }: { owner: AccessOwner; onDone?: () => void }) {
  const settings = useSettingsQuery().data;
  const access = useQuery({
    queryKey: accessKey(owner),
    queryFn: ({ signal }) => fetchAccess(owner, signal),
  });
  return (
    <QueryState query={access}>
      <div className="space-y-4">
        <p className="text-sm text-muted">
          Threads a model may look things up in. It reads them only when an answer needs it.
        </p>
        {settings && !settings.search ? (
          <p className="form-warning">
            Search is off for you, so no chat reads another one.{" "}
            <Link to={path.features} className="underline">
              Open Features
            </Link>
          </p>
        ) : null}
        {access.data ? <Form owner={owner} access={access.data} onDone={onDone} /> : null}
      </div>
    </QueryState>
  );
}
