import type { PluginModule, ServerTool } from "@copilot/contracts";

/** What a plugin may do on a device, and the digest that names its file. */
export function PluginRights({ module }: { module: PluginModule }) {
  return (
    <dl className="space-y-3 text-sm">
      <div>
        <dt className="field-label">Hosts It May Call</dt>
        <dd>
          {module.hosts.length === 0 && module.address === null ? (
            <p className="text-muted">None.</p>
          ) : null}
          <ul>
            {module.hosts.map((host) => (
              <li key={host} className="break-all">
                {host}
              </li>
            ))}
            {module.address === null ? null : (
              <li className="break-words text-muted">
                {`An address you enter on each device: ${module.address}`}
              </li>
            )}
          </ul>
        </dd>
      </div>
      {module.secrets.length > 0 ? (
        <div>
          <dt className="field-label">Secrets It Asks For</dt>
          <dd className="break-words">{module.secrets.map(({ label }) => label).join(", ")}</dd>
        </div>
      ) : null}
      <div>
        <dt className="field-label">File</dt>
        <dd className="text-muted">
          <p>{`${Math.ceil(module.size / 1_024).toLocaleString()} KB. Compare its SHA-256 with the publisher's:`}</p>
          <code className="select-all break-all">{module.sha256}</code>
        </dd>
      </div>
    </dl>
  );
}

/** The tools of a plugin, each with the whole text the model gets. */
export function PluginTools({ tools }: { tools: readonly ServerTool[] }) {
  return (
    <section aria-label="Tools" className="space-y-2 text-sm">
      <h3 className="field-label">Tools</h3>
      <ul className="space-y-3">
        {tools.map((tool) => (
          <li key={tool.name}>
            <p className="font-medium break-words">
              {tool.title ? `${tool.title} (${tool.name})` : tool.name}
            </p>
            <p className="break-words whitespace-pre-wrap text-muted">{tool.description}</p>
            <details>
              <summary className="cursor-pointer text-muted">What It Takes</summary>
              <pre className="program-line">{JSON.stringify(tool.inputSchema, null, 2)}</pre>
            </details>
          </li>
        ))}
      </ul>
    </section>
  );
}
