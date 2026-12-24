import type { PluginReviewResponse, PluginSummary } from "@copilot/contracts";
import { useMutation, useQuery } from "@tanstack/react-query";
import { describeError } from "@web/api/errors";
import { keys } from "@web/api/routes/keys";
import {
  deletePlugin,
  enablePlugin,
  fetchPlugin,
  fetchPlugins,
  reviewUpgrade,
  upgradePlugin,
} from "@web/api/routes/plugins";
import { Badge } from "@web/components/Badge/Badge";
import { ConfirmDialog } from "@web/components/Dialog/ConfirmDialog";
import { Modal } from "@web/components/Dialog/Modal";
import { FormAlert } from "@web/components/Form/FormAlert";
import { Switch } from "@web/components/Form/Switch";
import { Menu } from "@web/components/Menu/Menu";
import { PluginReview, PluginText } from "@web/components/Plugins/PluginReview";
import { refLabel, TYPE_LABELS, usePluginsChanged } from "@web/components/Plugins/plugins";
import { QueryState } from "@web/components/Settings/QueryState";
import { SettingsPage } from "@web/components/Settings/SettingsPage";
import { canRunPlugins, forgetPlugin } from "@web/devices/plugins";
import { serversChanged } from "@web/devices/programs";
import { useSettingsQuery } from "@web/hooks/useSwitches";
import path, { link } from "@web/routes/path";
import { useState } from "react";
import { LuEllipsis, LuFileText, LuRefreshCw, LuTrash2 } from "react-icons/lu";
import { Link } from "react-router-dom";

/** An installed plugin with its text as it was reviewed. */
function Installed({ id }: { id: string }) {
  const plugin = useQuery({
    queryKey: keys.plugin(id),
    queryFn: ({ signal }) => fetchPlugin(id, signal),
  });
  return (
    <QueryState query={plugin}>
      {plugin.data ? (
        <PluginText review={{ ...plugin.data.plugin, content: plugin.data.content }} />
      ) : null}
    </QueryState>
  );
}

/** What an upgrade check found: the same text, or a new one to review. */
type Upgrade = { plugin: PluginSummary; review: PluginReviewResponse };

export function PluginRow({
  plugin,
  busy,
  onEnable,
  onRead,
  onUpgrade,
  onRemove,
}: {
  plugin: PluginSummary;
  busy: boolean;
  onEnable: (enabled: boolean) => void;
  onRead: () => void;
  onUpgrade: () => void;
  onRemove: () => void;
}) {
  const { plugin: listing } = plugin;
  return (
    <li className="flex items-center gap-3 py-3 text-sm">
      <div className="min-w-0 flex-1">
        <p className="flex flex-wrap items-center gap-2">
          <span className="font-medium break-words">{listing.name}</span>
          <Badge>{TYPE_LABELS[listing.type]}</Badge>
        </p>
        <p className="break-words text-muted">{listing.description}</p>
        <p className="text-xs break-all text-muted">
          {[listing.version ? `Version ${listing.version}` : "", refLabel(plugin.repository)]
            .filter(Boolean)
            .join(" · ")}
        </p>
      </div>
      {plugin.toolServerId ? (
        // Its switches, keys, and tool review are the tool server's.
        <Link to={link.toolServer(plugin.toolServerId)} className="button-quiet">
          Open Tool Server
        </Link>
      ) : (
        <Switch
          label={`Use ${listing.name}`}
          hideLabel
          checked={plugin.enabled}
          disabled={busy}
          onChange={(event) => onEnable(event.target.checked)}
        />
      )}
      <Menu
        label={`${listing.name} Actions`}
        trigger={
          <>
            <LuEllipsis aria-hidden />
            <span className="sr-only">{`${listing.name} Actions`}</span>
          </>
        }
        items={[
          { key: "read", label: "Read", icon: <LuFileText />, onSelect: onRead },
          {
            key: "upgrade",
            label: "Check for an Upgrade",
            icon: <LuRefreshCw />,
            onSelect: onUpgrade,
          },
          {
            key: "remove",
            label: "Uninstall",
            icon: <LuTrash2 />,
            tone: "danger",
            onSelect: onRemove,
          },
        ]}
      />
    </li>
  );
}

