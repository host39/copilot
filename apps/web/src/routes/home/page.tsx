import { useUser } from "@web/auth/session";
import Button from "@web/components/Button/Button";
import { draftKey } from "@web/components/Chat/drafts";
import { StartChat } from "@web/components/Chat/StartChat";
import { Modal } from "@web/components/Dialog/Modal";
import { PageTitle } from "@web/components/Layout/PageTitle";
import { firstAssistant } from "@web/components/Persona/roles";
import { usePersonas } from "@web/hooks/usePersonas";
import { usePhone } from "@web/hooks/usePhone";
import { TileEditor } from "@web/routes/home/customize";
import { PERSONA_PARAM } from "@web/routes/home/draft";
import { greeting } from "@web/routes/home/greeting";
import { PersonaPicker } from "@web/routes/home/pickers";
import { TileList } from "@web/routes/home/tile-list";
import { readTiles, saveTiles, type TileChoice } from "@web/routes/home/tiles";
import { useState } from "react";
import { useSearchParams } from "react-router-dom";

/**
 * Home and new chat: the default screen, a greeting, the composer (at the bottom on phones), and
 * the cards the user chose. The draft holds the assistant or agent (chosen under the
 * composer), the model, and the reasoning level (in the composer); the first message creates the
 * chat.
 */
export default function HomePage() {
  const [params, setParams] = useSearchParams();
  const personaId = params.get(PERSONA_PARAM) ?? "";
  const personas = usePersonas();
  const all = personas.data ?? [];
  const chosen = all.find((item) => item.id === personaId) ?? null;
  const persona = chosen ?? firstAssistant(all);
  const user = useUser();
  // The time of day when the screen opened; it does not change under the user's eyes.
  const [now] = useState(() => new Date());
  const [tiles, setTiles] = useState(readTiles);
  const [customizing, setCustomizing] = useState(false);
  const phone = usePhone();
  const pick = (next: string) => setParams({ [PERSONA_PARAM]: next }, { replace: true });

  const change = (next: TileChoice[]) => {
    saveTiles(next);
    setTiles(next);
  };
  const shown = tiles.filter((tile) => tile.shown).map((tile) => tile.name);
  // A chat asked for by its address waits for that name, so it never starts with another one.
  const start =
    personaId && personas.isPending ? null : (
      <StartChat
        key={persona?.id ?? "first"}
        persona={persona}
        placeholder={persona ? `Message ${persona.name}` : "How can I help you today?"}
        extra={<PersonaPicker all={all} chosen={persona} onPick={pick} />}
        draft={draftKey({ personaId: null })}
      />
    );

  return (
    <section className="flex h-full flex-col">
      <PageTitle page="New Chat" />
      <div className="min-h-0 flex-1 overflow-y-auto">
        <div className="mx-auto flex w-full max-w-[54rem] flex-col px-4 pt-4 pb-8 sm:px-6">
          <div className="hidden justify-end sm:flex">
            <Button variant="secondary" onClick={() => setCustomizing(true)}>
              Customize Home
            </Button>
          </div>
          <div className="mt-4 mb-6 flex flex-col items-center gap-3 text-center sm:mt-8">
            <img src="/icons/icon.svg" alt="" className="size-12 rounded-lg sm:hidden" />
            <h1 className="text-[1.625rem] font-semibold sm:text-[2rem]">
              {greeting(now, user.displayName)}
            </h1>
            {chosen ? <p className="text-sm text-muted">{`New Chat with ${chosen.name}`}</p> : null}
          </div>
          {phone ? null : <div className="mb-8">{start}</div>}
          <TileList
            names={shown}
            onHide={(name) =>
              change(tiles.map((tile) => (tile.name === name ? { ...tile, shown: false } : tile)))
            }
          />
          <button
            type="button"
            className="text-link mx-auto mt-6 min-h-10 text-sm sm:hidden"
            onClick={() => setCustomizing(true)}
          >
            Customize Home
          </button>
        </div>
      </div>
      {/* Phones keep the composer at the bottom, under the cards. */}
      {phone ? (
        <div className="border-t border-line px-3 pt-2 pb-[max(0.5rem,env(safe-area-inset-bottom))]">
          {start}
        </div>
      ) : null}
      <Modal open={customizing} title="Customize Home" onClose={() => setCustomizing(false)}>
        <p className="mb-2 text-sm text-muted">Each device keeps its own choice.</p>
        <TileEditor tiles={tiles} onChange={change} />
      </Modal>
    </section>
  );
}
