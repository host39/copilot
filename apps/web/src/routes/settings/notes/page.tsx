import type { NoteResponse } from "@copilot/contracts";
import {
  keepPreviousData,
  useInfiniteQuery,
  useMutation,
  useQueryClient,
} from "@tanstack/react-query";
import { describeError } from "@web/api/errors";
import { keys } from "@web/api/routes/keys";
import { correctNote, deleteNote, fetchNotes } from "@web/api/routes/notes";
import { Badge } from "@web/components/Badge/Badge";
import Button from "@web/components/Button/Button";
import { Markdown } from "@web/components/Chat/Markdown";
import { ConfirmDialog } from "@web/components/Dialog/ConfirmDialog";
import { Modal, useModalBusy, useModalDirty } from "@web/components/Dialog/Modal";
import { FormAlert } from "@web/components/Form/FormAlert";
import { TextArea } from "@web/components/Form/TextArea";
import { QueryState } from "@web/components/Settings/QueryState";
import { SettingsPage } from "@web/components/Settings/SettingsPage";
import { useDebounced } from "@web/hooks/useDebounced";
import { useSubmit } from "@web/hooks/useSubmit";
import { link } from "@web/routes/path";
import { date } from "@web/routes/settings/format";
import { useState } from "react";
import { LuPencil, LuTrash2 } from "react-icons/lu";
import { Link } from "react-router-dom";
import { z } from "zod";

/** Core's `NOTE_MAX_CHARS`. */
export const NOTE_MAX_CHARS = 8000;

export const noteSchema = z.object({
  content: z
    .string()
    .trim()
    .min(1, "Write what to keep, or delete the note.")
    .refine(
      (value) => [...value].length <= NOTE_MAX_CHARS,
      `A note has at most ${NOTE_MAX_CHARS.toLocaleString("en")} characters.`
    ),
});

/** The days a note covers: one date, or the first and the last. */
export function noteDates(note: Pick<NoteResponse, "startsAt" | "endsAt">): string {
  const [first, last] = [date(note.startsAt), date(note.endsAt)];
  return first === last ? first : `${first} to ${last}`;
}

/** One note: the chat and the days it is about, its text, and the ways to change it. */
export function NoteItem({
  note,
  onEdit,
  onDelete,
}: {
  note: NoteResponse;
  onEdit: () => void;
  onDelete: () => void;
}) {
  const name = `the note of ${noteDates(note)} from ${note.chatTitle}`;
  return (
    <li className="space-y-2 py-3 text-sm">
      <div className="flex items-start gap-3">
        <div className="min-w-0 flex-1">
          {note.chatEnded ? (
            <p className="truncate font-medium">{note.chatTitle}</p>
          ) : (
            <Link to={link.chat(note.chatId)} className="text-link block truncate font-medium">
              {note.chatTitle}
            </Link>
          )}
          <p className="mt-1 flex flex-wrap items-center gap-2 text-xs text-muted">
            {noteDates(note)}
            {note.chatEnded ? <Badge tone="neutral">Thread Deleted</Badge> : null}
            {note.correctedAt ? <Badge tone="neutral">Corrected</Badge> : null}
          </p>
        </div>
        <button
          type="button"
          className="icon-button"
          aria-label={`Edit ${name}`}
          title="Edit"
          onClick={onEdit}
        >
          <LuPencil aria-hidden />
        </button>
        <button
          type="button"
          className="icon-button hover:text-danger"
          aria-label={`Delete ${name}`}
          title="Delete"
          onClick={onDelete}
        >
          <LuTrash2 aria-hidden />
        </button>
      </div>
      <Markdown>{note.content}</Markdown>
    </li>
  );
}

