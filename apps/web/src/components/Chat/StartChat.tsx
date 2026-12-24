import type {
  CreateChatRequest,
  PersonaResponse,
  ReasoningLevel,
  UpdateChatRequest,
} from "@copilot/contracts";
import { useQuery, useQueryClient } from "@tanstack/react-query";
import { describeError } from "@web/api/errors";
import { createChat, deleteChat, fetchChats, updateChat } from "@web/api/routes/chats";
import { uploadFile } from "@web/api/routes/files";
import { keys } from "@web/api/routes/keys";
import { fetchModels } from "@web/api/routes/models";
import { fetchToolServers } from "@web/api/routes/tool-servers";
import { Composer, type Picked } from "@web/components/Chat/Composer";
import { draftKey, dropStart, keepStart, readStart } from "@web/components/Chat/drafts";
import { RequestSettings } from "@web/components/Chat/RequestSettings";
import { type ToolChoice, ToolsMenu } from "@web/components/Chat/ToolsMenu";
import { TOOLS_OFF_NOTE, toolsWarning } from "@web/components/Chat/tools";
import { FormAlert } from "@web/components/Form/FormAlert";
import { ModelPicker } from "@web/components/ModelPicker/ModelPicker";
import { fitLevel, startModel } from "@web/components/ModelPicker/models";
import { NoModels } from "@web/components/ModelPicker/NoModels";
import { useSharedToolServers } from "@web/hooks/useSharedToolServers";
import { useReadsDocuments } from "@web/hooks/useSwitches";
import type { ChatState } from "@web/routes/chat/page";
import { toolsOn } from "@web/routes/chat/settings";
import type { Attached } from "@web/routes/chat/turn";
import { link } from "@web/routes/path";
import { type ReactNode, useEffect, useRef, useState } from "react";
import { useNavigate } from "react-router-dom";

type StartChatProps = {
  /** Who answers the new chat; the server picks while it is not known. */
  persona?: PersonaResponse | null;
  placeholder?: string;
  /** In the composer's row after the tools (who the new chat screen talks to). */
  extra?: ReactNode;
  /**
   * Where the message being written is kept (`draftKey`); by default its new chat
   * draft. The new chat screen keeps one for every choice, so the text follows a change.
   */
  draft?: string;
};

/**
 * Uploads the picked files to the new chat in order, skipping those `done` already holds (a send
 * that failed part way), and records each one there.
 */
async function uploadAll(
  chatId: string,
  picked: Picked[],
  done: Map<string, Attached>
): Promise<Attached[]> {
  const sent: Attached[] = [];
  for (const item of picked) {
    let file = done.get(item.key);
    if (!file) {
      const saved = await uploadFile({ chatId }, item.file, item.name);
      file = { fileId: saved.id, name: saved.name, mediaType: saved.mediaType };
      done.set(item.key, file);
    }
    sent.push(file);
  }
  return sent;
}

/**
 * The `POST /chats` body of the draft: only what differs from the defaults, so a chat in a persona
 * keeps following the persona's tools unless the draft changed them. `voiceReplies` is Speak
 * replies, sent only when on; `tags` only when the draft names its own (`[]` sends none), so the
 * chat otherwise uses the connection's.
 */
export function draftBody(
  modelId: string,
  persona: Pick<PersonaResponse, "id"> | null | undefined,
  reasoning: ReasoningLevel | null,
  tools: ToolChoice,
  voiceReplies = false,
  tags: string[] | null = null
): CreateChatRequest {
  return {
    modelId,
    ...(persona ? { personaId: persona.id } : {}),
    ...(reasoning !== null ? { reasoning } : {}),
    ...(tools.toolOverrides.length > 0 ? { toolOverrides: tools.toolOverrides } : {}),
    ...(tools.builtinTools !== null ? { builtinTools: tools.builtinTools } : {}),
    ...(voiceReplies ? { voiceReplies: true } : {}),
    ...(tags !== null ? { tags } : {}),
  };
}

/**
 * The `PATCH /chats/{id}` body that brings a chat created by a failed first send in line with the
 * draft as it is now: the model, reasoning, tools, Speak replies, and tags may have changed since.
 */
export function retryBody(
  modelId: string,
  reasoning: ReasoningLevel | null,
  tools: ToolChoice,
  voiceReplies: boolean,
  tags: string[] | null = null
): UpdateChatRequest {
  return {
    modelId,
    reasoning,
    toolOverrides: tools.toolOverrides,
    builtinTools: tools.builtinTools,
    voiceReplies,
    tags,
  };
}

/**
 * The new chat draft: a model (the persona's default, else the model of the most recently updated
 * chat, else the instance's default), its reasoning level, the tools (the persona's, with the
 * draft's changes on top), and the LiteLLM tags (the connection's unless the request settings
 * choose others). The first send creates the chat with
 * the draft, uploads the attached files to it, and opens it, which sends the message, so empty
 * chats never exist. When an upload fails, sending again reuses the chat and the files already
 * uploaded, with the draft's current choices; leaving without a successful send deletes it.
 */
