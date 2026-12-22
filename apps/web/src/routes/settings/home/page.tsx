import { SettingsPage } from "@web/components/Settings/SettingsPage";
import { TileEditor } from "@web/routes/home/customize";
import { readTiles, saveTiles } from "@web/routes/home/tiles";
import { useState } from "react";

/** Settings, Home: which cards the new chat screen shows, and their order, kept on this device. */
export default function HomeSettingsPage() {
  const [tiles, setTiles] = useState(readTiles);
  return (
    <SettingsPage
      title="Home"
      description="The cards under a new chat, in this order. Kept on this device."
    >
      <TileEditor
        tiles={tiles}
        onChange={(next) => {
          saveTiles(next);
          setTiles(next);
        }}
      />
    </SettingsPage>
  );
}
