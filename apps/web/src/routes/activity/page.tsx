import type { ChatSummaryResponse, PersonaResponse } from "@copilot/contracts";
import { useQuery } from "@tanstack/react-query";
import { fetchChat } from "@web/api/routes/chats";
import { keys } from "@web/api/routes/keys";
import { Badge } from "@web/components/Badge/Badge";
import Button from "@web/components/Button/Button";
import { chatTitle } from "@web/components/Chats/ChatRow";
import { useChatPages } from "@web/components/Chats/pages";
import { Select } from "@web/components/Form/Select";
import { PageTitle } from "@web/components/Layout/PageTitle";
import { everyone, KIND_LABELS, roleLabel } from "@web/components/Persona/roles";
import { QueryState } from "@web/components/Settings/QueryState";
import { usePersonas } from "@web/hooks/usePersonas";
import {
  type ActivityFilter,
  filterActivity,
  RESULTS,
  type Result,
  resultOf,
} from "@web/routes/activity/activity";
import { newChatLink } from "@web/routes/home/draft";
import path, { link } from "@web/routes/path";
import { ago } from "@web/routes/settings/format";
import { useState } from "react";
import { LuPlus } from "react-icons/lu";
import { Link } from "react-router-dom";

/** The chat a task came from; nothing once that chat is gone. */
function From({ chatId }: { chatId: string | null }) {
  const chat = useQuery({
    queryKey: keys.chat(chatId ?? ""),
    queryFn: ({ signal }) => fetchChat(chatId ?? "", signal),
    enabled: chatId !== null,
  });
  if (!chatId || !chat.data) return null;
  return (
    <>
      {"From "}
      <Link to={link.chat(chatId)} className="text-link relative">
        {chatTitle(chat.data)}
      </Link>
      {" · "}
    </>
  );
}

function TaskRow({
  chat,
  persona,
}: {
  chat: ChatSummaryResponse;
  persona: PersonaResponse | undefined;
}) {
  const result = RESULTS[resultOf(chat)];
  return (
    <li className="relative flex items-center gap-3 px-4 py-3 text-sm hover:bg-raised">
      <span className="w-16 shrink-0">
        {persona ? <Badge>{KIND_LABELS[persona.kind]}</Badge> : null}
      </span>
      <div className="min-w-0 flex-1">
        <p className="font-semibold">
          {/* The whole row opens the chat; the link inside it stays its own. */}
          <Link
            to={link.chat(chat.id)}
            className="break-words after:absolute after:inset-0 focus-visible:outline-none focus-visible:after:outline-2 focus-visible:after:-outline-offset-2 focus-visible:after:outline-accent"
          >
            {[persona?.name, chatTitle(chat)].filter(Boolean).join(", ")}
          </Link>
        </p>
        <p className="text-xs text-muted">
          <From chatId={chat.callerChatId} />
          {ago(chat.updatedAt)}
        </p>
      </div>
      <Badge tone={result.tone}>{result.label}</Badge>
    </li>
  );
}

function People({ all }: { all: PersonaResponse[] }) {
  return (
    <section aria-labelledby="activity-people" className="tile self-start">
      <div className="flex min-h-8 items-center justify-between gap-2">
        <h2 id="activity-people" className="tile-title">
          Assistants and Agents
        </h2>
        <Link
          to={path.agentNew}
          aria-label="New Agent"
          title="New Agent"
          className="icon-button -mr-2 size-8"
        >
          <LuPlus aria-hidden />
        </Link>
      </div>
      {all.every((item) => item.privileged) ? (
        <p className="mt-1.5 text-sm text-muted">None yet. One looks after one area for you.</p>
      ) : (
        <ul className="mt-1.5 divide-y divide-line text-sm">
          {everyone(all)
            .filter((item) => !item.privileged)
            .map((item) => (
              <li key={item.id} className="flex items-center gap-2 py-2">
                <span className="min-w-0 flex-1">
                  <Link to={link.persona(item.id)} className="font-medium hover:underline">
                    {item.name}
                  </Link>
                  <span className="block text-xs text-muted">{roleLabel(item, all)}</span>
                </span>
                <Link to={newChatLink(item.id)} className="button-quiet">
                  Open Chat
                </Link>
              </li>
            ))}
        </ul>
      )}
    </section>
  );
}

/** Activity: the tasks chats handed to other assistants and agents, each a chat of its own. */
export default function ActivityPage() {
  const [filter, setFilter] = useState<ActivityFilter>({ who: "any", result: "any" });
  const pages = useChatPages({ delegated: true });
  const all = usePersonas().data ?? [];
  const shown = filterActivity(pages.chats, filter);
  return (
    <section className="screen max-w-6xl">
      <PageTitle page="Activity" />
      <h1 className="page-title">Activity</h1>
      <p className="mt-1 text-sm text-muted">
        What your assistants asked each other and your agents to do.
      </p>
      <div className="mt-5 grid gap-5 lg:grid-cols-[minmax(0,1fr)_21rem]">
        <div className="min-w-0 space-y-4">
          <div className="grid grid-cols-2 gap-3">
            <Select
              label="Who"
              value={filter.who}
              onChange={(event) => setFilter({ ...filter, who: event.target.value })}
            >
              <option value="any">Anyone</option>
              {all.map((item) => (
                <option key={item.id} value={item.id}>
                  {item.name}
                </option>
              ))}
            </Select>
            <Select
              label="Result"
              value={filter.result}
              onChange={(event) =>
                setFilter({ ...filter, result: event.target.value as Result | "any" })
              }
            >
              <option value="any">Any</option>
              {(Object.keys(RESULTS) as Result[]).map((result) => (
                <option key={result} value={result}>
                  {RESULTS[result].label}
                </option>
              ))}
            </Select>
          </div>
          <QueryState query={pages}>
            {shown.length === 0 ? (
              <div className="empty-state text-sm">
                <p className="font-medium">
                  {pages.chats.length === 0 ? "Nothing Yet" : "Nothing Matches"}
                </p>
                {pages.chats.length === 0 ? (
                  <p className="text-muted">
                    When a chat hands a task to another assistant or an agent, it shows here.
                  </p>
                ) : null}
              </div>
            ) : (
              <ul className="divide-y divide-line overflow-hidden rounded-lg border border-line">
                {shown.map((chat) => (
                  <TaskRow
                    key={chat.id}
                    chat={chat}
                    persona={all.find((item) => item.id === chat.personaId)}
                  />
                ))}
              </ul>
            )}
            {pages.hasNextPage ? (
              <Button
                variant="secondary"
                busy={pages.isFetchingNextPage}
                onClick={() => void pages.fetchNextPage()}
              >
                Show More
              </Button>
            ) : null}
          </QueryState>
        </div>
        <People all={all} />
      </div>
    </section>
  );
}
