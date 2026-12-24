import type { Features } from "@copilot/contracts";
import { isAdmin, useUser } from "@web/auth/session";
import { DialogClose, DialogHeader } from "@web/components/Dialog/Modal";
import { PageLoading } from "@web/components/Suspense/PageLoading";
import { useEncrypted } from "@web/hooks/useEncryption";
import { useFeatures } from "@web/hooks/useFeatures";
import path from "@web/routes/path";
import { Suspense } from "react";
import type { IconType } from "react-icons";
import {
  LuBlocks,
  LuBrain,
  LuChartColumn,
  LuChevronRight,
  LuClipboardCheck,
  LuHistory,
  LuHouse,
  LuLaptop,
  LuLock,
  LuNotebookText,
  LuPalette,
  LuPlug,
  LuScrollText,
  LuServer,
  LuToggleRight,
  LuUserRound,
  LuUsers,
} from "react-icons/lu";
import { Link, Outlet, useLocation } from "react-router-dom";

type SettingsSection = { to: string; label: string; icon: IconType };

/**
 * Settings' sections, for this user (Providers and Users are for administrators) and what the
 * server has on. An encrypted account brings its own AI connections.
 */
export function settingsSections(
  admin: boolean,
  features: Pick<Features, "memory" | "plugins">,
  encrypted = false
): SettingsSection[] {
  return [
    { to: path.account, label: "Account", icon: LuUserRound },
    { to: path.appearance, label: "Appearance", icon: LuPalette },
    { to: path.homeSettings, label: "Home", icon: LuHouse },
    { to: path.instructions, label: "Personal Instructions", icon: LuScrollText },
    ...(features.memory ? [{ to: path.memory, label: "Memory", icon: LuBrain }] : []),
    { to: path.notes, label: "Notes", icon: LuNotebookText },
    { to: path.features, label: "Features", icon: LuToggleRight },
    { to: path.usage, label: "Usage", icon: LuChartColumn },
    { to: path.review, label: "Review", icon: LuClipboardCheck },
    { to: path.retention, label: "Retention", icon: LuHistory },
    ...(features.plugins ? [{ to: path.plugins, label: "Plugins", icon: LuBlocks }] : []),
    ...(encrypted ? [{ to: path.connections, label: "AI Connections", icon: LuPlug }] : []),
    ...(admin ? [{ to: path.providers, label: "Providers", icon: LuPlug }] : []),
    { to: path.toolServers, label: "Tool Servers", icon: LuServer },
    { to: path.devices, label: "Devices", icon: LuLaptop },
    { to: path.encryption, label: "Encryption", icon: LuLock },
    ...(admin ? [{ to: path.users, label: "Users", icon: LuUsers }] : []),
  ];
}

/**
 * The section `pathname` shows: the one it starts with, Account for Settings itself (wide
 * windows show Account there), or `null`.
 */
export function currentSection(sections: SettingsSection[], pathname: string): string | null {
  const at = pathname.replace(/\/+$/, "");
  if (at === path.settings) return path.account;
  return sections.find((item) => at === item.to || at.startsWith(`${item.to}/`))?.to ?? null;
}

/**
 * Settings, in its dialog: the sections in a list at the left and the section at the right.
 * Phones show the list alone at `/settings` and a section alone at its address, with a back
 * button to the list; wide windows show Account at `/settings`.
 */
export default function SettingsLayout() {
  const user = useUser();
  const { pathname } = useLocation();
  const sections = settingsSections(isAdmin(user), useFeatures(), useEncrypted());
  const current = currentSection(sections, pathname);
  const list = pathname.replace(/\/+$/, "") === path.settings;

  return (
    <div className="flex h-full min-h-0 flex-col md:flex-row">
      <nav
        aria-label="Settings"
        className={`${list ? "flex" : "hidden"} min-h-0 flex-1 flex-col md:flex md:w-56 md:flex-none md:border-r md:border-line md:bg-surface`}
      >
        <DialogHeader
          title="Settings"
          closable={false}
          actions={<DialogClose className="md:hidden" />}
          className="md:min-h-14 md:border-b-0"
        />
        <ul className="min-h-0 flex-1 overflow-y-auto p-2 md:pt-0">
          {sections.map((section) => {
            const Icon = section.icon;
            const active = section.to === current;
            return (
              <li key={section.to}>
                <Link
                  to={section.to}
                  aria-current={active ? "page" : undefined}
                  // Phones show the list alone at Settings itself: nothing is open there yet.
                  className={`nav-item max-md:min-h-11 ${list ? "max-md:bg-transparent max-md:font-normal" : ""}`}
                >
                  <Icon aria-hidden className="shrink-0 text-muted" />
                  <span className="min-w-0 flex-1 truncate">{section.label}</span>
                  <LuChevronRight aria-hidden className="shrink-0 text-muted md:hidden" />
                </Link>
              </li>
            );
          })}
        </ul>
      </nav>
      <div className={`${list ? "hidden" : "flex"} min-h-0 min-w-0 flex-1 flex-col md:flex`}>
        <Suspense fallback={<PageLoading />}>
          <Outlet />
        </Suspense>
      </div>
    </div>
  );
}
