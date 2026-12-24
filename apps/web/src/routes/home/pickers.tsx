import type { ProjectResponse } from "@copilot/contracts";
import { Menu } from "@web/components/Menu/Menu";
import type { ReactNode } from "react";
import { LuBot, LuChevronDown, LuFolder, LuFolderX } from "react-icons/lu";

/**
 * A quiet button in the composer's row, like the model's, with a list to choose from. Its name
 * shows from small tablets up; phones keep the icon, or the choice's emoji.
 */
function Picker({
  label,
  items,
  chosen,
  none,
  icon,
  onPick,
}: {
  label: string;
  items: ProjectResponse[];
  chosen: ProjectResponse | null;
  /** The first item, which chooses none of `items`. */
  none: { label: string; icon: ReactNode };
  /** For an item without an emoji. */
  icon: ReactNode;
  /** Runs for a different choice only, with `""` for none. */
  onPick: (id: string) => void;
}) {
  const pick = (id: string) => {
    if (id !== (chosen?.id ?? "")) onPick(id);
  };
  return (
    <Menu
      label={label}
      side="adaptive"
      align="start"
      buttonClass="composer-chip"
      trigger={
        <>
          <span aria-hidden className="shrink-0 text-muted">
            {chosen?.icon || icon}
          </span>
          <span className="sr-only sm:not-sr-only sm:truncate">
            <span className="sr-only">{`${label}: `}</span>
            {chosen ? chosen.name : none.label}
          </span>
          <LuChevronDown aria-hidden className="size-3.5 shrink-0 text-muted" />
        </>
      }
      items={[
        { key: "none", ...none, checked: chosen === null, onSelect: () => pick("") },
        ...items.map((item) => ({
          key: item.id,
          label: item.name,
          icon: item.icon ? <span>{item.icon}</span> : icon,
          checked: item.id === chosen?.id,
          onSelect: () => pick(item.id),
        })),
      ]}
    />
  );
}

/**
 * Who answers the new chat, once the user has assistants of their own, and its project. A chat has
 * one or the other, so a choice in one list replaces that of the other.
 */
export function ChatPickers({
  assistants,
  projects,
  chosen,
  onPick,
}: {
  assistants: ProjectResponse[];
  projects: ProjectResponse[];
  chosen: ProjectResponse | null;
  onPick: (id: string) => void;
}) {
  const among = (items: ProjectResponse[]) => items.find((item) => item.id === chosen?.id) ?? null;
  return (
    <>
      {assistants.length > 0 ? (
        <Picker
          label="Assistant"
          items={assistants}
          chosen={among(assistants)}
          none={{ label: "Copilot", icon: <LuBot /> }}
          icon={<LuBot className="size-4" />}
          onPick={onPick}
        />
      ) : null}
      <Picker
        label="Project"
        items={projects}
        chosen={among(projects)}
        none={{ label: "No Project", icon: <LuFolderX /> }}
        icon={<LuFolder className="size-4" />}
        onPick={onPick}
      />
    </>
  );
}
