import type { ModelResponse, ReasoningLevel } from "@copilot/contracts";
import { describeError } from "@web/api/errors";
import { Badge } from "@web/components/Badge/Badge";
import Button from "@web/components/Button/Button";
import { Modal, useModalBusy } from "@web/components/Dialog/Modal";
import { FormAlert } from "@web/components/Form/FormAlert";
import {
  fitLevel,
  groupModels,
  levelLabel,
  modelSummary,
  recentIds,
  recentModels,
  remember,
} from "@web/components/ModelPicker/models";
import { ariaKeys } from "@web/components/Shortcuts/Keys";
import { useShortcuts } from "@web/hooks/useShortcuts";
import path from "@web/routes/path";
import { withHint } from "@web/shortcuts";
import { type ReactNode, useId, useRef, useState } from "react";
import { LuChevronDown } from "react-icons/lu";
import { Link } from "react-router-dom";

type Choice = { modelId: string; reasoning: ReasoningLevel | null };

type ModelPickerProps = {
  /** `GET /models`: the enabled, available models. */
  models: ModelResponse[];
  /** The chosen model; `null` (or a model that is gone) asks for one. */
  modelId: string | null;
  reasoning: ReasoningLevel | null;
  /** Saves a choice; a rejected promise keeps the sheet open with the error. */
  onChange: (choice: Choice) => unknown;
  disabled?: boolean;
  /**
   * In the composer's bottom row, beside Send: quiet text without the capability icons, with the
   * model's name cut short so the row's buttons keep their room on phones.
   */
  compact?: boolean;
  /** Ctrl/Cmd+Shift+M opens it (the composer's picker; one per screen). */
  shortcut?: boolean;
};

/**
 * The model picker: a button with the chosen model and its reasoning level, which opens a sheet
 * with the recent models and the models grouped by connection. The reasoning level is chosen in
 * the request settings; a model without that level keeps the default.
 */
export function ModelPicker({
  models,
  modelId,
  reasoning,
  onChange,
  disabled = false,
  compact = false,
  shortcut = false,
}: ModelPickerProps) {
  const [open, setOpen] = useState(false);
  const button = useRef<HTMLButtonElement>(null);
  useShortcuts(
    {
      model: () => {
        if (disabled) return false;
        button.current?.focus();
        setOpen(true);
      },
    },
    shortcut
  );
  const current = models.find((model) => model.id === modelId);
  const label = current
    ? current.displayName
    : models.length === 0
      ? "No models"
      : "Choose a Model";

  return (
    <>
      <button
        ref={button}
        type="button"
        onClick={() => setOpen(true)}
        disabled={disabled}
        aria-haspopup="dialog"
        aria-keyshortcuts={shortcut ? ariaKeys("model") : undefined}
        title={
          shortcut ? withHint("Choose a model", "model") : compact ? "Choose a model" : undefined
        }
        className={
          compact
            ? "inline-flex min-h-8 min-w-0 max-w-44 items-center gap-1 rounded-md px-2 text-sm pointer-coarse:min-h-10 text-fg hover:bg-raised focus-visible:outline-2 focus-visible:outline-accent disabled:opacity-60 sm:max-w-xs"
            : "inline-flex min-h-10 min-w-0 max-w-full items-center gap-2 rounded-md px-3 text-sm font-medium hover:bg-raised disabled:opacity-60"
        }
      >
        <span className="sr-only">Model: </span>
        <span className="truncate">{label}</span>
        {current?.capabilities.reasoning ? (
          <span className={`shrink-0 text-xs text-muted ${compact ? "hidden sm:inline" : ""}`}>
            {levelLabel(fitLevel(current, reasoning), current)}
          </span>
        ) : null}
        <LuChevronDown aria-hidden className="size-3.5 shrink-0 text-muted" />
      </button>
      <Modal open={open} title="Choose a Model" onClose={() => setOpen(false)}>
        <Sheet
          models={models}
          initial={{ modelId: current?.id ?? "", reasoning: fitLevel(current, reasoning) }}
          onCancel={() => setOpen(false)}
          recent={recentIds()}
          onPick={async (choice) => {
            await onChange(choice);
            remember(choice.modelId);
            setOpen(false);
          }}
        />
      </Modal>
    </>
  );
}

