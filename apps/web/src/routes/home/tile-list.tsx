import type { ChatSummaryResponse } from "@copilot/contracts";
import { useQuery } from "@tanstack/react-query";
import { fetchChats } from "@web/api/routes/chats";
import { keys } from "@web/api/routes/keys";
import { fetchSchedules } from "@web/api/routes/schedules";
import { ChatDots, chatTitle } from "@web/components/Chats/ChatRow";
import { useChatPages } from "@web/components/Chats/pages";
import { Menu } from "@web/components/Menu/Menu";
import { everyone, KIND_LABELS } from "@web/components/Persona/roles";
import { useFeatures } from "@web/hooks/useFeatures";
import { usePersonas } from "@web/hooks/usePersonas";
import { TILE_LABELS, type TileName } from "@web/routes/home/tiles";
import path, { link } from "@web/routes/path";
import { formatRun } from "@web/routes/schedule/rules";
import { ago } from "@web/routes/settings/format";
import { type ReactNode, useId } from "react";
import { LuBot, LuClock, LuEllipsis, LuEyeOff, LuPlus, LuSparkles } from "react-icons/lu";
import { Link, useNavigate } from "react-router-dom";

/** Lines a card shows. */
const LINES = 4;
/** Runs and delegated chats read for Waiting on You, as the sidebar reads them. */
const COUNTED = 100;

type TileRow = { key: string; to: string; mark?: ReactNode; name: string; detail: string };

function Tile({
  name,
  rows,
  empty,
  ready,
  create,
  onHide,
}: {
  name: TileName;
  rows: TileRow[];
  /** What the card says without rows. */
  empty: string;
  /** The rows were read: `empty` is true, not just early. */
  ready: boolean;
  /** An item that makes a new one. */
  create?: { label: string; to: string };
  onHide: (name: TileName) => void;
}) {
  const id = useId();
  const navigate = useNavigate();
  const title = TILE_LABELS[name];
  return (
    <section aria-labelledby={id} className="tile">
      <div className="flex min-h-8 items-center justify-between gap-2 border-b border-line pb-1">
        <h2 id={id} className="tile-title">
          {title}
        </h2>
        <Menu
          label={`${title} Card`}
          buttonClass="icon-button -mr-2 size-8"
          trigger={
            <>
              <LuEllipsis aria-hidden />
              <span className="sr-only">{`${title} Card`}</span>
            </>
          }
          items={[
            ...(create
              ? [
                  {
                    key: "create",
                    label: create.label,
                    icon: <LuPlus />,
                    onSelect: () => navigate(create.to),
                  },
                ]
              : []),
            {
              key: "hide",
              label: "Hide This Card",
              icon: <LuEyeOff />,
              onSelect: () => onHide(name),
            },
          ]}
        />
      </div>
      {rows.length > 0 ? (
        <ul className="mt-1 divide-y divide-line">
          {rows.slice(0, LINES).map((row) => (
            <li key={row.key}>
              <Link to={row.to} className="tile-row">
                {row.mark}
                <span className="row-label">{row.name}</span>
                <span className="shrink-0 text-xs text-muted">{row.detail}</span>
              </Link>
            </li>
          ))}
        </ul>
      ) : (
        <p className="py-2.5 text-sm text-muted">{ready ? empty : "Loading..."}</p>
      )}
    </section>
  );
}

/** The chats that wait for the user: an approval first, then an unread answer. */
export function waitingChats(...lists: ChatSummaryResponse[][]): ChatSummaryResponse[] {
  const chats = new Map(lists.flat().map((chat) => [chat.id, chat]));
  const all = [...chats.values()].sort((a, b) => b.updatedAt.localeCompare(a.updatedAt));
  return [
    ...all.filter((chat) => chat.awaitingApproval),
    ...all.filter((chat) => chat.unread && !chat.awaitingApproval),
  ];
}

type TileProps = { onHide: (name: TileName) => void };

