import type { ProjectPluginResponse, ProjectResponse } from "@copilot/contracts";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { describeError } from "@web/api/errors";
import { keys } from "@web/api/routes/keys";
import { chooseProjectPlugin, fetchProjectPlugins } from "@web/api/routes/plugins";
import { Badge } from "@web/components/Badge/Badge";
import { FormAlert } from "@web/components/Form/FormAlert";
import { Select } from "@web/components/Form/Select";
import { TYPE_LABELS } from "@web/components/Plugins/plugins";
import { ProjectTile, TileLines } from "@web/components/Project/ProjectTile";
import path from "@web/routes/path";
import { Link } from "react-router-dom";

/** A choice's value in the select: the plugin's own switch, or on or off for this project. */
export const CHOICES = [
  { value: "", choice: null, label: "Default" },
  { value: "on", choice: true, label: "On in This Project" },
  { value: "off", choice: false, label: "Off in This Project" },
] as const;

export function PluginChoices({
  items,
  busy,
  onChoose,
}: {
  items: ProjectPluginResponse[];
  busy: boolean;
  onChoose: (pluginId: string, choice: boolean | null) => void;
}) {
  return (
    <div className="space-y-4">
      {items.map(({ plugin, choice }) => (
        <Select
          key={plugin.id}
          label={plugin.plugin.name}
          hint={`${TYPE_LABELS[plugin.plugin.type]}. ${plugin.plugin.description}`}
          value={CHOICES.find((item) => item.choice === choice)?.value ?? ""}
          disabled={busy}
          onChange={(event) =>
            onChoose(
              plugin.id,
              CHOICES.find((item) => item.value === event.target.value)?.choice ?? null
            )
          }
        >
          {CHOICES.map((item) => (
            <option key={item.value} value={item.value}>
              {item.choice === null ? `Default (${plugin.enabled ? "On" : "Off"})` : item.label}
            </option>
          ))}
        </Select>
      ))}
    </div>
  );
}

/** Which installed plugins apply to the project's chats. Plugins with a tool server are among its tools. */
export default function ProjectPlugins({ project }: { project: ProjectResponse }) {
  const client = useQueryClient();
  const queryKey = keys.projectPlugins(project.id);
  const plugins = useQuery({
    queryKey,
    queryFn: ({ signal }) => fetchProjectPlugins(project.id, signal),
  });
  const choose = useMutation({
    mutationFn: ({ id, choice }: { id: string; choice: boolean | null }) =>
      chooseProjectPlugin(project.id, id, choice),
    onSuccess: (list) => client.setQueryData(queryKey, list),
  });
  const items = (plugins.data ?? []).filter((item) => !item.plugin.toolServerId);
  const failure = plugins.error ?? choose.error;
  return (
    <ProjectTile
      title="Plugins"
      form={
        items.length === 0
          ? undefined
          : () => (
              <>
                <FormAlert>{choose.error ? describeError(choose.error).message : null}</FormAlert>
                <PluginChoices
                  items={items}
                  busy={choose.isPending}
                  onChoose={(id, choice) => choose.mutate({ id, choice })}
                />
              </>
            )
      }
    >
      <FormAlert>{failure ? describeError(failure).message : null}</FormAlert>
      <TileLines
        empty={plugins.isPending ? "Loading..." : "No plugins installed."}
        items={items.map(({ plugin, enabled }) => ({
          key: plugin.id,
          name: plugin.plugin.name,
          mark: <Badge tone={enabled ? "ok" : "neutral"}>{enabled ? "On" : "Off"}</Badge>,
        }))}
      />
      {plugins.isSuccess && items.length === 0 ? (
        <Link to={path.plugins} className="text-link mt-1.5 inline-block">
          Open Plugins
        </Link>
      ) : null}
    </ProjectTile>
  );
}
