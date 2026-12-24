import type { ChatResponse, PersonaResponse } from "@copilot/contracts";
import { useMutation, useQueryClient } from "@tanstack/react-query";
import { describeError } from "@web/api/errors";
import { deleteChat, forkChat, saveInstructions, updateChat } from "@web/api/routes/chats";
import { keys } from "@web/api/routes/keys";
import { fetchMainThread } from "@web/api/routes/personas";
import { ThreadsButton, useOpenState } from "@web/components/Chat/Threads";
import { chatTitle } from "@web/components/Chats/ChatRow";
import { ConfirmDialog } from "@web/components/Dialog/ConfirmDialog";
import { Modal } from "@web/components/Dialog/Modal";
import { MenuButton } from "@web/components/Layout/Shell";
import { Menu, type MenuItem } from "@web/components/Menu/Menu";
import { PageLoading } from "@web/components/Suspense/PageLoading";
import { useFeatures } from "@web/hooks/useFeatures";
import { usePhone } from "@web/hooks/usePhone";
import { useShortcuts } from "@web/hooks/useShortcuts";
import { InstructionsForm, useChatSaved } from "@web/routes/chat/dialogs";
import { isMain } from "@web/routes/chat/main";
import { type MenuAction, menuActions, titleSchema } from "@web/routes/chat/settings";
import { UsageButton, UsagePanel, type UsageProps } from "@web/routes/chat/usage";
import path, { link } from "@web/routes/path";
import { personaLabel } from "@web/routes/persona/forms";
import { newScheduleLink } from "@web/routes/schedule/draft";
import { lazy, type ReactNode, Suspense, useRef, useState } from "react";
import {
  LuArrowLeft,
  LuBot,
  LuBrain,
  LuCalendarPlus,
  LuCheckCheck,
  LuChevronDown,
  LuGauge,
  LuGitFork,
  LuKeyRound,
  LuPencil,
  LuPin,
  LuPinOff,
  LuSave,
  LuScrollText,
  LuSearch,
  LuTrash2,
  LuUndo2,
} from "react-icons/lu";
import { Link, useNavigate } from "react-router-dom";

const ChatMemories = BUILD_MEMORY
  ? lazy(() => import("@web/components/Memory/ChatMemories"))
  : () => null;
const AccessForm = BUILD_RETRIEVAL
  ? lazy(() => import("@web/components/Access/AccessForm"))
  : () => null;

/**
 * The title's rename field: Enter or leaving the field saves, Escape cancels (`onDone` either way
 * once nothing is left to save).
 */
function TitleForm({ chat, onDone }: { chat: ChatResponse; onDone: () => void }) {
  const saved = useChatSaved();
  const [error, setError] = useState<string>();
  // Escape closes the field; the blur that follows must not save it.
  const cancelled = useRef(false);
  const rename = useMutation({
    mutationFn: (title: string) => updateChat(chat.id, { title }),
    onSuccess: (result) => {
      saved(result);
      onDone();
    },
    onError: (failure) => setError(describeError(failure).message),
  });

  function submit(value: string) {
    if (cancelled.current || rename.isPending) return;
    const parsed = titleSchema.safeParse(value);
    if (!parsed.success) {
      setError(parsed.error.issues[0]?.message);
      return;
    }
    if (parsed.data === chat.title) {
      onDone();
      return;
    }
    setError(undefined);
    rename.mutate(parsed.data);
  }

  return (
    <form
      className="min-w-0 flex-1"
      onSubmit={(event) => {
        event.preventDefault();
        const value = new FormData(event.currentTarget).get("title");
        submit(typeof value === "string" ? value : "");
      }}
    >
      <label htmlFor="chat-title" className="sr-only">
        Thread Title
      </label>
      <input
        id="chat-title"
        name="title"
        defaultValue={chat.title}
        // biome-ignore lint/a11y/noAutofocus: the field opens because the user asked to rename
        autoFocus
        disabled={rename.isPending}
        aria-invalid={error ? true : undefined}
        aria-describedby={error ? "chat-title-error" : undefined}
        onBlur={(event) => submit(event.currentTarget.value)}
        onKeyDown={(event) => {
          if (event.key === "Escape") {
            event.preventDefault();
            cancelled.current = true;
            onDone();
          }
        }}
        className="field-input mt-0 max-w-md py-1.5"
      />
      {error ? (
        <p id="chat-title-error" role="alert" className="field-error">
          {error}
        </p>
      ) : null}
    </form>
  );
}

type Sheet =
  "instructions" | "memories" | "access" | "usage" | "delete" | "save-instructions" | null;

/** Opens a copy of a thread, up to `messageId` (all of it without one), as a new one; of a main
 * thread only the last turn up to there. */
export function useFork(chatId: string) {
  const client = useQueryClient();
  const navigate = useNavigate();
  return useMutation({
    mutationFn: (messageId?: string) => forkChat(chatId, messageId),
    onSuccess: (copy) => {
      client.setQueryData(keys.chat(copy.id), copy);
      void client.invalidateQueries({ queryKey: [...keys.chats, "list"] });
      navigate(link.chat(copy.id));
    },
  });
}

