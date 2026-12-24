import type {
  ChatResponse,
  MessageResponse,
  ModelResponse,
  PersonaDetailsResponse,
  PersonaResponse,
  SharedToolServerResponse,
  ToolServerResponse,
  UpdateChatRequest,
} from "@copilot/contracts";
import { useQuery, useQueryClient } from "@tanstack/react-query";
import { describeError } from "@web/api/errors";
import { fetchChat, fetchSummary, markRead, updateChat } from "@web/api/routes/chats";
import { deleteFile, uploadFile } from "@web/api/routes/files";
import { keys } from "@web/api/routes/keys";
import { fetchModels } from "@web/api/routes/models";
import { fetchMainThread, fetchPersona, updatePersona } from "@web/api/routes/personas";
import { fetchToolServers } from "@web/api/routes/tool-servers";
import { useUser } from "@web/auth/session";
import { copyText } from "@web/clipboard";
import { Composer, type Picked, type Upload } from "@web/components/Chat/Composer";
import { draftKey } from "@web/components/Chat/drafts";
import {
  type AnswerMenu,
  type Between,
  type ListActions,
  MessageList,
} from "@web/components/Chat/MessageList";
import { lastAnswer, messageText, VOICE_MESSAGE } from "@web/components/Chat/messages";
import { RequestSettings } from "@web/components/Chat/RequestSettings";
import { withSourceNames } from "@web/components/Chat/references";
import { ClosedLine, StartedCard, ThreadCard, useThreads } from "@web/components/Chat/Threads";
import { type ToolChoice, ToolsMenu } from "@web/components/Chat/ToolsMenu";
import { startedNames, undoable } from "@web/components/Chat/thread-tools";
import { TOOLS_OFF_NOTE, toolsWarning } from "@web/components/Chat/tools";
import { chatTitle } from "@web/components/Chats/ChatRow";
import { Modal } from "@web/components/Dialog/Modal";
import { FormAlert } from "@web/components/Form/FormAlert";
import { PageTitle } from "@web/components/Layout/PageTitle";
import { MenuButton, useOwnHeader } from "@web/components/Layout/Shell";
import { memoryDraft } from "@web/components/Memory/memories";
import { ModelPicker } from "@web/components/ModelPicker/ModelPicker";
import { NoModels } from "@web/components/ModelPicker/NoModels";
import { popoverOpen } from "@web/components/Popover/anchored";
import { QueryState } from "@web/components/Settings/QueryState";
import { PageLoading } from "@web/components/Suspense/PageLoading";
import { useFeatures } from "@web/hooks/useFeatures";
import { usePersonas } from "@web/hooks/usePersonas";
import { useSharedToolServers } from "@web/hooks/useSharedToolServers";
import { useShortcuts } from "@web/hooks/useShortcuts";
import { useSpeaker } from "@web/hooks/useSpeaker";
import { useReadsDocuments } from "@web/hooks/useSwitches";
import { greeting } from "@web/routes/assistant/greeting";
import { useChatSaved } from "@web/routes/chat/dialogs";
import { ChatHeader, useFork } from "@web/routes/chat/header";
import { isMain, mainChange, mainView } from "@web/routes/chat/main";
import { useMessages } from "@web/routes/chat/messages";
import { contextUse, modelNotice, toolResults, toolsOn } from "@web/routes/chat/settings";
import {
  pendingCalls,
  type Run,
  timeline,
  unreachableNote,
  type ViewMessage,
} from "@web/routes/chat/stream";
import { type Attached, type Phase, useTurn } from "@web/routes/chat/turn";
import { chatUsage, type UsageProps } from "@web/routes/chat/usage";
import path, { link } from "@web/routes/path";
import { scheduleContext } from "@web/routes/schedule/rules";
import {
  lazy,
  type ReactNode,
  type RefObject,
  Suspense,
  useCallback,
  useEffect,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
} from "react";
import { LuArrowDown, LuCornerDownRight, LuMessageSquare, LuX } from "react-icons/lu";
import { Link, Navigate, useLocation, useNavigate, useParams } from "react-router-dom";

