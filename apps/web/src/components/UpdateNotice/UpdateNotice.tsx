import { useOutdated } from "@web/pwa/release";
import { type FC, useState } from "react";

const ACTION = "rounded-sm px-2 py-1 font-semibold underline-offset-4 hover:underline";

/** Offers a reload to a page that has been open since before an update. It never reloads by itself. */
export const UpdateNotice: FC = () => {
  const outdated = useOutdated();
  const [dismissed, setDismissed] = useState(false);

  return (
    <div
      aria-live="polite"
      className="pointer-events-none fixed inset-x-4 top-4 z-50 flex justify-center"
    >
      {outdated && !dismissed && (
        <div className="pointer-events-auto flex flex-wrap items-center gap-2 rounded-md py-2 pr-2 pl-4 text-sm bg-fg text-canvas shadow-lg">
          <span className="mr-2">A new version is ready.</span>
          <button type="button" className={ACTION} onClick={() => window.location.reload()}>
            Reload
          </button>
          <button type="button" className={ACTION} onClick={() => setDismissed(true)}>
            Later
          </button>
        </div>
      )}
    </div>
  );
};
