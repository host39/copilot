import type { PluginReviewResponse, PluginSummary } from "@copilot/contracts";
import { useMutation } from "@tanstack/react-query";
import { describeError } from "@web/api/errors";
import { Badge } from "@web/components/Badge/Badge";
import Button from "@web/components/Button/Button";
import { useModalBusy } from "@web/components/Dialog/Modal";
import { FormAlert } from "@web/components/Form/FormAlert";
import { PluginRights, PluginTools } from "@web/components/Plugins/PluginRights";
import { refLabel, TYPE_EFFECTS, TYPE_LABELS } from "@web/components/Plugins/plugins";

/** Everything a plugin adds: what it is, where it comes from, and its whole text. */
export function PluginText({
  review,
}: {
  review: Pick<PluginReviewResponse, "plugin" | "repository" | "content">;
}) {
  const { plugin, repository, content } = review;
  return (
    <div className="space-y-3">
      <p className="flex flex-wrap items-center gap-2 text-sm">
        <Badge>{TYPE_LABELS[plugin.type]}</Badge>
        {plugin.version ? <span className="text-muted">{`Version ${plugin.version}`}</span> : null}
        <a
          href={repository.url}
          target="_blank"
          rel="noopener noreferrer"
          className="text-link min-w-0 break-all"
        >
          {refLabel(repository)}
        </a>
      </p>
      <p className="text-sm break-words">{plugin.description}</p>
      <p className="text-sm text-muted">{TYPE_EFFECTS[plugin.type]}</p>
      {plugin.module ? (
        <PluginRights module={plugin.module} />
      ) : (
        // As plain text: rendered Markdown could hide what the model reads.
        <section
          // biome-ignore lint/a11y/noNoninteractiveTabindex: a scrolling region needs the keyboard
          tabIndex={0}
          aria-label={plugin.type === "mcp" ? "Server Address" : "Full Text"}
          className="program-line max-h-[45dvh] overflow-y-auto"
        >
          {content}
        </section>
      )}
      {plugin.module ? <PluginTools tools={plugin.module.tools} /> : null}
    </div>
  );
}

/**
 * The review before an install or an upgrade. What is approved is exactly this text: the server
 * refuses when the source has something else by then.
 */
export function PluginReview({
  review,
  confirm,
  onConfirm,
  onDone,
  onCancel,
}: {
  review: PluginReviewResponse;
  confirm: string;
  onConfirm: () => Promise<PluginSummary>;
  onDone: (installed: PluginSummary) => void;
  onCancel: () => void;
}) {
  const approve = useMutation({ mutationFn: onConfirm, onSuccess: onDone });
  useModalBusy(approve.isPending);
  return (
    <div className="space-y-4">
      <PluginText review={review} />
      <p className="form-warning">
        {review.plugin.module
          ? "Read it before you agree. The plugin can send what it opens to these hosts and to your threads. You allow it again on each device."
          : "Read it before you agree. Whoever wrote it is telling your models what to do."}
      </p>
      <FormAlert>{approve.error ? describeError(approve.error).message : null}</FormAlert>
      <div className="flex flex-col-reverse gap-2 sm:flex-row sm:justify-end">
        <Button variant="secondary" onClick={onCancel} disabled={approve.isPending}>
          Cancel
        </Button>
        <Button busy={approve.isPending} onClick={() => approve.mutate()}>
          {confirm}
        </Button>
      </div>
    </div>
  );
}
