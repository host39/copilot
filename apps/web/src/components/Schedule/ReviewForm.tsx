import type { ScheduleResponse } from "@copilot/contracts";
import { useMutation, useQuery } from "@tanstack/react-query";
import { describeError } from "@web/api/errors";
import { keys } from "@web/api/routes/keys";
import { fetchModels } from "@web/api/routes/models";
import { fetchProjects } from "@web/api/routes/projects";
import { createSchedule, updateSchedule } from "@web/api/routes/schedules";
import Button from "@web/components/Button/Button";
import { ChatPicks } from "@web/components/Chats/ChatPicks";
import { FormAlert } from "@web/components/Form/FormAlert";
import { Picks } from "@web/components/Form/Picks";
import { TextField } from "@web/components/Form/TextField";
import { RuleFields } from "@web/components/Schedule/RuleFields";
import {
  BLANK_REVIEW,
  checkReview,
  type ReviewDraft,
  toReview,
} from "@web/components/Schedule/review";
import { ModelFields, OnMissedPicker } from "@web/components/Schedule/ScheduleForm";
import { projectLabel } from "@web/routes/project/forms";
import {
  createBody,
  NAME_MAX_CHARS,
  type ScheduleValues,
  updateBody,
} from "@web/routes/schedule/rules";
import { useState } from "react";

/** A review's settings: the model, what it reads, how much of it, and when. */
export function ReviewForm({
  initial,
  schedule,
  onSaved,
}: {
  initial: ScheduleValues;
  /** The saved review when editing. */
  schedule?: ScheduleResponse;
  onSaved: (schedule: ScheduleResponse) => void;
}) {
  const [values, setValues] = useState(initial);
  const [draft, setDraft] = useState<ReviewDraft>(() =>
    schedule?.review ? { ...schedule.review, tokens: String(schedule.review.tokens) } : BLANK_REVIEW
  );
  const [errors, setErrors] = useState<Record<string, string>>({});
  const models = useQuery({ queryKey: keys.models, queryFn: ({ signal }) => fetchModels(signal) });
  const projects = useQuery({
    queryKey: keys.projectList({}),
    queryFn: ({ signal }) => fetchProjects({}, signal),
  });
  const save = useMutation({
    mutationFn: async (checked: { values: ScheduleValues; cron: string }) => {
      const review = toReview(draft);
      if (!schedule) {
        return createSchedule({ ...createBody(checked.values, checked.cron), prompt: "", review });
      }
      return updateSchedule(schedule.id, {
        ...updateBody(schedule, checked.values, checked.cron),
        review,
      });
    },
    onSuccess: onSaved,
    onError: (failure) => {
      const problem = describeError(failure);
      if (problem.field) setErrors({ [problem.field]: problem.message });
    },
  });
  const set = (change: Partial<ScheduleValues>) =>
    setValues((current) => ({ ...current, ...change }));
  const pick = (change: Partial<ReviewDraft>) => setDraft((current) => ({ ...current, ...change }));
  const listed = projects.data ?? [];
  const problem = save.error ? describeError(save.error) : null;

  return (
    <form
      noValidate
      className="space-y-5"
      onSubmit={(event) => {
        event.preventDefault();
        const checked = checkReview(values, draft);
        setErrors(checked.ok ? {} : checked.errors);
        if (checked.ok) save.mutate(checked);
      }}
    >
      <TextField
        label="Name"
        value={values.name}
        maxLength={NAME_MAX_CHARS}
        error={errors.name}
        onChange={(event) => set({ name: event.target.value })}
        hint="Each report is a chat named after it, with the date."
      />
      <ModelFields
        models={models.data}
        values={values}
        errors={errors}
        onChange={(modelId, reasoning) => set({ modelId, reasoning })}
      />
      <fieldset className="space-y-2.5">
        <legend className="field-label">Chats to Review</legend>
        <p className="field-hint">
          All chats of the projects you pick, and single chats. Each report covers those used since
          the last one, up to 50.
        </p>
        <Picks
          label="Add Project"
          placeholder="Choose a Project"
          value={draft.projectIds}
          title={(id) => {
            const project = listed.find((item) => item.id === id);
            return project ? projectLabel(project) : "Project";
          }}
          options={listed.map((item) => ({ id: item.id, label: projectLabel(item) }))}
          error={errors.review}
          onChange={(projectIds) => pick({ projectIds })}
        />
        <ChatPicks value={draft.chatIds} onChange={(chatIds) => pick({ chatIds })} />
      </fieldset>
      <TextField
        label="Budget in Tokens"
        type="number"
        inputMode="numeric"
        value={draft.tokens}
        error={errors.tokens}
        onChange={(event) => pick({ tokens: event.target.value })}
        hint="How much of the chats one report may read. Long chats keep their newest messages."
      />
      <RuleFields
        rule={values.rule}
        timezone={values.timezone}
        errors={errors}
        onRule={(rule) => set({ rule })}
        onTimezone={(timezone) => set({ timezone })}
      />
      <OnMissedPicker value={values.onMissed} onChange={(onMissed) => set({ onMissed })} />
      <FormAlert>{problem && !problem.field ? problem.message : null}</FormAlert>
      <Button type="submit" busy={save.isPending}>
        {schedule ? "Save" : "Turn On Review"}
      </Button>
    </form>
  );
}