/** What the New Thread screen hands over: the first message, sent once on arrival. */
export type ChatState = { text: string; files?: Attached[] };

/** The files of a sent message (attachments and recordings), to send again with an edit. */
export function messageFiles(message: Pick<ViewMessage, "parts">): Attached[] {
  return message.parts.flatMap((part) => {
    if (part.type === "file") {
      return [{ fileId: part.fileId, name: part.name, mediaType: part.mediaType }];
    }
    if (part.type === "audio") {
      const mediaType = part.format === "mp3" ? "audio/mpeg" : "audio/wav";
      return [{ fileId: part.fileId, name: VOICE_MESSAGE, mediaType }];
    }
    return [];
  });
}

/** Whether the chat's answers come with spoken audio: Speak replies on, for a model with `audioOut`. */
export function speaksReplies(
  chat: Pick<ChatResponse, "voiceReplies"> | undefined,
  model: Pick<ModelResponse, "capabilities"> | undefined
): boolean {
  return Boolean(chat?.voiceReplies && model?.capabilities.audioOut);
}

/** Sends the first message the New Thread screen handed over, once. */
function useFirstMessage(
  first: ChatState | null,
  send: (text: string, files: Attached[]) => unknown
) {
  const location = useLocation();
  const navigate = useNavigate();
  const sent = useRef(false);
  useEffect(() => {
    if (!first || sent.current) return;
    sent.current = true;
    navigate(location.pathname, { replace: true, state: null });
    void send(first.text, first.files ?? []);
  }, [first, location.pathname, navigate, send]);
}

/** Opening the chat, and every answer seen in it (`seen` moves), clears its unread dot. */
function useMarkRead(chatId: string, seen: number) {
  const client = useQueryClient();
  useEffect(() => {
    if (!seen) return;
    markRead(chatId)
      .then(() => {
        // Only the lists: refreshing this chat's own queries would mark it read again.
        void client.invalidateQueries({ queryKey: [...keys.chats, "list"] });
        void client.invalidateQueries({ queryKey: keys.runs });
      })
      .catch(() => undefined);
  }, [chatId, client, seen]);
}

/** How close to the end of the conversation (in pixels) still counts as reading the latest. */
const BOTTOM_SLACK_PX = 80;

/** Whether the scroller shows the end of the conversation (within `BOTTOM_SLACK_PX`). */
export function nearBottom(element: {
  scrollHeight: number;
  scrollTop: number;
  clientHeight: number;
}): boolean {
  return element.scrollHeight - element.scrollTop - element.clientHeight < BOTTOM_SLACK_PX;
}

/**
 * Scrolls to the message a search result named (`hash`, once), and otherwise follows the
 * conversation (a new message, and the newest text while it streams) only while the user stays at
 * the bottom: someone reading or copying an earlier answer is never pulled away. `away` says the
 * user scrolled up (for "Jump to latest"); `latest` scrolls down and follows again, for that
 * button and for the user's own sends. `keep` is called before earlier messages are loaded, so what
 * the user reads stays in its place.
 */
