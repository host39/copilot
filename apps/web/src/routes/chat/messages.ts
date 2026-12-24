// The saved messages of a chat as the screen holds them: from some turn on to the newest, with
// earlier turns added in front when they are asked for.

import type { MessageListResponse } from "@copilot/contracts";
import {
  type QueryClient,
  queryOptions,
  useMutation,
  useQuery,
  useQueryClient,
} from "@tanstack/react-query";
import { fetchMessages } from "@web/api/routes/chats";
import { keys } from "@web/api/routes/keys";
import { anchoredMessage } from "@web/routes/search/highlight";
import { useEffect, useRef } from "react";

/** The newest turns, or everything from the first message already on screen when read again. */
export const messagesQuery = (client: QueryClient, chatId: string) => {
  const queryKey = keys.chatMessages(chatId);
  return queryOptions({
    queryKey,
    queryFn: ({ signal }) => {
      const from = client.getQueryData<MessageListResponse>(queryKey)?.items[0]?.id;
      return fetchMessages(chatId, { from }, signal);
    },
  });
};

/** `current` with the turns `part` was read for in front, unless its start changed meanwhile. */
export function joined(
  part: MessageListResponse,
  before: string,
  current: MessageListResponse | undefined
): MessageListResponse | undefined {
  if (current?.items[0]?.id !== before) return current;
  return { items: [...part.items, ...current.items], earlier: part.earlier };
}

/**
 * The messages, and `more` for the turns before them. A search result's message (`hash`) that is
 * not among them is read with every message after it.
 */
export function useMessages(chatId: string, hash: string, enabled: boolean) {
  const client = useQueryClient();
  const query = useQuery({ ...messagesQuery(client, chatId), enabled });
  const page = query.data;
  const first = page?.items[0]?.id;
  const { mutate, isPending, error } = useMutation({
    mutationFn: async ({ before, from }: { before: string; from?: string }) => {
      const key = keys.chatMessages(chatId);
      const part = await fetchMessages(chatId, { before, from });
      client.setQueryData<MessageListResponse>(key, (current) => joined(part, before, current));
      // A read on its way would bring back only what was on screen when it started.
      if (client.isFetching({ queryKey: key, exact: true })) {
        void client.invalidateQueries({ queryKey: key });
      }
    },
  });

  const looked = useRef("");
  const target = anchoredMessage(hash);
  const missing =
    target !== null && page?.earlier && !page.items.some((message) => message.id === target);
  useEffect(() => {
    if (!missing || !first || looked.current === target) return;
    looked.current = target;
    mutate({ before: first, from: target });
  }, [first, missing, mutate, target]);

  return {
    ...query,
    data: page?.items,
    earlier: page?.earlier ?? false,
    more: () => {
      if (first && !isPending) mutate({ before: first });
    },
    loading: isPending,
    moreError: error,
  };
}
