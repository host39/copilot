import type { ChatResponse, ProjectResponse } from "@copilot/contracts";
import { useMutation, useQueryClient } from "@tanstack/react-query";
import { describeError } from "@web/api/errors";
import {
  deleteChat,
  forkChat,
  saveAsProject,
  saveInstructions,
  updateChat,
} from "@web/api/routes/chats";
import { keys } from "@web/api/routes/keys";
import { chatTitle } from "@web/components/Chats/ChatRow";
import { ConfirmDialog } from "@web/components/Dialog/ConfirmDialog";
import { Modal } from "@web/components/Dialog/Modal";
import { MenuButton } from "@web/components/Layout/Shell";
import { Menu, type MenuItem } from "@web/components/Menu/Menu";
import { PageLoading } from "@web/components/Suspense/PageLoading";
import { useFeatures } from "@web/hooks/useFeatures";
import { usePhone } from "@web/hooks/usePhone";
import { useShortcuts } from "@web/hooks/useShortcuts";
import { InstructionsForm, MoveForm, useChatSaved } from "@web/routes/chat/dialogs";
import { type MenuAction, menuActions, titleSchema } from "@web/routes/chat/settings";
import { UsageButton, UsagePanel, type UsageProps } from "@web/routes/chat/usage";
import { newChatLink } from "@web/routes/home/draft";
import path, { link } from "@web/routes/path";
import { projectLabel } from "@web/routes/project/forms";
import { newScheduleLink } from "@web/routes/schedule/draft";
import { withHint } from "@web/shortcuts";
import { lazy, type ReactNode, Suspense, useRef, useState } from "react";
import {
  LuBrain,
  LuCalendarPlus,
  LuChevronDown,
  LuFolderInput,
  LuFolderOpen,
  LuFolderPlus,
  LuGauge,
  LuGitFork,
  LuKeyRound,
  LuPencil,
  LuPin,
  LuPinOff,
  LuSave,
  LuScrollText,
  LuSearch,
  LuSquarePen,
  LuTrash2,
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
        Chat Title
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
  | "instructions"
  | "move"
  | "memories"
  | "access"
  | "usage"
  | "delete"
  | "save-as-project"
  | "save-instructions"
  | null;

/** Opens a copy of a chat, up to `messageId` (all of it without one), as a new chat. */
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

type ChatHeaderProps = {
  chat: ChatResponse;
  project: ProjectResponse | null;
  usage: UsageProps;
};

/**
 * The chat's thin top bar: the drawer button on phones, then a breadcrumb with the project (a
 * project chat) and the title, which opens the chat's actions, and at the right what
 * the chat has used so far (its menu on phones). Phones put the project above the title, and get
 * Search and New Chat at the right.
 */
export function ChatHeader({ chat, project, usage }: ChatHeaderProps) {
  const features = useFeatures();
  const phone = usePhone();
  const fork = useFork(chat.id);
  const saved = useChatSaved();
  const client = useQueryClient();
  const navigate = useNavigate();
  const [sheet, setSheet] = useState<Sheet>(null);
  const [renaming, setRenaming] = useState(false);
  const close = () => setSheet(null);

  const change = useMutation({
    mutationFn: (body: Parameters<typeof updateChat>[1]) => updateChat(chat.id, body),
    onSuccess: (result) => saved(result),
  });
  const remove = useMutation({
    mutationFn: () => deleteChat(chat.id),
    onSuccess: () => {
      client.removeQueries({ queryKey: keys.chat(chat.id) });
      void client.invalidateQueries({ queryKey: [...keys.chats, "list"] });
      void client.invalidateQueries({ queryKey: keys.runs });
      navigate(path.home, { replace: true });
    },
  });
  const promote = useMutation({
    mutationFn: () => saveAsProject(chat.id),
    onSuccess: () => {
      void client.invalidateQueries({ queryKey: keys.chat(chat.id), exact: true });
      void client.invalidateQueries({ queryKey: [...keys.chats, "list"] });
      void client.invalidateQueries({ queryKey: keys.projects });
      close();
    },
  });

  const append = useMutation({
    mutationFn: () => saveInstructions(chat.id),
    onSuccess: () => {
      void client.invalidateQueries({ queryKey: keys.chat(chat.id), exact: true });
      void client.invalidateQueries({ queryKey: keys.projects });
      close();
    },
  });

  // Ctrl/Cmd+Shift+Backspace asks to delete the chat, as its menu's Delete does.
  useShortcuts({
    delete: () => {
      remove.reset();
      setSheet("delete");
    },
  });

  const rename: MenuItem = {
    key: "rename",
    label: "Rename",
    icon: <LuPencil />,
    onSelect: () => setRenaming(true),
  };
  const items: Record<MenuAction, MenuItem> = {
    project: {
      key: "project",
      label: project ? `Open ${project.name}` : "Open Project",
      icon: <LuFolderOpen />,
      onSelect: () => {
        if (chat.projectId) navigate(link.project(chat.projectId));
      },
    },
    instructions: {
      key: "instructions",
      label: "Chat Instructions",
      icon: <LuScrollText />,
      onSelect: () => setSheet("instructions"),
    },
    move: {
      key: "move",
      label: "Move to Project",
      icon: <LuFolderInput />,
      onSelect: () => setSheet("move"),
    },
    memories: {
      key: "memories",
      label: "Memories",
      icon: <LuBrain />,
      onSelect: () => setSheet("memories"),
    },
    access: {
      key: "access",
      label: "Access to Other Chats",
      icon: <LuKeyRound />,
      onSelect: () => setSheet("access"),
    },
    fork: {
      key: "fork",
      label: "Fork Chat",
      icon: <LuGitFork />,
      onSelect: () => fork.mutate(undefined),
    },
    usage: {
      key: "usage",
      label: "Chat Usage",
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
    "save-as-project": {
      key: "save-as-project",
      label: "Save as Project",
      icon: <LuFolderPlus />,
      onSelect: () => {
        promote.reset();
        setSheet("save-as-project");
      },
    },
    "save-instructions": {
      key: "save-instructions",
      label: "Save Instructions to Project",
      icon: <LuSave />,
      onSelect: () => {
        append.reset();
        setSheet("save-instructions");
      },
    },
    delete: {
      key: "delete",
      label: "Delete",
      icon: <LuTrash2 />,
      tone: "danger",
      hint: "delete",
      onSelect: () => {
        remove.reset();
        setSheet("delete");
      },
    },
  };

  return (
    <header className="border-b border-line px-2 sm:px-3">
      <div className="flex min-h-11 items-center gap-1 pointer-coarse:min-h-13">
        <MenuButton />
        <div className="flex min-w-0 flex-1 items-center gap-0.5 text-sm max-sm:flex-col max-sm:items-start max-sm:gap-0 max-sm:py-1">
          {project ? (
            <>
              <Link
                to={link.project(project.id)}
                className="min-w-0 max-w-[40%] shrink-0 truncate rounded-md px-2 py-1 text-muted hover:bg-raised hover:text-fg max-sm:max-w-full max-sm:py-0 max-sm:text-xs"
              >
                {projectLabel(project)}
              </Link>
              <span aria-hidden className="text-muted max-sm:hidden">
                /
              </span>
            </>
          ) : null}
          {renaming ? (
            <TitleForm chat={chat} onDone={() => setRenaming(false)} />
          ) : (
            <h1 className="max-w-full min-w-0 font-sans">
              <Menu
                label="Chat Actions"
                align="start"
                className="min-w-0"
                buttonClass="flex min-h-8 max-w-full min-w-0 items-center gap-1 rounded-md px-2 font-semibold sm:pointer-coarse:min-h-10 text-fg hover:bg-raised focus-visible:outline-2 focus-visible:outline-accent aria-expanded:bg-raised"
                trigger={
                  <>
                    <span className="sr-only">Chat Actions: </span>
                    <span className="truncate">{chatTitle(chat)}</span>
                    <LuChevronDown aria-hidden className="size-4 shrink-0 text-muted" />
                  </>
                }
                items={[
                  rename,
                  ...menuActions(chat, features),
                  ...(phone ? ["usage" as const] : []),
                ].map((action) => (typeof action === "string" ? items[action] : action))}
              />
            </h1>
          )}
        </div>
        <UsageButton {...usage} />
        {/* Phones and narrow windows, where the sidebar's Search and New Chat are a drawer away. */}
        <Link to={path.search} aria-label="Search" title="Search" className="icon-button lg:hidden">
          <LuSearch aria-hidden className="size-5" />
        </Link>
        <Link
          to={chat.projectId ? newChatLink(chat.projectId) : path.home}
          aria-label="New Chat"
          title={withHint("New Chat", "newChat")}
          className="icon-button lg:hidden"
        >
          <LuSquarePen aria-hidden className="size-5" />
        </Link>
      </div>
      {change.isError || fork.isError ? (
        <p role="alert" className="field-error px-2">
          {describeError(change.error ?? fork.error).message}
        </p>
      ) : null}

      <Modal
        open={sheet === "instructions"}
        title="Chat Instructions"
        placement="side"
        onClose={close}
      >
        <InstructionsForm chat={chat} project={project} onDone={close} />
      </Modal>
      <Modal open={sheet === "move"} title="Move to Project" onClose={close}>
        <MoveForm chat={chat} onDone={close} />
      </Modal>
      <Modal open={sheet === "memories"} title="Memories" onClose={close}>
        <Later>
          <ChatMemories chatId={chat.id} />
        </Later>
      </Modal>
      <Modal open={sheet === "access"} title="Access to Other Chats" onClose={close}>
        <Later>
          <AccessForm
            owner={{ chatId: chat.id }}
            inProject={chat.projectId !== null}
            onDone={close}
          />
        </Later>
      </Modal>
      <Modal open={sheet === "usage"} title="Chat Usage" onClose={close}>
        <UsagePanel {...usage} />
      </Modal>
      <ConfirmDialog
        open={sheet === "delete"}
        title="Delete Chat?"
        confirm="Delete Chat"
        busy={remove.isPending}
        error={remove.error ? describeError(remove.error).message : undefined}
        onConfirm={() => remove.mutate()}
        onCancel={close}
      >
        <p>{`"${chatTitle(chat)}" is deleted with its messages and attachments.`}</p>
      </ConfirmDialog>
      <ConfirmDialog
        open={sheet === "save-as-project"}
        title="Save as Project?"
        confirm="Save as Project"
        tone="primary"
        busy={promote.isPending}
        error={promote.error ? describeError(promote.error).message : undefined}
        onConfirm={() => promote.mutate()}
        onCancel={close}
      >
        <p>
          A new project takes this chat's title, instructions, model, reasoning, and tools. The chat
          and its attachments move into it.
        </p>
      </ConfirmDialog>
      <ConfirmDialog
        open={sheet === "save-instructions"}
        title="Save Instructions to Project?"
        confirm="Save to Project"
        tone="primary"
        busy={append.isPending}
        error={append.error ? describeError(append.error).message : undefined}
        onConfirm={() => append.mutate()}
        onCancel={close}
      >
        <p>
          {`This chat's instructions are added to the end of ${project?.name ?? "the project"}'s instructions and cleared here, so they are not sent twice.`}
        </p>
      </ConfirmDialog>
    </header>
  );
}