function useScroll(
  scroller: RefObject<HTMLDivElement | null>,
  shown: ViewMessage[],
  progress: number,
  hash: string
) {
  const count = shown.length;
  const first = shown[0]?.id;
  // The distance to the end to keep while earlier messages are put in front.
  const kept = useRef<number | null>(null);
  const jumped = useRef("");
  const bottom = useRef(true);
  const [away, setAway] = useState(false);
  useEffect(() => {
    const element = scroller.current;
    if (!element) return;
    const track = () => {
      bottom.current = nearBottom(element);
      setAway(!bottom.current);
    };
    // An image that finished loading made the conversation longer.
    const follow = () => {
      if (bottom.current) element.scrollTo({ top: element.scrollHeight });
    };
    element.addEventListener("scroll", track, { passive: true });
    element.addEventListener("load", follow, { capture: true });
    return () => {
      element.removeEventListener("scroll", track);
      element.removeEventListener("load", follow, { capture: true });
    };
  }, [scroller]);
  // biome-ignore lint/correctness/useExhaustiveDependencies: `first` says that messages were put in front
  useLayoutEffect(() => {
    const element = scroller.current;
    if (!element || kept.current === null) return;
    element.scrollTo({ top: element.scrollHeight - kept.current });
    bottom.current = nearBottom(element);
    kept.current = null;
  }, [first, scroller]);
  useEffect(() => {
    if (count === 0) return;
    const target = hash && jumped.current !== hash ? document.getElementById(hash) : null;
    if (target) {
      jumped.current = hash;
      target.scrollIntoView({ block: "center" });
    } else if ((!hash || jumped.current === hash) && bottom.current) {
      scroller.current?.scrollTo({ top: scroller.current.scrollHeight });
    }
  }, [count, hash, scroller]);
  useEffect(() => {
    if (progress > 0 && bottom.current) {
      scroller.current?.scrollTo({ top: scroller.current.scrollHeight });
    }
  }, [progress, scroller]);
  const latest = useCallback(() => {
    bottom.current = true;
    setAway(false);
    scroller.current?.scrollTo({ top: scroller.current.scrollHeight });
  }, [scroller]);
  const keep = useCallback(() => {
    const element = scroller.current;
    if (element) kept.current = element.scrollHeight - element.scrollTop;
  }, [scroller]);
  return { away, latest, keep };
}

/**
 * The tab title: the chat's title, so tabs and history entries tell chats apart, marked while an
 * answer waits for tool approvals.
 */
function TabTitle({ chat, shown }: { chat: ChatResponse | undefined; shown: ViewMessage[] }) {
  const waiting = shown.some((message) => pendingCalls(message).length > 0);
  return <PageTitle page={chat ? chatTitle(chat) : "Thread"} attention={waiting} />;
}

/** "Jump to latest", over the end of the conversation while the user reads further up. */
function JumpButton({ shown, onClick }: { shown: boolean; onClick: () => void }) {
  if (!shown) return null;
  return (
    <button
      type="button"
      onClick={onClick}
      aria-label="Jump to Latest"
      title="Jump to Latest"
      className="absolute bottom-3 left-1/2 flex size-10 -translate-x-1/2 items-center justify-center rounded-md border border-line bg-canvas text-fg shadow-sm hover:bg-raised"
    >
      <LuArrowDown aria-hidden />
    </button>
  );
}

/** How long "Copied the last answer." shows. */
const COPIED_MS = 2_000;

/**
 * The chat's shortcuts: Esc stops the answer being written (unless a dialog, a menu, or a
 * pop-over takes the key), and Ctrl/Cmd+Shift+C copies the last answer's text, which `copied`
 * confirms for a moment.
 */
function useChatKeys(running: boolean, stop: () => void, shown: ViewMessage[]) {
  const [copied, setCopied] = useState(false);
  useEffect(() => {
    if (!copied) return;
    const timer = setTimeout(() => setCopied(false), COPIED_MS);
    return () => clearTimeout(timer);
  }, [copied]);
  useShortcuts({
    stop: () => {
      // An open pop-over (an answer's details, the request settings) closes on Escape instead.
      if (!running || popoverOpen()) return false;
      stop();
    },
    copy: () => {
      const answer = lastAnswer(shown);
      const text = answer
        ? withSourceNames(messageText(answer.parts), answer.details?.sources ?? []).trim()
        : "";
      if (!text) return false;
      void copyText(text).then((done) => setCopied(done));
    },
  });
  return copied;
}

/** The run's messages still being written. */
export function writingIds(run: Run | null, running: boolean): Set<string> {
  if (!running || !run) return new Set();
  return new Set(
    run.messages.filter((message) => message.status === "streaming").map((message) => message.id)
  );
}

/**
 * What the conversation offers while no turn runs, through the turn's actions. Each one that
 * starts an answer calls `follow` first, so the view follows the answer it asked for.
 */
