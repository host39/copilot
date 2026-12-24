import {
  type RetentionPreviewResponse,
  type RetentionResponse,
  type RetentionRules,
  retentionRulesSchema,
} from "@copilot/contracts";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { describeError } from "@web/api/errors";
import { keys } from "@web/api/routes/keys";
import { fetchRetention, previewRetention, saveRetention } from "@web/api/routes/retention";
import Button from "@web/components/Button/Button";
import { ConfirmDialog } from "@web/components/Dialog/ConfirmDialog";
import { FormAlert } from "@web/components/Form/FormAlert";
import { FormNotice } from "@web/components/Form/FormNotice";
import { Switch } from "@web/components/Form/Switch";
import { TextField } from "@web/components/Form/TextField";
import { QueryState } from "@web/components/Settings/QueryState";
import { SettingsPage } from "@web/components/Settings/SettingsPage";
import { useSubmit } from "@web/hooks/useSubmit";
import { size } from "@web/routes/persona/files";
import {
  isStricter,
  NO_RULES,
  RULES,
  removes,
  standing,
  toDraft,
  toRules,
} from "@web/routes/settings/retention/rules";
import { useState } from "react";

type Question = { rules: RetentionRules; preview: RetentionPreviewResponse };

/** The rules. Saving stricter ones shows what they would remove, and asks. */
export function RetentionForm({
  retention,
  onSaved,
}: {
  retention: RetentionResponse;
  onSaved: (saved: RetentionResponse) => void;
}) {
  const [draft, setDraft] = useState(() => toDraft(retention.rules));
  const [question, setQuestion] = useState<Question | null>(null);
  const [notice, setNotice] = useState<string>();
  const saved = (answer: RetentionResponse) => {
    setQuestion(null);
    setNotice("Saved.");
    onSaved(answer);
  };
  const form = useSubmit(
    retentionRulesSchema,
    async (rules) => {
      if (!isStricter(rules, retention.rules)) return saved(await saveRetention(rules));
      setQuestion({ rules, preview: await previewRetention(rules) });
    },
    () => undefined
  );
  const confirm = useMutation({ mutationFn: saveRetention, onSuccess: saved });
  return (
    <form
      noValidate
      className="space-y-4"
      onSubmit={(event) => {
        event.preventDefault();
        setNotice(undefined);
        confirm.reset();
        void form.submit(toRules(draft));
      }}
    >
      <FormAlert>{form.alert}</FormAlert>
      <FormNotice>{notice}</FormNotice>
      <ul className="divide-y divide-line border-y border-line">
        {RULES.map(({ field, label, hint, unit, start }) => {
          const value = draft[field];
          const change = (next: string | null) => setDraft({ ...draft, [field]: next });
          return (
            <li key={field} className="space-y-3 py-3">
              <Switch
                label={label}
                hint={hint}
                checked={value !== null}
                onChange={(event) => change(event.target.checked ? String(start) : null)}
              />
              {value === null ? null : (
                <div className="max-w-40">
                  <TextField
                    label={unit}
                    type="number"
                    inputMode="numeric"
                    aria-label={`${label}, ${unit}`}
                    value={value}
                    onChange={(event) => change(event.target.value)}
                    error={form.errors[field]}
                  />
                </div>
              )}
            </li>
          );
        })}
      </ul>
      <div className="flex justify-end">
        <Button type="submit" busy={form.busy} disabled={form.wait > 0}>
          Save Rules
        </Button>
      </div>
      <ConfirmDialog
        open={question !== null}
        title="Remove More?"
        confirm="Save Rules"
        busy={confirm.isPending}
        error={confirm.error ? describeError(confirm.error).message : undefined}
        onConfirm={() => question && confirm.mutate(question.rules)}
        onCancel={() => setQuestion(null)}
      >
        {question ? <p>{removes(question.preview)}</p> : null}
        <p>
          The first removal comes in 7 days, so you can still change this. After that, removed
          threads and messages cannot be brought back. Their notes and files stay.
        </p>
      </ConfirmDialog>
    </form>
  );
}

/** Settings, Retention: what is removed after a time or above a size. */
export default function RetentionPage() {
  const client = useQueryClient();
  const retention = useQuery({
    queryKey: keys.retention,
    queryFn: ({ signal }) => fetchRetention(signal),
  });
  const usage = useQuery({
    queryKey: [...keys.retention, "usage"],
    queryFn: ({ signal }) => previewRetention(NO_RULES, signal),
  });
  return (
    <SettingsPage
      title="Retention"
      description="Old messages go once Copilot has written down what mattered in them. The notes and the files stay. Removed messages cannot be brought back, except from your server's backups."
    >
      <QueryState query={retention}>
        {retention.data ? (
          <>
            <RetentionForm
              retention={retention.data}
              onSaved={(saved) => client.setQueryData(keys.retention, saved)}
            />
            <div className="space-y-1 text-sm text-muted">
              <p>{standing(retention.data)}</p>
              {usage.data ? (
                <p>{`Your threads take ${size(usage.data.usedBytes)} without their files.`}</p>
              ) : null}
              <p>
                A closed thread is deleted after 7 days, whatever these rules say. Threads that you
                pin, or that wait for you, never close by themselves. Memories, notes, and files
                stay until you delete them.
              </p>
            </div>
          </>
        ) : null}
      </QueryState>
    </SettingsPage>
  );
}