function Option({ name, value, checked, onChange, children }: OptionProps) {
  return (
    <label className="choice-card items-start gap-3">
      <input
        type="radio"
        name={name}
        value={value}
        checked={checked}
        onChange={onChange}
        className="mt-1 shrink-0"
      />
      <span className="min-w-0 flex-1">{children}</span>
    </label>
  );
}

type OptionProps = {
  name: string;
  value: string;
  checked: boolean;
  onChange: () => void;
  children: ReactNode;
};

type SheetProps = {
  models: ModelResponse[];
  initial: Choice;
  /** Ids of the models picked last, newest first. */
  recent?: string[];
  onCancel: () => void;
  onPick: (choice: Choice) => Promise<void>;
};

/** The sheet's form: the recent models, then one radio group per connection. */
export function Sheet({ models, initial, recent = [], onCancel, onPick }: SheetProps) {
  const [choice, setChoice] = useState<Choice>(initial);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string>();
  const id = useId();
  const groups = groupModels(models);
  const latest = recentModels(models, recent);
  useModalBusy(busy);
  const model = models.find((item) => item.id === choice.modelId);

  if (groups.length === 0) {
    return (
      <p className="text-sm text-muted">
        No models yet.{" "}
        <Link to={path.welcome} className="text-link">
          Add a Provider
        </Link>{" "}
        or turn on models in{" "}
        <Link to={path.providers} className="text-link">
          Settings
        </Link>
        .
      </p>
    );
  }

  return (
    <form
      className="space-y-5"
      onSubmit={async (event) => {
        event.preventDefault();
        if (!model) return;
        setBusy(true);
        setError(undefined);
        try {
          await onPick({ modelId: model.id, reasoning: fitLevel(model, choice.reasoning) });
        } catch (failure) {
          setError(describeError(failure).message);
        } finally {
          setBusy(false);
        }
      }}
    >
      {latest.length > 0 ? (
        <fieldset className="space-y-2">
          <legend className="mb-2 text-xs font-medium uppercase tracking-wider text-muted">
            Recent
          </legend>
          {latest.map((item) => (
            <Option
              key={item.id}
              name={`${id}-recent`}
              value={item.id}
              checked={item.id === choice.modelId}
              onChange={() => setChoice({ modelId: item.id, reasoning: choice.reasoning })}
            >
              <span className="flex flex-wrap items-center gap-2 font-medium">
                {item.displayName}
                {item.shared ? <Badge tone="accent">Shared</Badge> : null}
              </span>
              <span className="block text-xs text-muted">{item.providerName}</span>
            </Option>
          ))}
        </fieldset>
      ) : null}

      {groups.map((group) => (
        <fieldset key={group.providerId} className="space-y-2">
          <legend className="mb-2 text-xs font-medium uppercase tracking-wider text-muted">
            {group.provider}
          </legend>
          {group.models.map((item) => (
            <Option
              key={item.id}
              name={`${id}-model`}
              value={item.id}
              checked={item.id === choice.modelId}
              onChange={() => setChoice({ modelId: item.id, reasoning: choice.reasoning })}
            >
              <span className="flex flex-wrap items-center gap-2 font-medium">
                {item.displayName}
                {item.shared && !group.shared ? <Badge tone="accent">Shared</Badge> : null}
              </span>
              <span className="block text-xs text-muted">
                {group.shared ? `${item.providerName} · ${modelSummary(item)}` : modelSummary(item)}
              </span>
            </Option>
          ))}
        </fieldset>
      ))}

      <FormAlert>{error}</FormAlert>
      <div className="flex flex-col-reverse gap-2 sm:flex-row sm:justify-end">
        <Button variant="secondary" onClick={onCancel} disabled={busy}>
          Cancel
        </Button>
        <Button type="submit" busy={busy} disabled={!model}>
          Use Model
        </Button>
      </div>
    </form>
  );
}
