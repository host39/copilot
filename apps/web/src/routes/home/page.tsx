import { useQuery } from "@tanstack/react-query";
import { keys } from "@web/api/routes/keys";
import { fetchProjects } from "@web/api/routes/projects";
import { useUser } from "@web/auth/session";
import Button from "@web/components/Button/Button";
import { draftKey } from "@web/components/Chat/drafts";
import { StartChat } from "@web/components/Chat/StartChat";
import { Modal } from "@web/components/Dialog/Modal";
import { PageTitle } from "@web/components/Layout/PageTitle";
import { Menu } from "@web/components/Menu/Menu";
import { usePhone } from "@web/hooks/usePhone";
import { TileEditor } from "@web/routes/home/customize";
import { PROJECT_PARAM } from "@web/routes/home/draft";
import { greeting } from "@web/routes/home/greeting";
import { TileList } from "@web/routes/home/tile-list";
import { readTiles, saveTiles, type TileChoice } from "@web/routes/home/tiles";
import { useState } from "react";
import { LuChevronDown, LuFolder, LuFolderX } from "react-icons/lu";
import { useSearchParams } from "react-router-dom";

/**
 * Home and new chat: the default screen, a greeting, the composer (at the bottom on phones), and
 * the cards the user chose. The draft holds the project (chosen under the composer), the
 * model, and the reasoning level (in the composer); the first message creates the chat.
 */
export default function HomePage() {
  const [params, setParams] = useSearchParams();
  const projectId = params.get(PROJECT_PARAM) ?? "";
  const projects = useQuery({
    queryKey: keys.projectList({}),
    queryFn: ({ signal }) => fetchProjects({}, signal),
  });
  const project = projects.data?.find((item) => item.id === projectId) ?? null;
  const user = useUser();
  // The time of day when the screen opened; it does not change under the user's eyes.
  const [now] = useState(() => new Date());
  const [tiles, setTiles] = useState(readTiles);
  const [customizing, setCustomizing] = useState(false);
  const phone = usePhone();
  const pick = (next: string) =>
    setParams(next ? { [PROJECT_PARAM]: next } : {}, { replace: true });

  // The project of the new chat: a quiet button in the composer's row, like the model's (its
  // name shows from small tablets up; phones keep the folder, or the project's emoji).
  const choose = (
    <Menu
      label="Project"
      side="adaptive"
      align="start"
      buttonClass="composer-chip"
      trigger={
        <>
          {project?.icon ? (
            <span aria-hidden>{project.icon}</span>
          ) : (
            <LuFolder aria-hidden className="size-4 shrink-0 text-muted" />
          )}
          <span className="sr-only sm:not-sr-only sm:truncate">
            <span className="sr-only">Project: </span>
            {project ? project.name : "No Project"}
          </span>
          <LuChevronDown aria-hidden className="size-3.5 shrink-0 text-muted" />
        </>
      }
      items={[
        {
          key: "none",
          label: "No Project",
          icon: <LuFolderX />,
          checked: project === null,
          onSelect: () => pick(""),
        },
        ...(projects.data ?? []).map((item) => ({
          key: item.id,
          label: item.name,
          icon: item.icon ? <span>{item.icon}</span> : <LuFolder />,
          checked: item.id === project?.id,
          onSelect: () => pick(item.id),
        })),
      ]}
    />
  );

  const change = (next: TileChoice[]) => {
    saveTiles(next);
    setTiles(next);
  };
  const shown = tiles.filter((tile) => tile.shown).map((tile) => tile.name);
  const start = (
    <StartChat
      key={project?.id ?? "standalone"}
      project={project}
      placeholder={project ? `Start a chat in ${project.name}` : "How can I help you today?"}
      extra={choose}
      draft={draftKey({ projectId: null })}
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
            {project ? <p className="text-sm text-muted">{`New Chat in ${project.name}`}</p> : null}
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