function listActions(turn: ReturnType<typeof useTurn>, follow: () => void): ListActions {
  return {
    edit: (message: ViewMessage, text: string) => {
      follow();
      return turn.send(text, messageFiles(message), message.id);
    },
    regenerate: () => {
      follow();
      void turn.regenerate();
    },
    retry: () => {
      follow();
      void turn.retry();
    },
    continue: (text) => {
      follow();
      void turn.send(text);
    },
    decide: turn.decide,
  };
}

/** A query's state as `QueryState` reads it. */
type Loading = { isPending: boolean; isError: boolean; error: unknown; refetch: () => unknown };

/**
 * The messages query as the conversation shows it: a spinner while the saved messages load, and
 * their error with a retry when none could be read. A turn that streams shows itself instead
 * (a new thread's first answer), and an error after messages were read stays above the composer.
 */
export function conversationQuery(
  messages: Loading & { data?: unknown },
  streaming: boolean
): Loading {
  const empty = messages.data === undefined && !streaming;
  return {
    isPending: messages.isPending && empty,
    isError: messages.isError && empty,
    error: messages.error,
    refetch: messages.refetch,
  };
}

/** What the line above the composer says about the connection to the run. */
export function phaseNote(phase: Phase): string | null {
  return phase === "reconnecting" ? "Connection lost. The answer goes on; reconnecting..." : null;
}

/**
 * Stores a change of the chat's settings at once: the screen shows it before the server answers,
 * the saved chat replaces it, and a refusal puts the chat back and reports the server's message
 * to `onError` (`null` when a change starts). Changes apply from the next message. The main thread
 * has the settings of its assistant, so there they change on the assistant.
 */
function useChatChange(
  persona: PersonaDetailsResponse | undefined,
  onError: (message: string | null) => void
) {
  const client = useQueryClient();
  const saved = useChatSaved();
  return (chat: ChatResponse, body: UpdateChatRequest) => {
    onError(null);
    const change = isMain(chat) && persona ? mainChange(persona, body) : {};
    if (persona && Object.keys(change).length > 0) {
      client.setQueryData(keys.persona(persona.id), { ...persona, ...change });
      updatePersona(persona.id, change)
        .catch((failure: unknown) => onError(describeError(failure).message))
        .finally(() => void client.invalidateQueries({ queryKey: keys.personas }));
      return;
    }
    client.setQueryData(keys.chat(chat.id), { ...chat, ...body });
    updateChat(chat.id, body)
      .then((result) => saved(result))
      .catch((failure: unknown) => {
        onError(describeError(failure).message);
        void client.invalidateQueries({ queryKey: keys.chat(chat.id), exact: true });
      });
  };
}

/** The tools menu; each change is stored at once (`useChatChange`). */
function ChatTools({
  chat,
  persona,
  servers,
  shared,
  model,
  onChange,
}: {
  chat: ChatResponse;
  persona: PersonaResponse | undefined;
  servers: ToolServerResponse[] | undefined;
  shared: SharedToolServerResponse[] | undefined;
  model: ModelResponse | undefined;
  onChange: (choice: ToolChoice) => void;
}) {
  return (
    <ToolsMenu
      servers={servers}
      shared={shared}
      persona={persona}
      choice={{ toolOverrides: chat.toolOverrides, builtinTools: chat.builtinTools }}
      warning={toolsWarning(toolsOn(chat, persona), model?.capabilities)}
      onChange={onChange}
    />
  );
}

/** The chat's model, in the composer; a choice applies from the next message. */
function ChatModel({
  chat,
  models,
  onChange,
}: {
  chat: ChatResponse;
  models: ModelResponse[] | undefined;
  onChange: (choice: Pick<UpdateChatRequest, "modelId" | "reasoning">) => void;
}) {
  return (
    <ModelPicker
      models={models ?? []}
      modelId={chat.modelId}
      reasoning={chat.reasoning}
      disabled={models === undefined}
      onChange={({ modelId, reasoning }) => onChange({ modelId, reasoning })}
      compact
      shortcut
    />
  );
}

