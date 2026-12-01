import type { ChatSummaryResponse } from "@copilot/contracts";
import { useMutation, useQueryClient } from "@tanstack/react-query";
import { describeError } from "@web/api/errors";
import { deleteChat, updateChat } from "@web/api/routes/chats";
import { keys } from "@web/api/routes/keys";
import { chatTitle } from "@web/components/Chats/ChatRow";
import { ConfirmDialog } from "@web/components/Dialog/ConfirmDialog";
import { Menu } from "@web/components/Menu/Menu";
import { useChatSaved } from "@web/routes/chat/dialogs";
import path, { link } from "@web/routes/path";
import { useState } from "react";
import { LuEllipsis, LuPin, LuPinOff, LuTrash2 } from "react-icons/lu";
import { useLocation, useNavigate } from "react-router-dom";

/**
 * A sidebar chat row's `...` menu: Pin or Unpin, and Delete after a confirmation (leaving the
 * chat when it is the one open). With a mouse it shows on hover and on the open chat's row; touch
 * screens show it on the open chat's row, and the chat's own title menu has every action.
 */
export function RowMenu({ chat }: { chat: ChatSummaryResponse }) {
  const saved = useChatSaved();
  const client = useQueryClient();
  const navigate = useNavigate();
  const location = useLocation();
  const [confirming, setConfirming] = useState(false);
  const pin = useMutation({
    mutationFn: () => updateChat(chat.id, { pinned: !chat.pinned }),
    onSuccess: (result) => saved(result),
  });
  const remove = useMutation({
    mutationFn: () => deleteChat(chat.id),
    onSuccess: () => {
      setConfirming(false);
      client.removeQueries({ queryKey: keys.chat(chat.id) });
      void client.invalidateQueries({ queryKey: [...keys.chats, "list"] });
      void client.invalidateQueries({ queryKey: keys.runs });
      if (location.pathname === link.chat(chat.id)) navigate(path.home, { replace: true });
    },
  });
  const title = chatTitle(chat);
  return (
    <>
      {/* Centered without a transform, which would make a stacking context: the open list then
          stays above the rows below it. */}
      <div className="absolute inset-y-0 right-1 my-auto h-7 pointer-coarse:h-9">
        <Menu
          label={`Actions for ${title}`}
          buttonClass="row-action pointer-events-none bg-raised opacity-0 focus-visible:pointer-events-auto focus-visible:opacity-100 aria-expanded:pointer-events-auto aria-expanded:opacity-100 group-has-[[aria-current=page]]/row:pointer-events-auto group-has-[[aria-current=page]]/row:opacity-100 pointer-fine:group-hover/row:pointer-events-auto pointer-fine:group-hover/row:opacity-100"
          trigger={
            <>
              <LuEllipsis aria-hidden />
              <span className="sr-only">{`Actions for ${title}`}</span>
            </>
          }
          items={[
            {
              key: "pin",
              label: chat.pinned ? "Unpin" : "Pin",
              icon: chat.pinned ? <LuPinOff /> : <LuPin />,
              onSelect: () => pin.mutate(),
            },
            {
              key: "delete",
              label: "Delete",
              icon: <LuTrash2 />,
              tone: "danger",
              onSelect: () => {
                remove.reset();
                setConfirming(true);
              },
            },
          ]}
        />
      </div>
      {/* Mounted only while asked, so a long list does not hold a dialog per row. */}
      {confirming ? (
        <ConfirmDialog
          open
          title="Delete Chat?"
          confirm="Delete Chat"
          busy={remove.isPending}
          error={remove.error ? describeError(remove.error).message : undefined}
          onConfirm={() => remove.mutate()}
          onCancel={() => setConfirming(false)}
        >
          <p>{`"${title}" is deleted with its messages and attachments.`}</p>
        </ConfirmDialog>
      ) : null}
    </>
  );
}
