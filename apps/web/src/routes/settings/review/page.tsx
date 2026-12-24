import { useQuery } from "@tanstack/react-query";
import { keys } from "@web/api/routes/keys";
import { fetchModels } from "@web/api/routes/models";
import { fetchSchedules } from "@web/api/routes/schedules";
import { startModel } from "@web/components/ModelPicker/models";
import { EnabledSwitch, ScheduleState, useScheduleSaved } from "@web/components/Schedule/controls";
import { ReviewForm } from "@web/components/Schedule/ReviewForm";
import { reviewValues } from "@web/components/Schedule/review";
import { QueryState } from "@web/components/Settings/QueryState";
import { SettingsPage } from "@web/components/Settings/SettingsPage";
import { link } from "@web/routes/path";
import { Link, useNavigate } from "react-router-dom";

/** Settings, Review: turns on a report about picked chats, or shows the one that is there. */
export default function ReviewPage() {
  const navigate = useNavigate();
  const saved = useScheduleSaved();
  const schedules = useQuery({
    queryKey: keys.scheduleList({}),
    queryFn: ({ signal }) => fetchSchedules({}, signal),
  });
  const models = useQuery({ queryKey: keys.models, queryFn: ({ signal }) => fetchModels(signal) });
  const review = schedules.data?.find((schedule) => schedule.review !== null);
  return (
    <SettingsPage
      title="Review"
      description="Once a week, the model you pick reads the threads you pick and writes a report. The model's provider receives those threads. The review changes nothing."
    >
      <QueryState query={{ ...schedules, isPending: schedules.isPending || models.isPending }}>
        {review ? (
          <div className="space-y-3">
            <div className="flex flex-wrap items-start justify-between gap-3">
              <div className="min-w-0">
                <p className="font-semibold">{review.name}</p>
                <p className="text-sm text-muted">{review.description}</p>
              </div>
              <EnabledSwitch schedule={review} />
            </div>
            <ScheduleState schedule={review} />
            <Link to={link.schedule(review.id)} className="text-link text-sm">
              Open Reports and Settings
            </Link>
          </div>
        ) : (
          <ReviewForm
            initial={reviewValues(startModel(models.data ?? [], "")?.id ?? "")}
            onSaved={(schedule) => {
              saved(schedule);
              navigate(link.schedule(schedule.id));
            }}
          />
        )}
      </QueryState>
    </SettingsPage>
  );
}
