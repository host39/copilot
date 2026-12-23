import type { PluginModule, PluginSummary, ToolServerResponse } from "@copilot/contracts";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { describeError } from "@web/api/errors";
import { keys } from "@web/api/routes/keys";
import { fetchPlugins } from "@web/api/routes/plugins";
import { Badge } from "@web/components/Badge/Badge";
import Button from "@web/components/Button/Button";
import { FormAlert } from "@web/components/Form/FormAlert";
import { FormNotice } from "@web/components/Form/FormNotice";
import { TextField } from "@web/components/Form/TextField";
import { PluginRights } from "@web/components/Plugins/PluginRights";
import { Section } from "@web/components/Settings/Section";
import { isNative, parseServerUrl } from "@web/config";
import {
  allowPlugin,
  allows,
  canRunPlugins,
  forgetPlugin,
  GRANTS_QUERY,
  type Grant,
  listGrants,
  missingSecrets,
  writeSecret,
} from "@web/devices/plugins";
import { text } from "@web/forms";
import { useSubmit } from "@web/hooks/useSubmit";
import { useState } from "react";
import { z } from "zod";

/** What the user enters for a plugin on this device. */
export function allowSchema(module: PluginModule, missing: readonly string[]) {
  const secrets = module.secrets.map(({ name, optional }) => {
    const value = z.string().max(4_096, "This is too long.");
    return [
      name,
      !optional && missing.includes(name) ? value.min(1, "Enter this.") : value,
    ] as const;
  });
  const address = z.string().transform((value, context) => {
    const url = parseServerUrl(value);
    if (url !== undefined) return url;
    context.addIssue("Enter a full address that starts with https:// or http://.");
    return z.NEVER;
  });
  return z.object({
    address: module.address === null ? z.null() : address,
    ...Object.fromEntries(secrets.map(([name, value]) => [secretField(name), value])),
  });
}

/**
 * The tool server of a plugin: whether one of the user's devices runs it now, and whether this one
 * may.
 */
export function DevicePlugin({ server }: { server: ToolServerResponse }) {
  const runs = canRunPlugins();
  const plugins = useQuery({
    queryKey: keys.plugins,
    queryFn: ({ signal }) => fetchPlugins(signal),
  });
  const grants = useQuery({ queryKey: GRANTS_QUERY, queryFn: listGrants, enabled: runs });
  const plugin = plugins.data?.find((entry) => entry.toolServerId === server.id);
  const module = plugin?.plugin.module;
  const failure = plugins.error ?? grants.error;

  return (
    <Section
      title="On Your Devices"
      description="The plugin runs in Copilot on each device where you allow it, while Copilot is open there."
    >
      <div className="space-y-6">
        <p className="flex flex-wrap items-center gap-2 text-sm">
          {server.device?.online ? (
            <Badge tone="ok">Connected</Badge>
          ) : (
            <>
              <Badge>Not Connected</Badge>
              <span className="text-muted">No device that may run it has Copilot open.</span>
            </>
          )}
        </p>
        <FormAlert>{failure ? describeError(failure).message : null}</FormAlert>
        {runs ? null : (
          <p className="text-sm text-muted">
            This page cannot run plugins, because it was not opened over HTTPS. Use the Copilot app,
            or open Copilot over HTTPS.
          </p>
        )}
        {plugin && module && grants.data ? (
          <OnThisDevice
            key={module.sha256}
            plugin={plugin}
            module={module}
            serverId={server.id}
            grant={grants.data.find((entry) => entry.serverId === server.id)}
          />
        ) : null}
      </div>
    </Section>
  );
}

type OnThisDeviceProps = {
  plugin: PluginSummary;
  module: PluginModule;
  serverId: string;
  grant: Grant | undefined;
};

type AllowInput = z.output<ReturnType<typeof allowSchema>>;

/** Allows the plugin, if it is not yet or its address changed, and keeps the secrets entered. */
async function save(
  { plugin, module, serverId, grant }: OnThisDeviceProps,
  { address, ...entered }: AllowInput
): Promise<boolean> {
  const { sha256, hosts } = module;
  if (!allows(grant, module) || grant.address !== address) {
    const next = { serverId, pluginId: plugin.id, sha256, hosts, address };
    if (!(await allowPlugin(plugin.plugin.name, next))) return false;
  }
  for (const { name } of module.secrets) {
    const value = (entered as Record<string, string>)[secretField(name)];
    if (value) await writeSecret(serverId, name, value);
  }
  return true;
}

const secretField = (name: string) => `secret.${name}`;