/** Settings, Plugins: the installed ones, with their switches, upgrades, and removal. */
export default function PluginsPage() {
  const changed = usePluginsChanged();
  const settings = useSettingsQuery();
  const plugins = useQuery({
    queryKey: keys.plugins,
    queryFn: ({ signal }) => fetchPlugins(signal),
  });
  const [reading, setReading] = useState<PluginSummary | null>(null);
  const [removing, setRemoving] = useState<PluginSummary | null>(null);
  const [upgrade, setUpgrade] = useState<Upgrade | null>(null);
  const [notice, setNotice] = useState<string | null>(null);
  const enable = useMutation({
    mutationFn: ({ id, enabled }: { id: string; enabled: boolean }) => enablePlugin(id, enabled),
    onSuccess: changed,
  });
  const check = useMutation({
    mutationFn: async (plugin: PluginSummary) => {
      const [review, installed] = await Promise.all([
        reviewUpgrade(plugin.id),
        fetchPlugin(plugin.id),
      ]);
      return { plugin, review, same: review.digest === installed.digest };
    },
    onMutate: () => setNotice(null),
    onSuccess: ({ plugin, review, same }) => {
      if (same) setNotice(`${plugin.plugin.name} is up to date.`);
      else setUpgrade({ plugin, review });
    },
  });
  const remove = useMutation({
    mutationFn: async (plugin: PluginSummary) => {
      await deletePlugin(plugin.id);
      if (plugin.plugin.type === "wasm" && plugin.toolServerId && canRunPlugins())
        await forgetPlugin(plugin.toolServerId);
    },
    onSuccess: () => {
      setRemoving(null);
      changed();
    },
  });
  const list = plugins.data ?? [];
  const failure = enable.error ?? check.error;

  return (
    <SettingsPage
      title="Plugins"
      description="Skills, rules, workflows, and MCP servers that others published."
      actions={
        <>
          <Link to={path.pluginSources} className="button-quiet">
            Sources
          </Link>
          <Link to={path.pluginBrowse} className="button-link">
            Browse
          </Link>
        </>
      }
    >
      <div className="space-y-4">
        {settings.data && !settings.data.plugins ? (
          <p className="form-warning">
            Plugins are off for you, so none of these apply.{" "}
            <Link to={path.features} className="underline">
              Open Features
            </Link>
          </p>
        ) : null}
        <FormAlert>{failure ? describeError(failure).message : null}</FormAlert>
        <p role="status" className="text-sm text-muted empty:hidden">
          {check.isPending ? "Checking..." : notice}
        </p>
        <QueryState query={plugins}>
          {list.length === 0 ? (
            <div className="empty-state text-sm">
              <p className="font-medium">No Plugins Installed</p>
              <p className="text-muted">Add a marketplace or a repository, then browse it.</p>
              <Link to={path.pluginSources} className="text-link">
                Add a Source
              </Link>
            </div>
          ) : (
            <ul className="divide-y divide-line border-y border-line">
              {list.map((plugin) => (
                <PluginRow
                  key={plugin.id}
                  plugin={plugin}
                  busy={enable.isPending || check.isPending}
                  onEnable={(enabled) => enable.mutate({ id: plugin.id, enabled })}
                  onRead={() => setReading(plugin)}
                  onUpgrade={() => check.mutate(plugin)}
                  onRemove={() => {
                    remove.reset();
                    setRemoving(plugin);
                  }}
                />
              ))}
            </ul>
          )}
        </QueryState>
      </div>

      <Modal
        open={reading !== null}
        title={reading?.plugin.name ?? "Plugin"}
        onClose={() => setReading(null)}
      >
        {reading ? <Installed id={reading.id} /> : null}
      </Modal>
      <Modal
        open={upgrade !== null}
        title={`Upgrade ${upgrade?.plugin.plugin.name ?? "Plugin"}?`}
        onClose={() => setUpgrade(null)}
      >
        {upgrade ? (
          <PluginReview
            review={upgrade.review}
            confirm="Upgrade"
            onConfirm={() => upgradePlugin(upgrade.plugin.id, upgrade.review.digest)}
            onCancel={() => setUpgrade(null)}
            onDone={() => {
              setNotice(
                upgrade.review.plugin.module
                  ? `${upgrade.review.plugin.name} was upgraded. Open its tool server to allow it again on this device.`
                  : `${upgrade.review.plugin.name} was upgraded.`
              );
              serversChanged();
              setUpgrade(null);
              changed();
            }}
          />
        ) : null}
      </Modal>
      <ConfirmDialog
        open={removing !== null}
        title="Uninstall Plugin?"
        confirm="Uninstall"
        busy={remove.isPending}
        error={remove.error ? describeError(remove.error).message : undefined}
        onConfirm={() => {
          if (removing) remove.mutate(removing);
        }}
        onCancel={() => setRemoving(null)}
      >
        <p>
          {`${removing?.plugin.name ?? "It"} is removed from every chat, assistant, and agent`}
          {removing?.toolServerId ? ", with its tool server and the keys saved there." : "."}
          {removing?.plugin.type === "wasm"
            ? " Another device forgets what it kept the next time Copilot opens there."
            : ""}
        </p>
      </ConfirmDialog>
    </SettingsPage>
  );
}
