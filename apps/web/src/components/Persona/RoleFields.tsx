import type { PersonaKind } from "@copilot/contracts";
import { Select } from "@web/components/Form/Select";
import { Switch } from "@web/components/Form/Switch";
import { TextField } from "@web/components/Form/TextField";
import { assistantsOf, KIND_LABELS, type Role } from "@web/components/Persona/roles";
import { usePersonas } from "@web/hooks/usePersonas";
import { useSettingsQuery } from "@web/hooks/useSwitches";
import path from "@web/routes/path";
import { useId } from "react";
import { Link } from "react-router-dom";

const KIND_HINTS: Record<PersonaKind, string> = {
  assistant: "Looks after one area, such as fitness, and can have agents of its own.",
  agent: "Does one narrow job and asks nobody.",
};

/** What it is: an assistant with or without privileges, or an agent and who may ask it. */
export function RoleFields({
  value,
  onChange,
  errors,
  personaId,
  choosesKind = false,
}: {
  value: Role;
  onChange: (role: Role) => void;
  errors: Record<string, string>;
  /** The assistant or agent that has the role, once it exists. */
  personaId?: string;
  /** Offers to turn an assistant into an agent and back. */
  choosesKind?: boolean;
}) {
  const name = useId();
  const parents = assistantsOf(usePersonas().data ?? []).filter(
    (item) => !item.privileged && item.id !== personaId
  );
  const settings = useSettingsQuery();
  return (
    <>
      {choosesKind ? (
        <fieldset>
          <legend className="field-label mb-1.5">Kind</legend>
          <div className="segments">
            {(["assistant", "agent"] as const).map((kind) => (
              <label key={kind} className="segment">
                <input
                  type="radio"
                  name={name}
                  value={kind}
                  checked={value.kind === kind}
                  onChange={() => onChange({ ...value, kind })}
                  className="sr-only"
                />
                {KIND_LABELS[kind]}
              </label>
            ))}
          </div>
          <p className="field-hint">{KIND_HINTS[value.kind]}</p>
          {errors.kind ? <p className="field-error">{errors.kind}</p> : null}
        </fieldset>
      ) : null}
      {value.kind === "assistant" ? (
        <div>
          <Switch
            label="Privileged"
            hint="It may ask your other assistants and agents, and set them up when you approve."
            checked={value.privileged}
            onChange={(event) => onChange({ ...value, privileged: event.target.checked })}
          />
          {errors.privileged ? <p className="field-error">{errors.privileged}</p> : null}
        </div>
      ) : null}
      {value.kind === "agent" && (parents.length > 0 || value.parentId) ? (
        <Select
          label="Who May Ask It"
          value={value.parentId}
          onChange={(event) => onChange({ ...value, parentId: event.target.value })}
          error={errors.parentId}
        >
          <option value="">Every Assistant</option>
          {parents.map((item) => (
            <option key={item.id} value={item.id}>
              {`Only ${item.name}`}
            </option>
          ))}
        </Select>
      ) : null}
      {value.kind === "assistant" && value.privileged ? null : (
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
      {settings.data && !settings.data.specialists ? (
        <p className="form-warning">
          Assistants ask nobody until you turn on Ask Assistants and Agents.{" "}
          <Link to={path.features} className="underline">
            Open Features
          </Link>
        </p>
      ) : null}
    </>
  );
}
