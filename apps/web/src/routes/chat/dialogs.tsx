// The chat screen's instructions drawer, and what a saved chat refreshes.

import type { ChatResponse, PersonaResponse } from "@copilot/contracts";
import { useMutation, useQueryClient } from "@tanstack/react-query";
import { describeError } from "@web/api/errors";
import { saveInstructions, updateChat } from "@web/api/routes/chats";
import { keys } from "@web/api/routes/keys";
import Button from "@web/components/Button/Button";
import { useModalBusy, useModalDirty } from "@web/components/Dialog/Modal";
import { FormAlert } from "@web/components/Form/FormAlert";
import { FormNotice } from "@web/components/Form/FormNotice";
import { TextArea } from "@web/components/Form/TextArea";
import { usePersonas } from "@web/hooks/usePersonas";
import { insertInstructions } from "@web/routes/chat/settings";
import { personaLabel } from "@web/routes/persona/forms";
import { useId, useState } from "react";

/** Keeps a saved chat in the cache and refreshes the lists that show it. */
export function useChatSaved() {
  const client = useQueryClient();
  return (saved: ChatResponse) => {
    client.setQueryData(keys.chat(saved.id), saved);
    void client.invalidateQueries({ queryKey: [...keys.chats, "list"] });
  };
}

/**
 * The chat instructions drawer: the text sent after the assistant's or agent's own, Copy
 * Instructions From (a copy, not a link), and saving them to the chat's assistant or agent, which
 * appends them there and clears them here.
 */
export function InstructionsForm({
  chat,
  persona,
  onDone,
}: {
  chat: ChatResponse;
  persona: PersonaResponse | null;
  onDone: () => void;
}) {
  const saved = useChatSaved();
  const client = useQueryClient();
  const personas = usePersonas();
  const [text, setText] = useState(chat.instructions);
  const [notice, setNotice] = useState<string>();
  const id = useId();
  const changed = text.trim() !== chat.instructions;

  const save = useMutation({
    mutationFn: () => updateChat(chat.id, { instructions: text.trim() }),
    onSuccess: (result) => {
      saved(result);
      onDone();
    },
  });
  const toPersona = useMutation({
    mutationFn: async () => {
      if (changed) saved(await updateChat(chat.id, { instructions: text.trim() }));
      return saveInstructions(chat.id);
    },
    onSuccess: (updated) => {
      // The chat's instructions are now empty: read it again, without its messages.
      void client.invalidateQueries({ queryKey: keys.chat(chat.id), exact: true });
      void client.invalidateQueries({ queryKey: keys.personas });
      setText("");
      setNotice(`Added to ${updated.name}'s instructions.`);
    },
  });
  const sources = (personas.data ?? []).filter(
    (item) => item.id !== chat.personaId && item.instructions.trim() !== ""
  );
  useModalBusy(save.isPending || toPersona.isPending);
  useModalDirty(changed);
  const error = save.error ?? toPersona.error;

  return (
    <form
      noValidate
      className="space-y-4"
      onSubmit={(event) => {
        event.preventDefault();
        if (changed) save.mutate();
        else onDone();
      }}
    >
      {persona?.instructions ? (
        <details className="rounded-md border border-line bg-surface px-3 py-2 text-sm">
          <summary className="cursor-pointer font-medium">{`From ${persona.name}`}</summary>
          <p className="mt-2 whitespace-pre-wrap text-muted">{persona.instructions}</p>
        </details>
      ) : null}
      <TextArea
        label="Instructions"
        name="instructions"
        rows={10}
        value={text}
        onChange={(event) => setText(event.target.value)}
        hint={`Sent after ${persona?.name ?? "the assistant"}'s own instructions, from the next message on.`}
        className="min-h-48"
      />
      {sources.length > 0 ? (
        <div>
          <label htmlFor={id} className="field-label">
            Copy Instructions From
          </label>
          <select
            id={id}
            className="field-input"
            value=""
            onChange={(event) => {
              const source = sources.find((item) => item.id === event.target.value);
              if (source) setText(insertInstructions(text, source.instructions));
            }}
          >
            <option value="">Choose One</option>
            {sources.map((item) => (
              <option key={item.id} value={item.id}>
                {personaLabel(item)}
              </option>
            ))}
          </select>
          <p className="field-hint">Later changes there do not follow.</p>
        </div>
      ) : null}
      <FormAlert>{error ? describeError(error).message : null}</FormAlert>
      <FormNotice>{notice}</FormNotice>
      <div className="flex flex-wrap gap-2">
        <Button type="submit" busy={save.isPending} disabled={toPersona.isPending}>
          Save
        </Button>
        {persona ? (
          <Button
            variant="secondary"
            busy={toPersona.isPending}
            disabled={text.trim() === "" || save.isPending}
            onClick={() => toPersona.mutate()}
          >
            {`Save to ${persona.name}`}
          </Button>
        ) : null}
      </div>
    </form>
  );
}
