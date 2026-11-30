import { useQuery } from "@tanstack/react-query";
import { keys } from "@web/api/routes/keys";
import { fetchProjects } from "@web/api/routes/projects";
import { useUser } from "@web/auth/session";
import { draftKey } from "@web/components/Chat/drafts";
import { StartChat } from "@web/components/Chat/StartChat";
import { PageTitle } from "@web/components/Layout/PageTitle";
import { Menu } from "@web/components/Menu/Menu";
import { PROJECT_PARAM } from "@web/routes/home/draft";
import { greeting } from "@web/routes/home/greeting";
import type { StartState } from "@web/routes/welcome/setup";
import { useState } from "react";
import { LuChevronDown, LuFolder, LuFolderX } from "react-icons/lu";
import { useLocation, useSearchParams } from "react-router-dom";

/**
 * New chat: the default screen, a greeting over the composer (centered on wide screens, the
 * composer at the bottom on phones). The draft holds the project (chosen under the composer), the
 * model, and the reasoning level (in the composer); the first message creates the chat.
 */
export default function HomePage() {
  const [params, setParams] = useSearchParams();
  const projectId = params.get(PROJECT_PARAM) ?? "";
  const projects = useQuery({
    queryKey: keys.projectList({}),
    queryFn: ({ signal }) => fetchProjects({}, signal),
  });
  // The first-run setup opens this screen with the model it turned on.
  const setup = useLocation().state as StartState | null;
  const project = projects.data?.find((item) => item.id === projectId) ?? null;
  const user = useUser();
  // The time of day when the screen opened; it does not change under the user's eyes.
  const [now] = useState(() => new Date());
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
            {project ? project.name : "No project"}
          </span>
          <LuChevronDown aria-hidden className="size-3.5 shrink-0 text-muted" />
        </>
      }
      items={[
        {
          key: "none",
          label: "No project",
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

  return (
    <section className="chat-column flex h-full flex-col pt-6 pb-[max(0.5rem,env(safe-area-inset-bottom))]">
      <PageTitle page="New Chat" />
      <div aria-hidden className="flex-1" />
      <div className="flex flex-col items-center gap-3 text-center">
        <img src="/icons/icon.svg" alt="" className="size-10" />
        <h1 className="text-2xl font-medium tracking-tight text-fg sm:text-3xl">
          {greeting(now, user.displayName)}
        </h1>
        {project ? <p className="text-sm text-muted">{`New chat in ${project.name}`}</p> : null}
      </div>
      {/* Phones keep the composer at the bottom; wider screens hold it under the greeting. */}
      <div aria-hidden className="flex-1 sm:h-8 sm:flex-none" />
      <StartChat
        key={project?.id ?? "standalone"}
        project={project}
        preferred={setup?.modelId}
        placeholder={project ? `Start a chat in ${project.name}` : "How can I help you today?"}
        extra={choose}
        draft={draftKey({ projectId: null })}
      />
      <div aria-hidden className="hidden sm:block sm:flex-[1.4]" />
    </section>
  );
}
