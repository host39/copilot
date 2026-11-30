import { Modal } from "@web/components/Dialog/Modal";
import { ComboKeys } from "@web/components/Shortcuts/Keys";
import { GROUPS, isMac, SHORTCUTS } from "@web/shortcuts";
import { Fragment } from "react";

/**
 * The cheat sheet (`?`, or Ctrl+/ anywhere): every shortcut of the registry by group, with the
 * platform's keys (Cmd on a Mac, Ctrl elsewhere).
 */
export function ShortcutsDialog({
  open,
  onClose,
  mac = isMac(),
}: {
  open: boolean;
  onClose: () => void;
  mac?: boolean;
}) {
  return (
    <Modal open={open} title="Keyboard Shortcuts" onClose={onClose} placement="large">
      <div className="gap-8 sm:columns-2">
        {GROUPS.map((group) => (
          <section
            key={group}
            aria-labelledby={`shortcuts-${group}`}
            className="mb-6 break-inside-avoid last:mb-0"
          >
            <h2 id={`shortcuts-${group}`} className="mb-1.5 text-xs font-medium text-muted">
              {group}
            </h2>
            <dl className="divide-y divide-line border-y border-line text-sm">
              {SHORTCUTS.filter((item) => item.group === group).map((item) => (
                <div key={item.id} className="flex items-center justify-between gap-3 py-1.5">
                  <dt className="min-w-0">{item.label}</dt>
                  <dd className="flex shrink-0 flex-wrap items-center justify-end gap-1.5 text-xs text-muted">
                    {item.combos.map((combo, index) => (
                      <Fragment key={combo.key + String(combo.mod) + String(combo.shift)}>
                        {index > 0 ? <span>or</span> : null}
                        <ComboKeys combo={combo} mac={mac} />
                      </Fragment>
                    ))}
                  </dd>
                </div>
              ))}
            </dl>
          </section>
        ))}
      </div>
    </Modal>
  );
}
