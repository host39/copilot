import type {
  RetentionPreviewResponse,
  RetentionResponse,
  RetentionRules,
} from "@copilot/contracts";
import { date, dateTime, plural } from "@web/routes/settings/format";

type Rule = {
  field: keyof RetentionRules;
  label: string;
  hint: string;
  /** What the number counts. */
  unit: string;
  /** The number a rule starts with when it is turned on. */
  start: number;
};

export const RULES: Rule[] = [
  {
    field: "messageDays",
    label: "Remove Old Messages",
    hint: "Messages this old, once notes say what mattered in them. Turn it off to keep everything.",
    unit: "Days",
    start: 90,
  },
  {
    field: "limitMb",
    label: "Limit the Size of All Threads",
    hint: "Above it, the threads you have not used for longest close, and are deleted once they have notes. If that is not enough, the main threads lose their oldest messages. What you used in the last 7 days stays, and files are not counted.",
    unit: "Megabytes",
    start: 1000,
  },
];

export const NO_RULES: RetentionRules = { messageDays: null, limitMb: null };

/** What the fields hold: `null` for a rule that is off. */
export type Draft = Record<keyof RetentionRules, string | null>;

export function toDraft(rules: RetentionRules): Draft {
  const text = (value: number | null) => (value === null ? null : String(value));
  return {
    messageDays: text(rules.messageDays),
    limitMb: text(rules.limitMb),
  };
}

/** The numbers of the fields; an empty field is no number, which the schema refuses. */
export function toRules(draft: Draft): RetentionRules {
  const number = (value: string | null) =>
    value === null ? null : Number.parseFloat(value.trim() || "x");
  return {
    messageDays: number(draft.messageDays),
    limitMb: number(draft.limitMb),
  };
}

/** Whether `next` removes something that `saved` keeps, so the user is asked first. */
export function isStricter(next: RetentionRules, saved: RetentionRules): boolean {
  return RULES.some(({ field }) => {
    const [value, before] = [next[field], saved[field]];
    return value !== null && (before === null || value < before);
  });
}

/** What the rules would remove today, in words. */
export function removes({ chats, messages }: RetentionPreviewResponse): string {
  if (chats === 0 && messages === 0) return "Today, these rules would remove nothing.";
  const parts = [
    chats > 0 && plural(chats, "thread"),
    messages > 0 && plural(messages, "old message"),
  ].filter(Boolean);
  return `Today, these rules would remove ${parts.join(" and ")}.`;
}

/** When the rules start, or what they did last. */
export function standing(retention: RetentionResponse, now = Date.now()): string {
  const { startsAt, lastRun } = retention;
  if (startsAt && Date.parse(startsAt) > now) return `Nothing is removed before ${date(startsAt)}.`;
  if (!lastRun) return startsAt ? "The first run is due." : "Nothing is removed.";
  const { at, chats, messages } = lastRun;
  return `The last run, ${dateTime(at)}, removed ${plural(chats, "thread")} and ${plural(messages, "old message")}.`;
}