function NoteForm({ note, onDone }: { note: NoteResponse; onDone: () => void }) {
  const client = useQueryClient();
  const [text, setText] = useState(note.content);
  const form = useSubmit(
    noteSchema,
    (body) => correctNote(note.id, body.content),
    () => {
      void client.invalidateQueries({ queryKey: keys.notes });
      onDone();
    }
  );
  useModalBusy(form.busy);
  useModalDirty(text !== note.content && !form.busy);
  return (
    <form
      noValidate
      className="space-y-4"
      onSubmit={(event) => {
        event.preventDefault();
        void form.submit({ content: text });
      }}
    >
      <FormAlert>{form.alert}</FormAlert>
      <TextArea
        label="Note"
        name="content"
        rows={12}
        value={text}
        onChange={(event) => setText(event.target.value)}
        data-autofocus
        hint="Models read your words from now on, and never rewrite them."
        error={form.errors.content}
      />
      <div className="flex flex-col-reverse gap-2 sm:flex-row sm:justify-end">
        <Button variant="secondary" onClick={onDone} disabled={form.busy}>
          Cancel
        </Button>
        <Button type="submit" busy={form.busy} disabled={form.wait > 0}>
          Save
        </Button>
      </div>
    </form>
  );
}

/** Settings, Notes: what is kept of older messages, to find, correct, and delete. */
export default function NotesPage() {
  const client = useQueryClient();
  const [text, setText] = useState("");
  const q = useDebounced(text.trim(), 300);
  const [editing, setEditing] = useState<NoteResponse | null>(null);
  const [removing, setRemoving] = useState<NoteResponse | null>(null);
  const query = q ? { q } : {};
  const notes = useInfiniteQuery({
    queryKey: keys.noteList(query),
    queryFn: ({ pageParam, signal }) =>
      fetchNotes({ ...query, cursor: pageParam ?? undefined }, signal),
    initialPageParam: null as string | null,
    getNextPageParam: (page) => page.next,
    placeholderData: keepPreviousData,
  });
  const remove = useMutation({
    mutationFn: (note: NoteResponse) => deleteNote(note.id),
    onSuccess: () => {
      setRemoving(null);
      return client.invalidateQueries({ queryKey: keys.notes });
    },
  });
  const shown = notes.data?.pages.flatMap((page) => page.items) ?? [];
  return (
    <SettingsPage
      title="Notes"
      description="What models kept of older messages when they summarized them. Threads that may read each other find these notes."
    >
      <input
        type="search"
        value={text}
        onChange={(event) => setText(event.target.value)}
        aria-label="Search Notes"
        placeholder="Search Notes"
        className="field-input mt-0"
      />
      <QueryState query={notes}>
        <ul className="divide-y divide-line border-y border-line empty:hidden">
          {shown.map((note) => (
            <NoteItem
              key={note.id}
              note={note}
              onEdit={() => setEditing(note)}
              onDelete={() => {
                remove.reset();
                setRemoving(note);
              }}
            />
          ))}
        </ul>
        {shown.length === 0 ? (
          <p className="text-sm text-muted">{q ? "No notes match." : "No notes yet."}</p>
        ) : null}
        {notes.hasNextPage ? (
          <Button
            variant="secondary"
            busy={notes.isFetchingNextPage}
            onClick={() => void notes.fetchNextPage()}
          >
            Show More
          </Button>
        ) : null}
      </QueryState>

      <Modal open={editing !== null} title="Edit Note" onClose={() => setEditing(null)}>
        {editing ? <NoteForm note={editing} onDone={() => setEditing(null)} /> : null}
      </Modal>
      <ConfirmDialog
        open={removing !== null}
        title="Delete Note?"
        confirm="Delete Note"
        busy={remove.isPending}
        error={remove.error ? describeError(remove.error).message : undefined}
        onConfirm={() => {
          if (removing) remove.mutate(removing);
        }}
        onCancel={() => setRemoving(null)}
      >
        <p>
          {removing
            ? `The note of ${noteDates(removing)} from "${removing.chatTitle}" is deleted. The chat's own summary leaves it out when it is next written.`
            : null}
        </p>
      </ConfirmDialog>
    </SettingsPage>
  );
}
