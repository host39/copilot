import type { ButtonHTMLAttributes, FC, PropsWithChildren } from "react";
import { LuLoaderCircle } from "react-icons/lu";

type ButtonVariant = "primary" | "secondary" | "danger" | "ghost";

type ButtonProps = {
  variant?: ButtonVariant;
  /** Shows a spinner and disables the button while an action runs. */
  busy?: boolean;
} & ButtonHTMLAttributes<HTMLButtonElement>;

const VARIANT_CLASS_MAP: Record<ButtonVariant, string> = {
  primary: "bg-accent text-on-accent hover:bg-accent-hover",
  secondary: "border border-line bg-canvas text-fg hover:bg-raised",
  danger: "border border-line bg-canvas text-danger hover:bg-raised",
  ghost: "text-fg hover:bg-raised",
};

const Button: FC<PropsWithChildren<ButtonProps>> = ({
  children,
  className,
  variant = "primary",
  busy = false,
  disabled,
  type = "button",
  ...rest
}) => {
  const variantClass = VARIANT_CLASS_MAP[variant];
  const baseClassName =
    "inline-flex min-h-8 items-center justify-center gap-2 rounded-md px-3 py-1 text-sm font-medium pointer-coarse:min-h-10 transition-colors focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-accent disabled:cursor-not-allowed disabled:opacity-60";

  return (
    <button
      type={type}
      disabled={disabled || busy}
      aria-busy={busy || undefined}
      className={`${baseClassName} ${variantClass} ${className ?? ""}`}
      {...rest}
    >
      {busy ? <LuLoaderCircle className="size-4 animate-spin" aria-hidden /> : null}
      {children}
    </button>
  );
};

export default Button;