const MemoryForm = BUILD_MEMORY ? lazy(() => import("@web/components/Memory/MemoryForm")) : null;

/** A new memory that starts with an answer's text (its menu's Remember This). */
function Remember({
  text,
  personaId,
  onClose,
}: {
  text: string | null;
  personaId: string | null;
  onClose: () => void;
}) {
  if (!MemoryForm) return null;
  return (
    <Modal open={text !== null} title="Remember This" onClose={onClose}>
      <Suspense fallback={<PageLoading />}>
        <MemoryForm draft={text ?? ""} personaId={personaId} onDone={onClose} />
      </Suspense>
    </Modal>
  );
}

/** What the menu of an answer does; Remember This only while memory is on. */
function answerMenu(
  fork: (messageId: string) => void,
  remember: (text: string) => void,
  memory: boolean
): AnswerMenu {
  return memory ? { fork, remember: (text) => remember(memoryDraft(text)) } : { fork };
}

/** What the line of errors above the composer says: the turn's, else a failed load's or fork's. */
function footerAlert(turn: string | null, ...errors: unknown[]): string | null {
  const error = errors.find((item) => item !== null);
  return turn ?? (error === undefined ? null : describeError(error).message);
}

/** Where a chat came from: the one it was forked from, or the one that gave a specialist its task. */
function Origin({ chat }: { chat: ChatResponse }) {
  const from = chat.forkedFromId ?? chat.callerChatId;
  const origin = useQuery({
    queryKey: keys.chat(from ?? ""),
    queryFn: ({ signal }) => fetchChat(from ?? "", signal),
    enabled: from !== null,
  });
  if (!from || !origin.data) return null;
  return (
    <p className="mb-4 flex items-center gap-2 rounded-lg border border-line bg-surface px-3.5 py-2 text-sm">
      <LuCornerDownRight aria-hidden className="shrink-0 text-muted" />
      <span className="min-w-0 truncate">
        {from === chat.personaId
          ? "Continued From "
          : chat.forkedFromId
            ? "Forked From "
            : "Task From "}
        <Link to={link.chat(from)} className="text-link">
          {chatTitle(origin.data)}
        </Link>
      </span>
    </p>
  );
}

/** What a thread is about, above its message field, and the way back out of it. */
function About({ chat, persona }: { chat: ChatResponse; persona: PersonaResponse | undefined }) {
  const back = `Back to ${persona?.name ?? "Its Assistant"}`;
  return (
    <p className="inline-flex max-w-full items-center gap-1.5 rounded-md bg-accent/10 py-0.5 pr-0.5 pl-2.5 text-sm text-accent">
      <LuMessageSquare aria-hidden className="shrink-0" />
      <span className="min-w-0 truncate">{`Talking about: ${chatTitle(chat)}`}</span>
      <Link
        to={link.persona(chat.personaId)}
        aria-label={back}
        title={back}
        className="quiet-button shrink-0 text-accent"
      >
        <LuX aria-hidden />
      </Link>
    </p>
  );
}

/** The empty main thread: a greeting, as the app opens. */
function Greeting() {
  const user = useUser();
  return (
    <h1 className="pt-[22vh] text-center text-[1.625rem] font-semibold sm:text-[2rem]">
      {greeting(new Date(), user.displayName)}
    </h1>
  );
}

/**
 * The threads of the main thread's assistant as cards, each where it began, and a line where one
 * was closed.
 */