/** A sheet whose code loads when it opens. */
function Later({ children }: { children: ReactNode }) {
  return <Suspense fallback={<PageLoading />}>{children}</Suspense>;
}

/** Deletes a thread, or empties a main thread, after a confirmation. */
function DeleteDialog({ chat, onDone }: { chat: ChatResponse; onDone: () => void }) {
  const client = useQueryClient();
  const navigate = useNavigate();
  const main = isMain(chat);
  const remove = useMutation({
    // A main thread is there again at once, empty.
    mutationFn: async () => {
      await deleteChat(chat.id);
      return main ? fetchMainThread(chat.id) : null;
    },
    onSuccess: (fresh) => {
      if (fresh) {
        client.setQueryData(keys.chatMessages(chat.id), { items: [], earlier: false });
        client.setQueryData(keys.chatSummary(chat.id), null);
        client.setQueryData(keys.chat(chat.id), fresh);
        onDone();
      } else client.removeQueries({ queryKey: keys.chat(chat.id) });
      void client.invalidateQueries({ queryKey: [...keys.chats, "list"] });
      void client.invalidateQueries({ queryKey: keys.runs });
      if (!fresh) navigate(link.persona(chat.personaId), { replace: true });
    },
  });
  return (
    <ConfirmDialog
      open
      title={main ? "Clear Conversation?" : "Delete Thread?"}
      confirm={main ? "Clear Conversation" : "Delete Thread"}
      busy={remove.isPending}
      error={remove.error ? describeError(remove.error).message : undefined}
      onConfirm={() => remove.mutate()}
      onCancel={onDone}
    >
      <p>
        {main
          ? "Its messages, attachments, and notes are deleted. Threads and memories stay."
          : `"${chatTitle(chat)}" is deleted with its messages, attachments, and notes.`}
      </p>
    </ConfirmDialog>
  );
}

/** Moves a thread's instructions to its assistant or agent, after a confirmation. */
function SaveInstructionsDialog({
  chatId,
  name,
  onDone,
}: {
  chatId: string;
  name: string;
  onDone: () => void;
}) {
  const client = useQueryClient();
  const append = useMutation({
    mutationFn: () => saveInstructions(chatId),
    onSuccess: () => {
      void client.invalidateQueries({ queryKey: keys.chat(chatId), exact: true });
      void client.invalidateQueries({ queryKey: keys.personas });
      onDone();
    },
  });
  return (
    <ConfirmDialog
      open
      title={`Save Instructions to ${name}?`}
      confirm="Save Instructions"
      tone="primary"
      busy={append.isPending}
      error={append.error ? describeError(append.error).message : undefined}
      onConfirm={() => append.mutate()}
      onCancel={onDone}
    >
      <p>
        {`This thread's instructions are added to the end of ${name}'s instructions and cleared here, so they are not sent twice.`}
      </p>
    </ConfirmDialog>
  );
}

/** The way from a thread back to its assistant or agent. */
function Back({ persona }: { persona: PersonaResponse | null }) {
  if (!persona) return null;
  return (
    <>
      <Link
        to={link.persona(persona.id)}
        className="min-w-0 max-w-[40%] shrink-0 truncate rounded-md px-2 py-1 text-muted hover:bg-raised hover:text-fg max-sm:max-w-full max-sm:py-0 max-sm:text-xs"
      >
        <LuArrowLeft aria-hidden className="mr-1 inline size-4 align-[-0.15em]" />
        {personaLabel(persona)}
      </Link>
      <span aria-hidden className="text-muted max-sm:hidden">
        /
      </span>
    </>
  );
}

type ChatHeaderProps = {
  chat: ChatResponse;
  persona: PersonaResponse | null;
  usage: UsageProps;
};

/**
 * The thin top bar: the drawer button on phones, then the way back to the assistant or agent and
 * the title, which opens the thread's actions (a main thread has the assistant's name alone), and at
 * the right what it has used so far (its menu on phones) and Threads. Phones put the name above the
 * title, and get Search at the right.
 */
