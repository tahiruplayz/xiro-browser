import { Group, Row } from "./controls";

// Mirrors `xiro_core::shortcuts::lookup`.
const SHORTCUTS: [string, [string, string][]][] = [
  [
    "Tabs and windows",
    [
      ["New tab", "Ctrl+T"],
      ["Close tab", "Ctrl+W, Ctrl+F4"],
      ["Reopen closed tab", "Ctrl+Shift+T"],
      ["Next / previous tab", "Ctrl+Tab / Ctrl+Shift+Tab"],
      ["Go to tab 1–8, last tab", "Ctrl+1–8, Ctrl+9"],
      ["New window", "Ctrl+N"],
      ["New private window", "Ctrl+Shift+N"],
      ["Close window", "Ctrl+Shift+W"],
    ],
  ],
  [
    "Navigation",
    [
      ["Focus the address bar", "Ctrl+L, Alt+D, F6"],
      ["Search", "Ctrl+K, Ctrl+E"],
      ["Back / forward", "Alt+Left / Alt+Right"],
      ["Home page", "Alt+Home"],
      ["Reload", "Ctrl+R, F5"],
      ["Reload ignoring cache", "Ctrl+Shift+R, Ctrl+F5"],
      ["Stop", "Esc"],
    ],
  ],
  [
    "Page",
    [
      ["Find in page", "Ctrl+F"],
      ["Next / previous match", "Ctrl+G, F3 / Ctrl+Shift+G, Shift+F3"],
      ["Zoom in / out / reset", "Ctrl+Plus / Ctrl+Minus / Ctrl+0"],
      ["Full screen", "F11"],
      ["Print", "Ctrl+P"],
      ["Mute tab", "Ctrl+M"],
      ["Developer tools", "F12, Ctrl+Shift+I"],
    ],
  ],
  [
    "XIRO",
    [
      ["Bookmark this page", "Ctrl+D"],
      ["Bookmark all tabs", "Ctrl+Shift+D"],
      ["Show or hide bookmarks bar", "Ctrl+Shift+B"],
      ["Bookmarks", "Ctrl+Shift+O"],
      ["History", "Ctrl+H"],
      ["Downloads", "Ctrl+J"],
      ["Settings", "Ctrl+,"],
      ["Clear browsing data", "Ctrl+Shift+Delete"],
    ],
  ],
];

export function Shortcuts() {
  return (
    <>
      {SHORTCUTS.map(([title, rows]) => (
        <Group key={title} title={title}>
          {rows.map(([label, keys]) => (
            <Row key={label} label={label}>
              <kbd>{keys}</kbd>
            </Row>
          ))}
        </Group>
      ))}
    </>
  );
}