function useThreadCards(
  personaId: string,
  enabled: boolean,
  messages: MessageResponse[] | undefined
): Between[] {
  const { chats } = useThreads(personaId, undefined, enabled);
  return useMemo(() => {
    const started = startedNames(messages ?? [], toolResults(messages ?? []));
    const all = chats.flatMap((thread) => {
      const card = {
        key: thread.id,
        at: thread.createdAt,
        node: undoable(thread, started) ? (
          <StartedCard thread={thread} />
        ) : (
          <ThreadCard thread={thread} />
        ),
      };
      if (!thread.closedAt) return [card];
      const line = {
        key: `${thread.id}-closed`,
        at: thread.closedAt,
        node: <ClosedLine chatId={thread.id} name={chatTitle(thread)} />,
      };
      return [card, line];
    });
    return all.sort((one, other) => one.at.localeCompare(other.at));
  }, [chats, messages]);
}

/** The message field, with the turn's failure and what keeps the chat from answering. */
function Footer({
  alert,
  unreachable,
  phase,
  model,
  chatId,
  send,
  stop,
  tools,
  settings,
  picker,
  toolsOff,
  changeError,
  speak,
  copied,
  main,
  chat,
  persona,
  models,
}: {
  /** The main thread: no request settings, and nothing to go back to. */
  main: boolean;
  chat: ChatResponse;
  persona: PersonaResponse | undefined;
  models: ModelResponse[] | undefined;
  /** The last answer was just copied (Ctrl/Cmd+Shift+C). */
  copied: boolean;
  alert: string | null;
  /** Tool servers the turn could not reach (its answer has none of their tools). */
  unreachable: string | null;
  phase: Phase;
  model: ModelResponse | undefined;
  chatId: string;
  send: (text: string, files: Picked[]) => Promise<boolean>;
  stop: () => void;
  tools: ReactNode;
  /** The request settings (LiteLLM tags), after the tools. */
  settings: ReactNode;
  /** The model picker, beside Send. */
  picker: ReactNode;
  /** Tools are on but the model cannot call them. */
  toolsOff: boolean;
  /** Why the server refused the last change of the chat's settings (tools, Speak replies). */
  changeError: string | null;
  speak: { on: boolean; onChange: (on: boolean) => void };
}) {
  const reads = useReadsDocuments();
  const upload: Upload = (file, name, onProgress) =>
    uploadFile({ chatId }, file, name, {
      onProgress: (progress) => onProgress(progress.loaded),
    }).then((saved) => ({ id: saved.id, mediaType: saved.mediaType }));
  if (main && models?.length === 0) {
    return (
      <div className="chat-column pb-4">
        <NoModels />
      </div>
    );
  }
  // Until the models are read, a main thread does not know which one answers.
  const notice = main && !models ? null : modelNotice(chat, models);
  const note = copied ? "Copied the last answer." : phaseNote(phase);
  return (
    // The fade above lets the conversation slide under the composer softly.
    <div className="chat-column relative space-y-2 pb-[max(0.5rem,env(safe-area-inset-bottom))] before:pointer-events-none before:absolute before:inset-x-0 before:-top-6 before:h-6 before:bg-linear-to-t before:from-canvas">
      <FormAlert>{alert ?? changeError}</FormAlert>
      {notice ? <p className="text-sm text-warn">{notice}</p> : null}
      {unreachable ? <p className="text-sm text-warn">{unreachable}</p> : null}
      {toolsOff ? <p className="text-sm text-warn">{TOOLS_OFF_NOTE}</p> : null}
      {note ? (
        <p role="status" className="text-sm text-muted">
          {note}
        </p>
      ) : null}
      {chat.closedAt ? <ClosedLine chatId={chatId} /> : null}
      {main ? null : <About chat={chat} persona={persona} />}
      <Composer
        onSend={send}
        onStop={stop}
        running={phase !== "idle"}
        disabled={notice !== null}
        capabilities={model?.capabilities}
        reads={reads}
        upload={upload}
        discard={(fileId) => void deleteFile(fileId).catch(() => undefined)}
        tools={tools}
        settings={main ? null : settings}
        model={picker}
        placeholder={main ? `Message ${chatTitle(chat)}` : "Reply"}
        speak={speak}
        draft={draftKey({ chatId })}
      />
    </div>
  );
}

/**
 * What a thread's screen reads. `data` is the thread as it answers: a main thread has its
 * assistant's settings.
 */