export function ChatHeader({ chat, persona, usage }: ChatHeaderProps) {
  const features = useFeatures();
  const phone = usePhone();
  const fork = useFork(chat.id);
  const saved = useChatSaved();
  const navigate = useNavigate();
  const [sheet, setSheet] = useState<Sheet>(null);
  const [renaming, setRenaming] = useState(false);
  const close = () => setSheet(null);

  const main = isMain(chat);
  const change = useMutation({
    mutationFn: (body: Parameters<typeof updateChat>[1]) => updateChat(chat.id, body),
    onSuccess: (result) => saved(result),
  });
  const open = useOpenState(chat.id);
  // Ctrl/Cmd+Shift+Backspace asks to delete the chat, as its menu's Delete does.
  useShortcuts({
    delete: () => {
      setSheet("delete");
    },
  });

  const name = persona?.name ?? "Its Assistant";
  const actions = main ? "Assistant Actions" : "Thread Actions";
  const items: Record<MenuAction, MenuItem> = {
    rename: {
      key: "rename",
      label: "Rename",
      icon: <LuPencil />,
      onSelect: () => setRenaming(true),
    },
    persona: {
      key: "persona",
      label: `${name} Settings`,
      icon: <LuBot />,
      onSelect: () => navigate(link.personaSettings(chat.personaId)),
    },
    instructions: {
      key: "instructions",
      label: "Thread Instructions",
      icon: <LuScrollText />,
      onSelect: () => setSheet("instructions"),
    },
    memories: {
      key: "memories",
      label: "Memories",
      icon: <LuBrain />,
      onSelect: () => setSheet("memories"),
    },
    access: {
      key: "access",
      label: "Access to Other Threads",
      icon: <LuKeyRound />,
      onSelect: () => setSheet("access"),
    },
    fork: {
      key: "fork",
      label: "Fork Thread",
      icon: <LuGitFork />,
      onSelect: () => fork.mutate(undefined),
    },
    usage: {
      key: "usage",
      label: "Usage",
      icon: <LuGauge />,
      onSelect: () => setSheet("usage"),
    },
    pin: {
      key: "pin",
      label: chat.pinned ? "Unpin" : "Pin",
      icon: chat.pinned ? <LuPinOff /> : <LuPin />,
      onSelect: () => change.mutate({ pinned: !chat.pinned }),
    },
    schedule: {
      key: "schedule",
      label: "Schedule This Prompt",
      icon: <LuCalendarPlus />,
      onSelect: () => navigate(newScheduleLink({ chatId: chat.id })),
    },
    "save-instructions": {
      key: "save-instructions",
      label: `Save Instructions to ${name}`,
      icon: <LuSave />,
      onSelect: () => {
        setSheet("save-instructions");
      },
    },
    close: {
      key: "close",
      label: "Close Thread",
      icon: <LuCheckCheck />,
      onSelect: () => open.mutate("close"),
    },
    reopen: {
      key: "reopen",
      label: "Restore Thread",
      icon: <LuUndo2 />,
      onSelect: () => open.mutate("reopen"),
    },
    delete: {
      key: "delete",
      label: main ? "Clear Conversation" : "Delete",
      icon: <LuTrash2 />,
      tone: "danger",
      hint: "delete",
      onSelect: () => {
        setSheet("delete");
      },
    },
  };

  return (
    <header className="border-b border-line px-2 sm:px-3">
      <div className="flex min-h-11 items-center gap-1 pointer-coarse:min-h-13">
        <MenuButton />
        <div className="flex min-w-0 flex-1 items-center gap-0.5 text-sm max-sm:flex-col max-sm:items-start max-sm:gap-0 max-sm:py-1">
          <Back persona={main ? null : persona} />
          {renaming ? (
            <TitleForm chat={chat} onDone={() => setRenaming(false)} />
          ) : (
            <h1 className="max-w-full min-w-0 font-sans">
              <Menu
                label={actions}
                align="start"
                className="min-w-0"
                buttonClass="flex min-h-8 max-w-full min-w-0 items-center gap-1 rounded-md px-2 font-semibold sm:pointer-coarse:min-h-10 text-fg hover:bg-raised focus-visible:outline-2 focus-visible:outline-accent aria-expanded:bg-raised"
                trigger={
                  <>
                    <span className="sr-only">{`${actions}: `}</span>
                    <span className="truncate">
                      {main && persona ? personaLabel(persona) : chatTitle(chat)}
                    </span>
                    <LuChevronDown aria-hidden className="size-4 shrink-0 text-muted" />
                  </>
                }
                items={menuActions(chat, features, phone).map((action) => items[action])}
              />
            </h1>
          )}
        </div>
        <UsageButton {...usage} />
        <ThreadsButton personaId={chat.personaId} name={name} />
        {/* Phones and narrow windows, where the sidebar's Search is a drawer away. */}
        <Link to={path.search} aria-label="Search" title="Search" className="icon-button lg:hidden">
          <LuSearch aria-hidden className="size-5" />
        </Link>
      </div>
      {change.isError || fork.isError || open.isError ? (
        <p role="alert" className="field-error px-2">
          {describeError(change.error ?? fork.error ?? open.error).message}
        </p>
      ) : null}

      <Modal
        open={sheet === "instructions"}
        title="Thread Instructions"
        placement="side"
        onClose={close}
      >
        <InstructionsForm chat={chat} persona={persona} onDone={close} />
      </Modal>
      <Modal open={sheet === "memories"} title="Memories" onClose={close}>
        <Later>
          <ChatMemories chatId={chat.id} />
        </Later>
      </Modal>
      <Modal open={sheet === "access"} title="Access to Other Threads" onClose={close}>
        <Later>
          <AccessForm owner={{ chatId: chat.id }} onDone={close} />
        </Later>
      </Modal>
      <Modal open={sheet === "usage"} title="Usage" onClose={close}>
        <UsagePanel {...usage} />
      </Modal>
      {sheet === "delete" ? <DeleteDialog chat={chat} onDone={close} /> : null}
      {sheet === "save-instructions" ? (
        <SaveInstructionsDialog chatId={chat.id} name={name} onDone={close} />
      ) : null}
    </header>
  );
}