export function StartChat({ persona, placeholder, extra, draft }: StartChatProps) {
  const models = useQuery({ queryKey: keys.models, queryFn: ({ signal }) => fetchModels(signal) });
  const latest = useQuery({
    queryKey: keys.latestChat,
    queryFn: ({ signal }) => fetchChats({ limit: 1 }, signal),
  });
  const servers = useQuery({
    queryKey: keys.toolServers,
    queryFn: ({ signal }) => fetchToolServers(signal),
  });
  const shared = useSharedToolServers();
  const reads = useReadsDocuments();
  const choices = draftKey({ personaId: persona?.id ?? null });
  const [kept] = useState(() => readStart(choices));
  const [choice, setChoice] = useState(kept?.choice);
  const [tools, setTools] = useState<ToolChoice>(
    kept?.tools ?? { toolOverrides: [], builtinTools: null }
  );
  const [alert, setAlert] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [speak, setSpeak] = useState(kept?.speak ?? false);
  const [tags, setTags] = useState<string[] | null>(kept?.tags ?? null);
  const navigate = useNavigate();
  const client = useQueryClient();
  // The chat and uploads of a first send that failed part way, reused when sending again.
  const created = useRef<{ chatId: string; files: Map<string, Attached> } | null>(null);

  // The choices are kept with the message (`Composer`'s draft), so "Add tool server..." or a look
  // at another page never resets them.
  useEffect(() => {
    const changed = tools.toolOverrides.length > 0 || tools.builtinTools !== null;
    if (choice || speak || changed || tags !== null) {
      keepStart(choices, { choice, tools, speak, tags });
    } else dropStart(choices);
  }, [choices, choice, tools, speak, tags]);

  // A chat a failed first send created holds no message: it goes when the draft is left.
  useEffect(
    () => () => {
      const chat = created.current;
      if (!chat) return;
      created.current = null;
      deleteChat(chat.chatId)
        .then(() => client.invalidateQueries({ queryKey: keys.chats }))
        .catch(() => undefined);
    },
    [client]
  );

  const list = models.data ?? [];
  const model = startModel(
    list,
    choice?.modelId,
    persona?.defaultModelId,
    latest.data?.items[0]?.modelId
  );
  const reasoning = fitLevel(model, choice?.reasoning ?? null);
  const toolsOff = toolsWarning(toolsOn(tools, persona), model?.capabilities);
  // Speak replies counts only for a model that answers with audio.
  const voiceReplies = speak && Boolean(model?.capabilities.audioOut);

  async function start(text: string, picked: Picked[]): Promise<boolean> {
    if (!model) return false;
    setBusy(true);
    setAlert(null);
    try {
      if (!created.current) {
        const chat = await createChat(
          draftBody(model.id, persona, reasoning, tools, voiceReplies, tags)
        );
        created.current = { chatId: chat.id, files: new Map() };
        void client.invalidateQueries({ queryKey: keys.chats });
      } else {
        await updateChat(
          created.current.chatId,
          retryBody(model.id, reasoning, tools, voiceReplies, tags)
        );
      }
      const { chatId, files } = created.current;
      const state: ChatState = { text, files: await uploadAll(chatId, picked, files) };
      // The chat now has its first message on the way: it stays, and the draft is done.
      created.current = null;
      dropStart(choices);
      navigate(link.chat(chatId), { state });
      return true;
    } catch (error) {
      setAlert(describeError(error).message);
      return false;
    } finally {
      setBusy(false);
    }
  }

  if (models.isSuccess && list.length === 0) {
    return <NoModels />;
  }

  return (
    <div className="space-y-2">
      <FormAlert>
        {alert ?? (models.isError ? describeError(models.error).message : null)}
      </FormAlert>
      {toolsOff ? <p className="text-sm text-warn">{TOOLS_OFF_NOTE}</p> : null}
      <Composer
        draft={draft ?? choices}
        onSend={start}
        busy={busy}
        disabled={!model}
        placeholder={placeholder}
        capabilities={model?.capabilities}
        reads={reads}
        speak={{ on: speak, onChange: setSpeak }}
        model={
          <ModelPicker
            models={list}
            modelId={model?.id ?? null}
            reasoning={reasoning}
            disabled={!models.isSuccess}
            onChange={(next) => setChoice(next)}
            compact
            shortcut
          />
        }
        tools={
          <ToolsMenu
            servers={servers.data}
            shared={shared.data}
            persona={persona}
            choice={tools}
            onChange={setTools}
            warning={toolsOff}
          />
        }
        settings={
          <RequestSettings
            tags={tags}
            providerId={model?.providerId}
            model={model}
            reasoning={reasoning}
            onReasoning={(next) => setChoice({ modelId: model?.id ?? "", reasoning: next })}
            toolsOn={toolsOn(tools, persona)}
            onChange={setTags}
          />
        }
        context={extra}
      />
    </div>
  );
}