function useChatData(chatId: string, main: boolean, hash: string) {
  const chat = useQuery({
    queryKey: keys.chat(chatId),
    queryFn: ({ signal }) => (main ? fetchMainThread : fetchChat)(chatId, signal),
  });
  // The main thread has to be there before anything of it can be read.
  const enabled = !main || chat.data !== undefined;
  const messages = useMessages(chatId, hash, enabled);
  const summary = useQuery({
    queryKey: keys.chatSummary(chatId),
    queryFn: ({ signal }) => fetchSummary(chatId, signal),
    enabled,
  });
  const models = useQuery({ queryKey: keys.models, queryFn: ({ signal }) => fetchModels(signal) });
  const servers = useQuery({
    queryKey: keys.toolServers,
    queryFn: ({ signal }) => fetchToolServers(signal),
  });
  const shared = useSharedToolServers();
  const personaId = chat.data?.personaId ?? null;
  const persona = useQuery({
    queryKey: keys.persona(personaId ?? ""),
    queryFn: ({ signal }) => fetchPersona(personaId ?? "", signal),
    enabled: personaId !== null,
  });
  const data = main && chat.data ? mainView(chat.data, persona.data, models.data) : chat.data;
  const model = models.data?.find((item) => item.id === data?.modelId);
  return { chat, enabled, messages, summary, models, servers, shared, persona, data, model };
}

/** The header, and only the drawer's button while the thread loads. */
function Top({
  chat,
  persona,
  usage,
}: {
  chat: ChatResponse | undefined;
  persona: PersonaResponse | undefined;
  usage: UsageProps;
}) {
  if (chat) return <ChatHeader chat={chat} persona={persona ?? null} usage={usage} />;
  return (
    <header className="flex min-h-11 items-center border-b border-line px-2 pointer-coarse:min-h-13">
      <MenuButton />
    </header>
  );
}

/**
 * One thread: the header, the conversation with the answer streaming in, and the message field. A
 * search result opens it at the matching message (`#message-<id>`). An assistant's `main` thread
 * is made when first opened, shows the other threads as cards, and has the assistant's settings.
 */
