import { Switch } from "@web/components/Form/Switch";
import { moveTile, TILE_LABELS, type TileChoice } from "@web/routes/home/tiles";
import { LuArrowDown, LuArrowUp } from "react-icons/lu";

/** The home screen's cards with a switch each, and buttons that move them. */
export function TileEditor({
  tiles,
  onChange,
}: {
  tiles: TileChoice[];
  onChange: (tiles: TileChoice[]) => void;
}) {
  return (
    <ul className="divide-y divide-line">
      {tiles.map((tile, index) => {
        const label = TILE_LABELS[tile.name];
        return (
          <li key={tile.name} className="flex items-center gap-1 py-1.5">
            <Switch
              className="mr-2 flex-1"
              label={label}
              checked={tile.shown}
              onChange={(event) =>
                onChange(
                  tiles.map((item) =>
                    item === tile ? { ...item, shown: event.target.checked } : item
                  )
                )
              }
            />
            <button
              type="button"
              className="icon-button"
              aria-label={`Move ${label} Up`}
              disabled={index === 0}
              onClick={() => onChange(moveTile(tiles, index, -1))}
            >
              <LuArrowUp aria-hidden />
            </button>
            <button
              type="button"
              className="icon-button"
              aria-label={`Move ${label} Down`}
              disabled={index === tiles.length - 1}
              onClick={() => onChange(moveTile(tiles, index, 1))}
            >
              <LuArrowDown aria-hidden />
            </button>
          </li>
        );
      })}
    </ul>
  );
}
