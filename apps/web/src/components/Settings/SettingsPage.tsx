import { DialogClose } from "@web/components/Dialog/Modal";
import { PageTitle } from "@web/components/Layout/PageTitle";
import path from "@web/routes/path";
import type { ReactNode } from "react";
import { LuArrowLeft } from "react-icons/lu";
import { Link } from "react-router-dom";

type SettingsPageProps = {
  /** The tab title, in title case. */
  title: string;
  /** The page heading when it differs from `title` (a provider's name, for example). */
  heading?: ReactNode;
  description?: ReactNode;
  /** The list this page belongs to. */
  back?: { to: string; label: string };
  /** Buttons beside the heading. */
  actions?: ReactNode;
  children: ReactNode;
};

/**
 * One Settings screen in the Settings dialog: a bar with back, the heading, its actions, and
 * Close, over the screen's sections, which scroll under it. A section's own page goes back to
 * its list; phones also go back from a section to Settings' list of sections.
 */
export function SettingsPage({
  title,
  heading,
  description,
  back,
  actions,
  children,
}: SettingsPageProps) {
  const to = back ?? { to: path.settings, label: "Settings" };
  return (
    <section aria-labelledby="settings-heading" className="flex min-h-0 flex-1 flex-col">
      <PageTitle page={title} />
      <div className="flex min-h-14 shrink-0 items-center gap-1 border-b border-line px-2 md:px-8">
        <Link
          to={to.to}
          aria-label={`Back to ${to.label}`}
          title={to.label}
          className={`icon-button ${back ? "" : "md:hidden"}`}
        >
          <LuArrowLeft aria-hidden />
        </Link>
        <h2
          id="settings-heading"
          className="min-w-0 flex-1 truncate pl-1 text-[0.9375rem] font-semibold tracking-tight"
        >
          {heading ?? title}
        </h2>
        {actions ? <div className="flex shrink-0 items-center gap-2 pr-1">{actions}</div> : null}
        <DialogClose />
      </div>
      <div className="min-h-0 flex-1 overflow-y-auto overscroll-contain px-4 py-5 md:px-8">
        {description ? (
          <div className="mb-5 break-words text-sm text-muted">{description}</div>
        ) : null}
        <div className="space-y-8">{children}</div>
      </div>
    </section>
  );
}