export function ChatView({ chatId, main = false }: { chatId: string; main?: boolean }) {
  useOwnHeader();
  const location = useLocation();
  const first = (location.state as ChatState | null) ?? null;
  const { chat, enabled, messages, summary, models, servers, shared, persona, data, model } =
    useChatData(chatId, main, location.hash.slice(1));
  const features = useFeatures();
  const fork = useFork(chatId);
  const [remembering, setRemembering] = useState<string | null>(null);
  const speaker = useSpeaker(speaksReplies(data, model));
  const turn = useTurn(chatId, messages.data, first === null && enabled, speaker);
  const [changeError, setChangeError] = useState<string | null>(null);
  const change = useChatChange(persona.data, setChangeError);
  const scroller = useRef<HTMLDivElement>(null);

  useFirstMessage(first, turn.send);
  useMarkRead(chatId, messages.dataUpdatedAt);
  const running = turn.phase !== "idle";
  const shown = timeline(messages.data ?? [], turn.run, turn.draft);
  const copied = useChatKeys(running, turn.stop, shown);
  const scroll = useScroll(scroller, shown, turn.run?.seq ?? 0, location.hash.slice(1));

  const names = useMemo(
    () =>
      new Map(
        [...(servers.data ?? []), ...(shared.data ?? [])].map((server) => [server.id, server.name])
      ),
    [servers.data, shared.data]
  );
  const actions = running ? undefined : listActions(turn, scroll.latest);

  const cards = useThreadCards(chatId, main, messages.data);
  const conversation = conversationQuery(messages, turn.run !== null);
  // A failed load the conversation shows (with a retry) is not repeated above the composer.
  const problem = conversation.isError ? null : messages.error;

  return (
    <section className="flex h-full flex-col">
      <TabTitle chat={data} shown={shown} />
      <Top
        chat={data}
        persona={persona.data}
        usage={{
          chatId,
          meter: contextUse(shown, model),
          usage: chatUsage(shown, summary.data, messages.earlier),
          summary: summary.data ?? null,
          running,
        }}
      />
      <div className="relative flex min-h-0 flex-1 flex-col">
        <div ref={scroller} className="min-h-0 flex-1 overflow-y-auto">
          <div className="chat-column pt-5 pb-8">
            <QueryState
              query={chat}
              back={{ to: path.home, label: "Your Assistant" }}
              missing="This thread was deleted. If it was closed first, what mattered in it is in Settings, Notes."
            >
              {data ? <Origin chat={data} /> : null}
              <QueryState query={conversation}>
                {main && messages.isSuccess && shown.length === 0 ? <Greeting /> : null}
                <MessageList
                  main={main}
                  between={cards}
                  earlier={
                    messages.earlier
                      ? {
                          busy: messages.loading,
                          load: () => {
                            scroll.keep();
                            messages.more();
                          },
                        }
                      : undefined
                  }
                  messages={shown}
                  writing={writingIds(turn.run, running)}
                  running={running}
                  windowStartId={turn.windowStartId}
                  actions={actions}
                  menu={answerMenu(fork.mutate, setRemembering, features.memory)}
                  summary={summary.data}
                  memoryChatId={features.memory ? chatId : undefined}
                  target={location.hash.slice(1)}
                  titles={turn.run?.titles}
                  servers={names}
                  schedule={scheduleContext(model, persona.data, servers.data)}
                />
              </QueryState>
            </QueryState>
          </div>
        </div>
        <JumpButton shown={scroll.away} onClick={scroll.latest} />
      </div>
      {data ? (
        <Footer
          main={main}
          chat={data}
          persona={persona.data}
          models={models.data}
          alert={footerAlert(turn.alert, problem, messages.moreError, fork.error)}
          unreachable={unreachableNote(turn.run)}
          phase={turn.phase}
          model={model}
          chatId={chatId}
          send={(text, files) => {
            scroll.latest();
            return turn.send(
              text,
              files.flatMap((file) =>
                file.fileId
                  ? [{ fileId: file.fileId, name: file.name, mediaType: file.mediaType }]
                  : []
              )
            );
          }}
          stop={() => void turn.stop()}
          picker={
            <ChatModel
              chat={data}
              models={models.data}
              onChange={(choice) => change(data, choice)}
            />
          }
          tools={
            <ChatTools
              chat={data}
              persona={persona.data}
              servers={servers.data}
              shared={shared.data}
              model={model}
              onChange={(choice) => change(data, choice)}
            />
          }
          settings={
            <RequestSettings
              tags={data.tags}
              providerId={model?.providerId}
              model={model}
              reasoning={data.reasoning}
              onReasoning={(reasoning) => change(data, { reasoning })}
              toolsOn={toolsOn(data, persona.data)}
              onChange={(tags) => change(data, { tags })}
            />
          }
          toolsOff={toolsWarning(toolsOn(data, persona.data), model?.capabilities)}
          changeError={changeError}
          copied={copied}
          speak={{
            on: data.voiceReplies,
            onChange: (on) => {
              // The click lets the reply's audio start later; turning it off silences it.
              if (on) speaker.unlock();
              else speaker.stop();
              change(data, { voiceReplies: on });
            },
          }}
        />
      ) : null}
      <Remember
        text={remembering}
        personaId={data?.personaId ?? null}
        onClose={() => setRemembering(null)}
      />
    </section>
  );
}

/** A thread; each gets its own view, so a run never follows the page to another one. */
export default function ChatPage() {
  const { chatId = "" } = useParams();
  const location = useLocation();
  // The main thread is the assistant's own page.
  const assistant = usePersonas().data?.find((item) => item.id === chatId);
  if (assistant?.privileged) {
    return <Navigate to={`${link.persona(chatId)}${location.hash}`} replace />;
  }
  return <ChatView key={chatId} chatId={chatId} />;
}
