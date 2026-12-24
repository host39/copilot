import type { ChatMemoryResponse } from "@copilot/contracts";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { describeError } from "@web/api/errors";
import { keys } from "@web/api/routes/keys";
import { fetchChatMemories, setChatMemory } from "@web/api/routes/memories";
import { FormAlert } from "@web/components/Form/FormAlert";
import { Switch } from "@web/components/Form/Switch";
import { QueryState } from "@web/components/Settings/QueryState";
import path from "@web/routes/path";
import { Link } from "react-router-dom";

/** The memories that apply to a chat, and turning one on or off for it. */
function useChatMemories(chatId: string) {
  const client = useQueryClient();
  const queryKey = keys.chatMemories(chatId);
  const memories = useQuery({
    queryKey,
    queryFn: ({ signal }) => fetchChatMemories(chatId, signal),
  });
  const change = useMutation({
    mutationFn: ({ id, enabled }: { id: string; enabled: boolean }) =>
      setChatMemory(chatId, id, enabled),
    onSuccess: (list: ChatMemoryResponse[]) => client.setQueryData(queryKey, list),
  });
  return { memories, change };
}

/** The memories an answer was given (`ids`), each with Turn Off Here for the rest of the chat. */
export function MemoriesUsed({ chatId, ids }: { chatId: string; ids: string[] }) {
  const { memories, change } = useChatMemories(chatId);
  if (memories.isPending) return <p className="text-sm text-muted">Loading...</p>;
  const used = (memories.data ?? []).filter((item) => ids.includes(item.memory.id));
  const gone = ids.length - used.length;
  return (
    <>
      <ul className="divide-y divide-line text-sm">
        {used.map(({ memory, enabled }) => (
          <li key={memory.id} className="flex items-start gap-3 py-1.5">
            <span className="min-w-0 flex-1 break-words">{memory.content}</span>
            <button
              type="button"
              className="text-link shrink-0"
              disabled={change.isPending}
              onClick={() => change.mutate({ id: memory.id, enabled: !enabled })}
            >
              {enabled ? "Turn Off Here" : "Turn On Here"}
            </button>
          </li>
        ))}
      </ul>
      {gone > 0 && !memories.isError ? (
        <p className="text-xs text-muted">
          {gone === 1 ? "1 memory was deleted since." : `${gone} memories were deleted since.`}
        </p>
      ) : null}
      <FormAlert>
        {memories.error || change.error
          ? describeError(memories.error ?? change.error).message
          : null}
      </FormAlert>
    </>
  );
}

/** Every memory of a chat with a switch, in the chat's Memories sheet. */
export default function ChatMemories({ chatId }: { chatId: string }) {
  const { memories, change } = useChatMemories(chatId);
  const list = memories.data ?? [];
  return (
    <QueryState query={memories}>
      <p className="text-sm text-muted">
        What this thread knows about you. A switch counts for this thread only, from its next
        message.
      </p>
      <FormAlert>{change.error ? describeError(change.error).message : null}</FormAlert>
      <ul className="mt-3 divide-y divide-line border-y border-line empty:hidden">
        {list.map(({ memory, enabled }) => (
          <li key={memory.id} className="py-2.5">
            <Switch
              label={memory.content}
              hint={memory.personaId ? "Only Here" : "All Threads"}
              checked={enabled}
              disabled={change.isPending}
              onChange={(event) => change.mutate({ id: memory.id, enabled: event.target.checked })}
            />
          </li>
        ))}
      </ul>
      {list.length === 0 ? <p className="mt-3 text-sm">No memories apply to this chat.</p> : null}
      <Link to={path.memory} className="text-link mt-4 inline-block text-sm">
        Manage Memories
      </Link>
    </QueryState>
  );
}
