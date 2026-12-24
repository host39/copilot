import type { MemoryResponse } from "@copilot/contracts";
import { createMemory, updateMemory } from "@web/api/routes/memories";
import Button from "@web/components/Button/Button";
import { useModalBusy, useModalDirty } from "@web/components/Dialog/Modal";
import { FormAlert } from "@web/components/Form/FormAlert";
import { Select } from "@web/components/Form/Select";
import { TextArea } from "@web/components/Form/TextArea";
import {
  MEMORY_MAX_CHARS,
  memorySchema,
  useMemoriesChanged,
} from "@web/components/Memory/memories";
import { usePersonas } from "@web/hooks/usePersonas";
import { useSubmit } from "@web/hooks/useSubmit";
import { personaLabel } from "@web/routes/persona/forms";
import { useState } from "react";

/**
 * Writes a new memory, or changes the text of `memory` (where it is used stays: a memory for
 * other chats is another memory). `draft` is the text it starts with, `personaId` the persona.
 */
export default function MemoryForm({
  memory,
  draft = "",
  personaId = null,
  onDone,
}: {
  memory?: MemoryResponse;
  draft?: string;
  personaId?: string | null;
  onDone: () => void;
}) {
  const changed = useMemoriesChanged();
  const [text, setText] = useState(memory?.content ?? draft);
  const [level, setLevel] = useState(personaId ?? "");
  const personas = usePersonas(!memory);
  const form = useSubmit(
    memorySchema,
    (body) =>
      memory
        ? updateMemory(memory.id, { content: body.content })
        : createMemory({
            content: body.content,
            ...(body.personaId ? { personaId: body.personaId } : {}),
          }),
    () => {
      void changed();
      onDone();
    }
  );
  useModalBusy(form.busy);
  useModalDirty(text !== (memory?.content ?? draft) && !form.busy);

  return (
    <form
      noValidate
      className="space-y-4"
      onSubmit={(event) => {
        event.preventDefault();
        void form.submit({ content: text, personaId: level });
      }}
    >
      <FormAlert>{form.alert}</FormAlert>
      <TextArea
        label="Memory"
        name="content"
        rows={4}
        value={text}
        onChange={(event) => setText(event.target.value)}
        data-autofocus
        hint={`One fact, for example: I live in Pune. ${[...text.trim()].length} of ${MEMORY_MAX_CHARS} characters.`}
        error={form.errors.content}
      />
      {memory ? null : (
        <Select label="Used In" value={level} onChange={(event) => setLevel(event.target.value)}>
          <option value="">All Threads</option>
          {(personas.data ?? []).map((persona) => (
            <option key={persona.id} value={persona.id}>
              {personaLabel(persona)}
            </option>
          ))}
        </Select>
      )}
      <div className="flex flex-col-reverse gap-2 sm:flex-row sm:justify-end">
        <Button variant="secondary" onClick={onDone} disabled={form.busy}>
          Cancel
        </Button>
        <Button type="submit" busy={form.busy} disabled={form.wait > 0}>
          {memory ? "Save" : "Add Memory"}
        </Button>
      </div>
    </form>
  );
}
