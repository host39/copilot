import { useQueries } from "@tanstack/react-query";
import { fetchChat } from "@web/api/routes/chats";
import { keys } from "@web/api/routes/keys";
import { chatTitle } from "@web/components/Chats/ChatRow";
import { useChatPages } from "@web/components/Chats/pages";
import { Picks } from "@web/components/Form/Picks";

/** Picks some of the user's chats. */
export function ChatPicks({
  value,
  onChange,
  self,
}: {
  value: string[];
  onChange: (value: string[]) => void;
  /** The chat this is for, which is not offered. */
  self?: string;
}) {
  const recent = useChatPages({ scheduled: false, closed: false }, true);
  // Picked chats that are not on the first page are read one by one, for their titles.
  const listed = new Map(recent.chats.map((chat) => [chat.id, chatTitle(chat)]));
  const others = value.filter((id) => recent.isSuccess && !listed.has(id));
  const found = useQueries({
    queries: others.map((id) => ({
      queryKey: keys.chat(id),
      queryFn: ({ signal }: { signal: AbortSignal }) => fetchChat(id, signal),
    })),
  });
  const title = (id: string) => {
    const chat = found[others.indexOf(id)]?.data;
    return listed.get(id) ?? (chat ? chatTitle(chat) : "Thread");
  };
  return (
    <>
      <Picks
        label="Add Thread"
        placeholder="Choose a Thread"
        value={value}
        title={title}
        options={recent.chats
          .filter((chat) => chat.id !== self)
          .map((chat) => ({ id: chat.id, label: chatTitle(chat) }))}
        onChange={onChange}
      />
      {recent.hasNextPage ? (
        <button
          type="button"
          className="text-link text-sm"
          disabled={recent.isFetchingNextPage}
          onClick={() => void recent.fetchNextPage()}
        >
          Load Older Threads
        </button>
      ) : null}
    </>
  );
}
