import { EmojiPicker } from "@web/components/EmojiPicker/EmojiPicker";
import { hasPopover } from "@web/components/Popover/anchored";
import { type ReactNode, useId, useRef, useState } from "react";
import { LuSmilePlus } from "react-icons/lu";

type IconFieldProps = {
  label?: string;
  /** The form field's name: a hidden input holds the icon, so the form reads it as before. */
  name?: string;
  /** The icon; empty for none. */
  value: string;
  onChange: (icon: string) => void;
  /** A message for this field (the server's or the form's check). */
  error?: string;
  hint?: ReactNode;
};

/**
 * A project's icon: a button showing the emoji (or a prompt to choose one) that opens the emoji
 * picker, and Clear while one is set, since the icon is optional. The value goes with the form in
 * a hidden input named `name`.
 */
export function IconField({
  label = "Icon",
  name = "icon",
  value,
  onChange,
  error,
  hint,
}: IconFieldProps) {
  const id = useId();
  const button = useRef<HTMLButtonElement>(null);
  const [open, setOpen] = useState(false);
  const [popover] = useState(hasPopover);
  const described = [error ? `${id}-error` : "", hint ? `${id}-hint` : ""].join(" ").trim();

  return (
    <div className="relative">
      <span id={`${id}-label`} className="field-label">
        {label}
      </span>
      <div className="mt-1.5 flex items-center gap-1.5">
        <button
          ref={button}
          type="button"
          {...(popover ? { popoverTarget: `${id}-picker` } : { onClick: () => setOpen(!open) })}
          aria-haspopup="dialog"
          aria-expanded={open}
          aria-labelledby={`${id}-label ${id}-value`}
          aria-describedby={described || undefined}
          aria-invalid={error ? true : undefined}
          className="icon-trigger"
        >
          {value ? (
            <span aria-hidden className="text-xl leading-none">
              {value}
            </span>
          ) : (
            <LuSmilePlus aria-hidden className="size-[1.125rem] text-muted" />
          )}
          <span id={`${id}-value`} className="sr-only">
            {value ? value : "none, choose one"}
          </span>
        </button>
        {value ? (
          <button type="button" onClick={() => onChange("")} className="button-quiet px-2.5">
            Clear
          </button>
        ) : null}
        <input type="hidden" name={name} value={value} />
      </div>
      <EmojiPicker
        id={`${id}-picker`}
        anchor={button}
        value={value}
        onPick={onChange}
        open={open}
        onOpenChange={setOpen}
        popover={popover}
      />
      {hint ? (
        <p id={`${id}-hint`} className="field-hint">
          {hint}
        </p>
      ) : null}
      {error ? (
        <p id={`${id}-error`} className="field-error">
          {error}
        </p>
      ) : null}
    </div>
  );
}
