import type { PersonaResponse } from "@copilot/contracts";
import { Menu } from "@web/components/Menu/Menu";
import { everyone } from "@web/components/Persona/roles";
import { LuBot, LuChevronDown, LuSparkles } from "react-icons/lu";

function icon(persona: PersonaResponse | null) {
  if (persona?.icon) return <span>{persona.icon}</span>;
  return persona?.kind === "agent" ? (
    <LuSparkles className="size-4" />
  ) : (
    <LuBot className="size-4" />
  );
}

/**
 * Who answers the new chat: a quiet button in the composer's row, like the model's, with the
 * assistants and agents to choose from. The name shows from small tablets up; phones keep the icon.
 */
export function PersonaPicker({
  all,
  chosen,
  onPick,
}: {
  all: PersonaResponse[];
  chosen: PersonaResponse | null;
  /** Runs for a different choice only. */
  onPick: (id: string) => void;
}) {
  if (!chosen) return null;
  return (
    <Menu
      label="Talk To"
      side="adaptive"
      align="start"
      buttonClass="composer-chip"
      trigger={
        <>
          <span aria-hidden className="shrink-0 text-muted">
            {icon(chosen)}
          </span>
          <span className="sr-only sm:not-sr-only sm:truncate">
            <span className="sr-only">Talk To: </span>
            {chosen.name}
          </span>
          <LuChevronDown aria-hidden className="size-3.5 shrink-0 text-muted" />
        </>
      }
      items={everyone(all).map((item) => ({
        key: item.id,
        label: item.name,
        icon: icon(item),
        checked: item.id === chosen.id,
        onSelect: () => {
          if (item.id !== chosen.id) onPick(item.id);
        },
      }))}
    />
  );
}
