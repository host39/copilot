import { addTags } from "@web/components/Tags/tags";
import { type ReactNode, useId, useRef, useState } from "react";
import { LuX } from "react-icons/lu";

type TagEditorProps = {
  label: string;
  /** Hides the label (the panel around it names the tags already). */
  hideLabel?: boolean;
  /** The tags, in order. */
  value: readonly string[];
  /** Called with the whole list after each change, checked by the server's rules. */
  onChange: (tags: string[]) => void;
  hint?: ReactNode;
  /** The server's message for the tags. */
  error?: string;
  disabled?: boolean;
  placeholder?: string;
};

/**
 * LiteLLM tags as chips over a field: type a tag, then Enter or a comma adds it (a paste of several
 * separated by commas adds them all); Backspace in the empty field removes the last one, and each
 * chip's x removes it. A tag the server would refuse stays in the field with the server's message
 * under it. Leaving the field adds what it holds.
 */
export function TagEditor({
  label,
  hideLabel = false,
  value,
  onChange,
  hint,
  error,
  disabled = false,
  placeholder = "Add a tag",
}: TagEditorProps) {
  const id = useId();
  const field = useRef<HTMLInputElement>(null);
  const [text, setText] = useState("");
  const [problem, setProblem] = useState<string | null>(null);
  const message = problem ?? error ?? null;
  const described = [hint ? `${id}-hint` : "", message ? `${id}-problem` : ""].join(" ").trim();

  /** Adds `typed` to the tags; `rest` stays in the field (what follows the last comma). */
  function commit(typed: string, rest = "") {
    if (typed.trim() === "") {
      setText(rest);
      return;
    }
    const result = addTags(value, typed);
    if (result.problem !== null) {
      setProblem(result.problem);
      setText(typed + (rest ? `,${rest}` : ""));
      return;
    }
    setProblem(null);
    setText(rest);
    if (result.tags.join(",") !== value.join(",")) onChange(result.tags);
  }

  function remove(index: number) {
    setProblem(null);
    onChange(value.filter((_, at) => at !== index));
    field.current?.focus();
  }

  return (
    <div>
      <label htmlFor={id} className={hideLabel ? "sr-only" : "field-label"}>
        {label}
      </label>
      {value.length > 0 ? (
        <ul aria-label={label} className={`flex flex-wrap gap-1 ${hideLabel ? "" : "mt-1.5"}`}>
          {value.map((tag, index) => (
            <li key={tag} className="tag-chip">
              {tag}
              <button
                type="button"
                onClick={() => remove(index)}
                disabled={disabled}
                aria-label={`Remove ${tag}`}
                className="flex size-6 shrink-0 items-center justify-center rounded-md text-muted hover:bg-raised hover:text-fg focus-visible:outline-2 focus-visible:outline-accent pointer-coarse:size-10"
              >
                <LuX aria-hidden className="size-3.5" />
              </button>
            </li>
          ))}
        </ul>
      ) : null}
      <input
        ref={field}
        id={id}
        value={text}
        disabled={disabled}
        placeholder={placeholder}
        autoComplete="off"
        autoCapitalize="none"
        spellCheck={false}
        enterKeyHint="done"
        aria-invalid={message ? true : undefined}
        aria-describedby={described || undefined}
        onChange={(event) => {
          const next = event.target.value;
          setProblem(null);
          // A comma ends a tag, also from keyboards that report no key (Android's) and pastes.
          const comma = next.lastIndexOf(",");
          if (comma === -1) setText(next);
          else commit(next.slice(0, comma), next.slice(comma + 1));
        }}
        onKeyDown={(event) => {
          if (event.nativeEvent.isComposing) return;
          if (event.key === "Enter") {
            event.preventDefault();
            commit(text);
          } else if (event.key === "Backspace" && text === "" && value.length > 0) {
            event.preventDefault();
            remove(value.length - 1);
          }
        }}
        onBlur={() => {
          if (text.trim() !== "") commit(text);
        }}
        className={`field-input ${hideLabel && value.length === 0 ? "mt-0" : ""}`}
      />
      {hint ? (
        <p id={`${id}-hint`} className="field-hint">
          {hint}
        </p>
      ) : null}
      {message ? (
        <p id={`${id}-problem`} role="alert" className="field-error">
          {message}
        </p>
      ) : null}
    </div>
  );
}
