import { SettingsPage } from "@web/components/Settings/SettingsPage";
import { AccentPicker, ThemePicker } from "@web/components/Settings/ThemePicker";

/** Settings, Appearance: the theme and accent color, kept on this device. */
export default function AppearancePage() {
  return (
    <SettingsPage title="Appearance" description="Kept on this device.">
      <div className="divide-y divide-line border-y border-line">
        <ThemePicker />
        <AccentPicker />
      </div>
    </SettingsPage>
  );
}
