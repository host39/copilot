import type { AnswerTotals, StatisticsLine, StatisticsResponse } from "@copilot/contracts";
import { keepPreviousData, useQuery } from "@tanstack/react-query";
import { keys } from "@web/api/routes/keys";
import { fetchStatistics } from "@web/api/routes/statistics";
import { cost, duration } from "@web/components/Chat/details";
import { Select } from "@web/components/Form/Select";
import { QueryState } from "@web/components/Settings/QueryState";
import { SettingsPage } from "@web/components/Settings/SettingsPage";
import { link } from "@web/routes/path";
import { plural, shortTokens } from "@web/routes/settings/format";
import { type ReactNode, useId, useState } from "react";
import { Link } from "react-router-dom";

const PERIODS = [7, 30, 90, 365];

/** "120 answers, 3 failed · 4.20s on average, 1m 01s at most · 980K tokens · $1.25". */
export function summary(totals: AnswerTotals): string {
  const { answers, failed, averageMs, slowestMs, inputTokens, outputTokens } = totals;
  return [
    `${plural(answers, "answer")}${failed > 0 ? `, ${failed} failed` : ""}`,
    averageMs !== null && `${duration(averageMs)} on average, ${duration(slowestMs)} at most`,
    `${shortTokens(inputTokens + outputTokens)} tokens`,
    totals.cost > 0 && cost(totals.cost),
  ]
    .filter(Boolean)
    .join(" · ");
}

type Row = { key: string; name: ReactNode; text: string };

function Section({ title, hint, rows }: { title: string; hint?: string; rows: Row[] }) {
  const id = useId();
  if (rows.length === 0) return null;
  return (
    <section aria-labelledby={id} className="space-y-2">
      <h3 id={id} className="font-semibold">
        {title}
      </h3>
      {hint ? <p className="text-sm text-muted">{hint}</p> : null}
      <ul className="divide-y divide-line border-y border-line text-sm">
        {rows.map(({ key, name, text }) => (
          <li key={key} className="py-2">
            <p className="break-words">{name}</p>
            <p className="text-muted tabular-nums">{text}</p>
          </li>
        ))}
      </ul>
    </section>
  );
}

function rowsOf(lines: StatisticsLine[], unnamed: string): Row[] {
  return lines.map(({ name, totals }, index) => ({
    // Two of them may share a name.
    key: `${index}-${name}`,
    name: name ?? unnamed,
    text: summary(totals),
  }));
}

/** The sums, by model, assistant or agent, tasks they gave each other, and tool. */
export function Numbers({ statistics }: { statistics: StatisticsResponse }) {
  const { all, models, personas, specialists, tools, fullChats } = statistics;
  if (all.answers === 0) return <p className="text-sm text-muted">No answers in this time.</p>;
  return (
    <>
      <Section title="All Answers" rows={[{ key: "all", name: "Total", text: summary(all) }]} />
      <Section
        title="Threads Close to Their Limit"
        hint="Their last answer took at least 80% of what the model can read. Compact them, or start a new one."
        rows={fullChats.map((chat) => ({
          key: chat.id,
          name: (
            <Link to={link.chat(chat.id)} className="underline underline-offset-2">
              {chat.title || "New Thread"}
            </Link>
          ),
          text: `${shortTokens(chat.tokens)} of ${shortTokens(chat.contextWindow)} tokens`,
        }))}
      />
      <Section title="Models" rows={rowsOf(models, "Unknown Model")} />
      <Section title="Assistants and Agents" rows={rowsOf(personas, "Deleted")} />
      <Section title="Tasks for Others" rows={rowsOf(specialists, "Deleted")} />
      <Section
        title="Tools"
        hint="Those that failed most come first."
        rows={tools.map((tool) => ({
          key: tool.name,
          name: tool.name,
          text: `${plural(tool.calls, "call")}, ${tool.failed} failed`,
        }))}
      />
    </>
  );
}

/** Settings, Usage: how fast, costly, and reliable the answers were. */
export default function UsagePage() {
  const [days, setDays] = useState(30);
  const statistics = useQuery({
    queryKey: keys.statistics(days),
    queryFn: ({ signal }) => fetchStatistics({ days }, signal),
    placeholderData: keepPreviousData,
  });
  return (
    <SettingsPage
      title="Usage"
      description="Only you see these numbers. Removed threads and the cost of summaries are not in them, and a cost is counted only when it is known or can be estimated."
    >
      <div className="max-w-60">
        <Select label="Time" value={days} onChange={(event) => setDays(Number(event.target.value))}>
          {PERIODS.map((period) => (
            <option key={period} value={period}>{`Last ${period} Days`}</option>
          ))}
        </Select>
      </div>
      <QueryState query={statistics}>
        {statistics.data ? <Numbers statistics={statistics.data} /> : null}
      </QueryState>
    </SettingsPage>
  );
}
