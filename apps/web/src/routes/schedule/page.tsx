import type { ScheduleResponse } from "@copilot/contracts";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { describeError } from "@web/api/errors";
import { fetchChat } from "@web/api/routes/chats";
import { keys } from "@web/api/routes/keys";
import { fetchModels } from "@web/api/routes/models";
import { fetchPersona } from "@web/api/routes/personas";
import { deleteSchedule, fetchSchedule } from "@web/api/routes/schedules";
import Button from "@web/components/Button/Button";
import { ConfirmDialog } from "@web/components/Dialog/ConfirmDialog";
import { DialogBody, DialogHeader } from "@web/components/Dialog/Modal";
import { PageTitle } from "@web/components/Layout/PageTitle";
import {
  AssistantBadge,
  EnabledSwitch,
  RunList,
  RunNowButton,
  ScheduleState,
  useScheduleSaved,
} from "@web/components/Schedule/controls";
import { ReviewForm } from "@web/components/Schedule/ReviewForm";
import { ScheduleForm } from "@web/components/Schedule/ScheduleForm";
import { QueryState } from "@web/components/Settings/QueryState";
import { messagesQuery } from "@web/routes/chat/messages";
import path, { link } from "@web/routes/path";
import { CHAT_PARAM, PERSONA_PARAM } from "@web/routes/schedule/draft";
import { scheduleValues, startValues } from "@web/routes/schedule/rules";
import { useState } from "react";
import { LuTrash2 } from "react-icons/lu";
import { useNavigate, useParams, useSearchParams } from "react-router-dom";

/** The link back to the list, in the dialog's header. */
const BACK = { to: path.scheduled, label: "Scheduled" };

/**
 * The new schedule form, prefilled from a chat (`?chat=`: "Schedule this prompt...") or for
 * an assistant or agent (`?persona=`). Without a model of its own it starts with that one's
 * default model, else the first usable one.
 */
function NewSchedule() {
  const client = useQueryClient();
  const [params] = useSearchParams();
  const navigate = useNavigate();
  const saved = useScheduleSaved();
  const chatId = params.get(CHAT_PARAM);
  const personaId = params.get(PERSONA_PARAM);
  const models = useQuery({ queryKey: keys.models, queryFn: ({ signal }) => fetchModels(signal) });
  const chat = useQuery({
    queryKey: keys.chat(chatId ?? ""),
    queryFn: ({ signal }) => fetchChat(chatId ?? "", signal),
    enabled: chatId !== null,
  });
  const messages = useQuery({
    ...messagesQuery(client, chatId ?? ""),
    enabled: chatId !== null,
  });
  const targetId = chatId !== null ? (chat.data?.personaId ?? null) : personaId;
  const persona = useQuery({
    queryKey: keys.persona(targetId ?? ""),
    queryFn: ({ signal }) => fetchPersona(targetId ?? "", signal),
    enabled: targetId !== null,
  });

  // The form starts once everything it is prefilled with has arrived (or failed).
  const waiting =
    models.isPending ||
    (chatId !== null && (chat.isPending || messages.isPending)) ||
    (targetId !== null && persona.isPending);

  const initial = waiting
    ? null
    : startValues({
        chat: chat.data,
        messages: messages.data?.items,
        persona: persona.data,
        models: models.data ?? [],
      });

  return (
    <>
      <PageTitle page="New Schedule" />
      <DialogHeader title="New Schedule" back={BACK} />
      <DialogBody>
        <p className="text-sm text-muted">
          Runs a prompt at set times. Each run opens a new thread under Scheduled.
        </p>
        <div className="mt-5">
          <QueryState query={{ ...models, isPending: waiting }}>
            {initial ? (
              <ScheduleForm
                initial={initial}
                onSaved={(schedule) => {
                  saved(schedule);
                  navigate(link.schedule(schedule.id), { replace: true });
                }}
              />
            ) : null}
          </QueryState>
        </div>
      </DialogBody>
    </>
  );
}

/** A saved schedule: its state, on or off, Run now, the form, its runs, and Delete. */
function EditSchedule({ schedule }: { schedule: ScheduleResponse }) {
  const navigate = useNavigate();
  const client = useQueryClient();
  const saved = useScheduleSaved();
  const [confirming, setConfirming] = useState(false);
  const Form = schedule.review ? ReviewForm : ScheduleForm;
  const remove = useMutation({
    mutationFn: () => deleteSchedule(schedule.id),
    onSuccess: () => {
      client.removeQueries({ queryKey: keys.schedule(schedule.id) });
      void client.invalidateQueries({ queryKey: [...keys.schedules, "list"] });
      navigate(path.scheduled, { replace: true });
    },
  });

  return (
    <>
      <div className="flex flex-wrap items-start justify-between gap-3">
        <div className="min-w-0">
          <p className="flex flex-wrap items-center gap-2 text-sm">
            <AssistantBadge schedule={schedule} />
            <span className="text-muted">{schedule.description}</span>
          </p>
        </div>
        <EnabledSwitch schedule={schedule} />
      </div>
      <div className="mt-3 space-y-3">
        <ScheduleState schedule={schedule} />
        <div className="flex flex-wrap gap-2">
          <RunNowButton schedule={schedule} />
          <Button
            variant="secondary"
            onClick={() => {
              remove.reset();
              setConfirming(true);
            }}
          >
            <LuTrash2 aria-hidden />
            Delete
          </Button>
        </div>
      </div>

      <section aria-labelledby="schedule-settings" className="mt-8">
        <h2 id="schedule-settings" className="mb-4 border-b border-line pb-2 text-sm font-semibold">
          Settings
        </h2>
        <Form
          key={schedule.updatedAt}
          initial={scheduleValues(schedule)}
          schedule={schedule}
          onSaved={saved}
        />
      </section>

      <section aria-labelledby="schedule-runs" className="mt-8">
        <h2 id="schedule-runs" className="mb-2 border-b border-line pb-2 text-sm font-semibold">
          Runs
        </h2>
        <div className="list-panel py-1">
          <RunList scheduleId={schedule.id} />
        </div>
      </section>

      <ConfirmDialog
        open={confirming}
        title="Delete Schedule?"
        confirm="Delete Schedule"
        busy={remove.isPending}
        error={remove.error ? describeError(remove.error).message : undefined}
        onConfirm={() => remove.mutate()}
        onCancel={() => setConfirming(false)}
      >
        <p>{`"${schedule.name}" stops running. The chats of its runs stay.`}</p>
      </ConfirmDialog>
    </>
  );
}

function ScheduleDetails({ scheduleId }: { scheduleId: string }) {
  const schedule = useQuery({
    queryKey: keys.schedule(scheduleId),
    queryFn: ({ signal }) => fetchSchedule(scheduleId, signal),
  });
  return (
    <>
      <PageTitle page={schedule.data ? schedule.data.name : "Schedule"} />
      <DialogHeader title={schedule.data?.name ?? "Schedule"} back={BACK} />
      <DialogBody>
        <QueryState query={schedule} back={BACK}>
          {schedule.data ? <EditSchedule schedule={schedule.data} /> : null}
        </QueryState>
      </DialogBody>
    </>
  );
}

/**
 * In the Scheduled dialog, `/scheduled/new` creates a schedule and `/scheduled/:scheduleId`
 * shows and edits one; the header goes back to the list.
 */
export default function SchedulePage() {
  const { scheduleId } = useParams();
  return scheduleId ? (
    <ScheduleDetails key={scheduleId} scheduleId={scheduleId} />
  ) : (
    <NewSchedule />
  );
}
