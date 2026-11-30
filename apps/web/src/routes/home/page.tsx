import { useQuery } from "@tanstack/react-query";
import { keys } from "@web/api/routes/keys";
import { fetchProjects } from "@web/api/routes/projects";
import { useUser } from "@web/auth/session";
import { draftKey } from "@web/components/Chat/drafts";
import { StartChat } from "@web/components/Chat/StartChat";
import { PageTitle } from "@web/components/Layout/PageTitle";
import { PROJECT_PARAM } from "@web/routes/home/draft";
import { greeting } from "@web/routes/home/greeting";
import { projectLabel } from "@web/routes/project/forms";
import type { StartState } from "@web/routes/welcome/setup";
import { useId, useState } from "react";
import { LuFolder } from "react-icons/lu";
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
  const id = useId();
  const user = useUser();
  // The time of day when the screen opened; it does not change under the user's eyes.
  const [now] = useState(() => new Date());

  const choose = (
    <div className="flex justify-center">
      <label htmlFor={id} className="sr-only">
        Project
      </label>
      <div className="relative">
        <LuFolder aria-hidden className="input-icon z-10" />
        <select
          id={id}
          value={project?.id ?? ""}
          disabled={!projects.isSuccess}
          onChange={(event) =>
            setParams(event.target.value ? { [PROJECT_PARAM]: event.target.value } : {}, {
              replace: true,
            })
          }
          className="min-h-10 max-w-64 truncate rounded-md border border-line bg-canvas pr-3 pl-8 text-sm text-muted hover:text-fg"
        >
          <option value="">No project</option>
          {(projects.data ?? []).map((item) => (
            <option key={item.id} value={item.id}>
              {projectLabel(item)}
            </option>
          ))}
        </select>
      </div>
    </div>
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
