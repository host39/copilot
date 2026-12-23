import type { PluginReviewResponse, PluginType } from "@copilot/contracts";
import { useMutation, useQuery } from "@tanstack/react-query";
import { describeError } from "@web/api/errors";
import { keys } from "@web/api/routes/keys";
import { fetchPlugins, fetchSources, installPlugin, reviewPlugin } from "@web/api/routes/plugins";
import { Badge } from "@web/components/Badge/Badge";
import Button from "@web/components/Button/Button";
import { Modal } from "@web/components/Dialog/Modal";
import { FormAlert } from "@web/components/Form/FormAlert";
import { PluginReview } from "@web/components/Plugins/PluginReview";
import {
  filterOffers,
  type Offer,
  offers,
  TYPE_LABELS,
  usePluginsChanged,
} from "@web/components/Plugins/plugins";
import { QueryState } from "@web/components/Settings/QueryState";
import { SettingsPage } from "@web/components/Settings/SettingsPage";
import path, { link } from "@web/routes/path";
import { useState } from "react";
import { LuSearch } from "react-icons/lu";
import { Link, useNavigate } from "react-router-dom";

const TYPES: { value: PluginType | "any"; label: string }[] = [
  { value: "any", label: "All" },
  ...(Object.keys(TYPE_LABELS) as PluginType[]).map((value) => ({
    value,
    label: `${TYPE_LABELS[value]}s`,
  })),
];

/** How many plugins show at once; a marketplace may have a thousand. */
const PAGE = 50;

export function OfferRow({
  offer,
  busy,
  disabled,
  onReview,
}: {
  offer: Offer;
  busy: boolean;
  disabled: boolean;
  onReview: () => void;
}) {
  const { plugin, installed } = offer;
  return (
    <li className="flex items-center gap-3 py-3 text-sm">
      <div className="min-w-0 flex-1">
        <p className="flex flex-wrap items-center gap-2">
          <span className="font-medium break-words">{plugin.name}</span>
          <Badge>{TYPE_LABELS[plugin.type]}</Badge>
        </p>
        <p className="break-words text-muted">{plugin.description}</p>
        <p className="text-xs break-words text-muted">
          {[plugin.version ? `Version ${plugin.version}` : "", offer.from]
            .filter(Boolean)
            .join(" · ")}
        </p>
      </div>
      {installed ? (
        <Badge tone="ok">Installed</Badge>
      ) : (
        <Button
          variant="secondary"
          busy={busy}
          disabled={disabled}
          onClick={onReview}
          aria-label={`Review ${plugin.name}`}
        >
          Review
        </Button>
      )}
    </li>
  );
}

/** Settings, Plugins, Browse: what the user's sources offer, each reviewed before it installs. */
export default function BrowsePage() {
  const changed = usePluginsChanged();
  const navigate = useNavigate();
  const [text, setText] = useState("");
  const [type, setType] = useState<PluginType | "any">("any");
  const [limit, setLimit] = useState(PAGE);
  const [open, setOpen] = useState<{ offer: Offer; review: PluginReviewResponse } | null>(null);
  const sources = useQuery({
    queryKey: keys.pluginSources,
    queryFn: ({ signal }) => fetchSources(signal),
  });
  const plugins = useQuery({
    queryKey: keys.plugins,
    queryFn: ({ signal }) => fetchPlugins(signal),
  });
  const review = useMutation({
    mutationFn: async (offer: Offer) => ({
      offer,
      review: await reviewPlugin({
        sourceId: offer.sourceId,
        repository: offer.repository,
        key: offer.plugin.key,
      }),
    }),
    onSuccess: setOpen,
  });
  const all = offers(sources.data ?? [], plugins.data ?? []);
  const found = filterOffers(all, text, type);

  return (
    <SettingsPage title="Browse Plugins" back={{ to: path.plugins, label: "Plugins" }}>
      <QueryState query={sources}>
        <QueryState query={plugins}>
          {all.length === 0 ? (
            <div className="empty-state text-sm">
              <p className="font-medium">Nothing to Browse</p>
              <p className="text-muted">Add a marketplace or a repository with plugins first.</p>
              <Link to={path.pluginSources} className="text-link">
                Add a Source
              </Link>
            </div>
          ) : (
            <div className="space-y-4">
              <div className="relative">
                <LuSearch aria-hidden className="input-icon" />
                <input
                  type="search"
                  value={text}
                  onChange={(event) => {
                    setText(event.target.value);
                    setLimit(PAGE);
                  }}
                  aria-label="Search Plugins"
                  placeholder="Search Plugins"
                  className="field-input mt-0 pl-9"
                />
              </div>
              <fieldset>
                <legend className="sr-only">Type</legend>
                <div className="segments">
                  {TYPES.map((item) => (
                    <label key={item.value} className="segment">
                      <input
                        type="radio"
                        name="plugin-type"
                        value={item.value}
                        checked={type === item.value}
                        onChange={() => {
                          setType(item.value);
                          setLimit(PAGE);
                        }}
                        className="sr-only"
                      />
                      {item.label}
                    </label>
                  ))}
                </div>
              </fieldset>
              <FormAlert>{review.error ? describeError(review.error).message : null}</FormAlert>
              {found.length === 0 ? (
                <p className="text-sm text-muted">No plugins match.</p>
              ) : (
                <ul className="divide-y divide-line border-y border-line">
                  {found.slice(0, limit).map((offer) => (
                    <OfferRow
                      key={offer.id}
                      offer={offer}
                      busy={review.isPending && review.variables?.id === offer.id}
                      disabled={review.isPending}
                      onReview={() => review.mutate(offer)}
                    />
                  ))}
                </ul>
              )}
              {found.length > limit ? (
                <Button variant="secondary" onClick={() => setLimit(limit + PAGE)}>
                  Show More
                </Button>
              ) : null}
            </div>
          )}
        </QueryState>
      </QueryState>
      <Modal
        open={open !== null}
        title={`Install ${open?.review.plugin.name ?? "Plugin"}?`}
        onClose={() => setOpen(null)}
      >
        {open ? (
          <PluginReview
            review={open.review}
            confirm="Install"
            onConfirm={() =>
              installPlugin({
                sourceId: open.offer.sourceId,
                repository: open.offer.repository,
                key: open.offer.plugin.key,
                digest: open.review.digest,
              })
            }
            onCancel={() => setOpen(null)}
            onDone={(installed) => {
              setOpen(null);
              changed();
              // It runs nowhere until the user allows it on a device.
              if (installed.plugin.type === "wasm" && installed.toolServerId)
                navigate(link.toolServer(installed.toolServerId));
            }}
          />
        ) : null}
      </Modal>
    </SettingsPage>
  );
}