function SecretFields({
  module,
  missing,
  errors,
}: {
  module: PluginModule;
  missing: readonly string[];
  errors: Record<string, string>;
}) {
  if (module.secrets.length === 0) return null;
  return (
    <>
      {isNative() ? null : (
        <p className="form-warning">
          Your Copilot server delivers this page, so it could read what you enter here. The Copilot
          app does not have this risk. This browser forgets a secret when you close Copilot.
        </p>
      )}
      {module.secrets.map(({ name, label, optional }) => (
        <TextField
          key={name}
          name={secretField(name)}
          label={optional ? `${label} (Optional)` : label}
          type="password"
          autoComplete="off"
          error={errors[secretField(name)]}
          hint={
            missing.includes(name)
              ? "Only this device keeps it."
              : "Stored. Leave it empty to keep it."
          }
        />
      ))}
    </>
  );
}

/** Whether the plugin may run here, and what it lacks. */
function Standing({
  grant,
  allowed,
  lacks,
}: {
  grant: Grant | undefined;
  allowed: boolean;
  lacks: boolean;
}) {
  return (
    <>
      <div className="flex flex-wrap items-center gap-2">
        <h3 className="field-label">This Device</h3>
        {allowed ? <Badge tone="ok">Allowed</Badge> : <Badge>Not Allowed</Badge>}
      </div>
      {grant && !allowed ? (
        <p className="form-warning">
          The plugin was upgraded. Read what it may do now, and allow it again.
        </p>
      ) : null}
      {allowed && lacks ? (
        <p className="form-warning">
          The plugin needs a secret that this device does not have any more. Enter it again.
        </p>
      ) : null}
    </>
  );
}

function OnThisDevice({ plugin, module, serverId, grant }: OnThisDeviceProps) {
  const client = useQueryClient();
  const [notice, setNotice] = useState<string>();
  const allowed = allows(grant, module);
  const missing = useQuery({
    queryKey: [...GRANTS_QUERY, serverId, "missing", grant?.sha256],
    queryFn: () => missingSecrets(grant, module),
  });
  const required = module.secrets.filter(({ optional }) => !optional);
  const refresh = () => client.invalidateQueries({ queryKey: GRANTS_QUERY });

  const form = useSubmit(
    allowSchema(module, missing.data ?? []),
    (input) => save({ plugin, module, serverId, grant }, input),
    (saved) => {
      if (saved) void refresh();
      setNotice(saved ? "Saved on this device." : "Nothing changed. You did not allow it.");
    }
  );
  const forget = useMutation({
    mutationFn: () => forgetPlugin(serverId),
    onSuccess: () => {
      setNotice("This device forgot the plugin and what it kept.");
      void refresh();
    },
  });
  const failure = missing.error ?? forget.error;
  const asks = module.address !== null || module.secrets.length > 0;

  return (
    <form
      noValidate
      className="space-y-4 border-t border-line pt-4"
      onSubmit={(event) => {
        event.preventDefault();
        setNotice(undefined);
        const data = new FormData(event.currentTarget);
        const secrets = module.secrets.map(({ name }) => secretField(name));
        void form.submit({
          address: module.address === null ? null : text(data, "address"),
          ...Object.fromEntries(secrets.map((name) => [name, text(data, name)])),
        });
      }}
    >
      <Standing
        grant={grant}
        allowed={allowed}
        lacks={required.some(({ name }) => missing.data?.includes(name))}
      />
      <PluginRights module={module} />
      <FormAlert>{form.alert ?? (failure ? describeError(failure).message : null)}</FormAlert>
      <FormNotice>{notice}</FormNotice>
      {module.address === null ? null : (
        <TextField
          key={grant?.address}
          name="address"
          label={module.address}
          type="url"
          inputMode="url"
          autoComplete="off"
          placeholder="https://"
          defaultValue={grant?.address ?? ""}
          error={form.errors.address}
          hint="Only this device keeps it. The plugin may call it."
        />
      )}
      <SecretFields
        key={missing.dataUpdatedAt}
        module={module}
        missing={missing.data ?? []}
        errors={form.errors}
      />
      <div className="flex flex-wrap justify-end gap-2">
        {grant ? (
          <Button variant="secondary" busy={forget.isPending} onClick={() => forget.mutate()}>
            Forget on This Device
          </Button>
        ) : null}
        {allowed && !asks ? null : (
          <Button type="submit" busy={form.busy} disabled={!missing.data || forget.isPending}>
            {allowed ? "Save" : "Allow on This Device"}
          </Button>
        )}
      </div>
    </form>
  );
}
