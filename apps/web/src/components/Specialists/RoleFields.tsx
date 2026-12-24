import type { SpecialistTier } from "@copilot/contracts";
import { Select } from "@web/components/Form/Select";
import { TextField } from "@web/components/Form/TextField";
import {
  agentsFor,
  type Role,
  TIER_LABELS,
  useSpecialists,
} from "@web/components/Specialists/specialists";
import { useSettingsQuery } from "@web/hooks/useSwitches";
import path from "@web/routes/path";
import { useId } from "react";
import { Link } from "react-router-dom";

const TIER_HINTS = {
  assistant: "Talks to you under its own name, in the way its instructions describe.",
  agent: "Looks after one area, such as fitness, and can have experts of its own.",
  expert: "Does one narrow job and asks nobody.",
} as const;

/** What a project is: an assistant, or an agent or expert, whose expert, and the line a model picks it by. */
export function RoleFields({
  tiers,
  value,
  onChange,
  errors,
  projectId,
}: {
  /** The kinds to choose from. */
  tiers: readonly SpecialistTier[];
  value: Role;
  onChange: (role: Role) => void;
  errors: Record<string, string>;
  /** The project that has the role, once it exists. */
  projectId?: string;
}) {
  const name = useId();
  const agents = agentsFor(useSpecialists().data ?? [], projectId);
  const settings = useSettingsQuery();
  return (
    <>
      <fieldset>
        <legend className="field-label mb-1.5">Kind</legend>
        <div className="segments">
          {tiers.map((tier) => (
            <label key={tier} className="segment">
              <input
                type="radio"
                name={name}
                value={tier}
                checked={value.tier === tier}
                onChange={() => onChange({ ...value, tier })}
                className="sr-only"
              />
              {TIER_LABELS[tier]}
            </label>
          ))}
        </div>
        <p className="field-hint">{TIER_HINTS[value.tier]}</p>
      </fieldset>
      {value.tier === "expert" && agents.length > 0 ? (
        <Select
          label="Who May Ask It"
          value={value.parentId}
          onChange={(event) => onChange({ ...value, parentId: event.target.value })}
          error={errors.parentId}
        >
          <option value="">Every Assistant and Agent</option>
          {agents.map((agent) => (
            <option key={agent.projectId} value={agent.projectId}>
              {`Only ${agent.name}`}
            </option>
          ))}
        </Select>
      ) : null}
      {value.tier === "assistant" ? null : (
        <TextField
          label="Purpose"
          name="purpose"
          value={value.purpose}
          onChange={(event) => onChange({ ...value, purpose: event.target.value })}
          autoComplete="off"
          placeholder="Tracks meals and suggests what to eat"
          hint="One line. An assistant picks who to ask by it."
          error={errors.purpose}
        />
      )}
      {value.tier !== "assistant" && settings.data && !settings.data.specialists ? (
        <p className="form-warning">
          An assistant asks nobody until you turn on Agents and Experts.{" "}
          <Link to={path.features} className="underline">
            Open Features
          </Link>
        </p>
      ) : null}
    </>
  );
}