function Waiting({ onHide }: TileProps) {
  const { specialists } = useFeatures();
  const pinned = useChatPages({ pinned: true });
  const recent = useChatPages({ scheduled: false, pinned: false });
  const runs = useQuery({
    queryKey: keys.runs,
    queryFn: ({ signal }) => fetchChats({ scheduled: true, limit: COUNTED }, signal),
  });
  const activity = useQuery({
    queryKey: keys.activity,
    queryFn: ({ signal }) => fetchChats({ delegated: true, limit: COUNTED }, signal),
    enabled: specialists,
  });
  const delegated = (activity.data?.items ?? []).filter((chat) => chat.awaitingApproval);
  const chats = waitingChats(pinned.chats, recent.chats, runs.data?.items ?? [], delegated);
  return (
    <Tile
      name="waiting"
      onHide={onHide}
      ready={recent.isSuccess && runs.isSuccess}
      empty="Nothing waits for you."
      rows={chats.map((chat) => ({
        key: chat.id,
        to: link.chat(chat.id),
        mark: <ChatDots chat={chat} />,
        name: chatTitle(chat),
        detail: chat.awaitingApproval ? "Approve Tool Call" : "Unread Answer",
      }))}
    />
  );
}

function Schedules({ onHide }: TileProps) {
  const schedules = useQuery({
    queryKey: keys.scheduleList({}),
    queryFn: ({ signal }) => fetchSchedules({}, signal),
  });
  const next = (schedules.data ?? [])
    .flatMap((schedule) => (schedule.nextRunAt ? [{ ...schedule, at: schedule.nextRunAt }] : []))
    .sort((a, b) => a.at.localeCompare(b.at));
  return (
    <Tile
      name="schedules"
      onHide={onHide}
      ready={schedules.isSuccess}
      empty="No runs are planned."
      create={{ label: "New Schedule", to: path.scheduleNew }}
      rows={next.map((schedule) => ({
        key: schedule.id,
        to: link.schedule(schedule.id),
        mark: <LuClock aria-hidden className="size-3.5 shrink-0 text-muted" />,
        name: schedule.name,
        detail: formatRun(schedule.at),
      }))}
    />
  );
}

function Chats({ onHide }: TileProps) {
  const recent = useChatPages({ scheduled: false, pinned: false });
  return (
    <Tile
      name="chats"
      onHide={onHide}
      ready={recent.isSuccess}
      empty="No chats yet."
      rows={recent.chats.map((chat) => ({
        key: chat.id,
        to: link.chat(chat.id),
        name: chatTitle(chat),
        detail: ago(chat.updatedAt),
      }))}
    />
  );
}

function Assistants({ onHide }: TileProps) {
  const personas = usePersonas();
  return (
    <Tile
      name="assistants"
      onHide={onHide}
      ready={personas.isSuccess}
      empty="No assistants yet."
      create={{ label: "New Assistant", to: path.assistantNew }}
      rows={everyone(personas.data ?? []).map((persona) => ({
        key: persona.id,
        to: link.persona(persona.id),
        mark: (
          <span aria-hidden className="flex w-4 justify-center">
            {persona.icon ||
              (persona.kind === "assistant" ? (
                <LuBot className="text-muted" />
              ) : (
                <LuSparkles className="text-muted" />
              ))}
          </span>
        ),
        name: persona.name,
        detail: KIND_LABELS[persona.kind],
      }))}
    />
  );
}

const TILES: Record<TileName, (props: TileProps) => ReactNode> = {
  waiting: Waiting,
  schedules: Schedules,
  chats: Chats,
  assistants: Assistants,
};

/** The home screen's cards, in the user's order. */
export function TileList({ names, onHide }: { names: TileName[] } & TileProps) {
  return (
    <div className="grid grid-cols-[minmax(0,1fr)] gap-4 sm:grid-cols-2">
      {names.map((name) => {
        const Card = TILES[name];
        return <Card key={name} onHide={onHide} />;
      })}
    </div>
  );
}
