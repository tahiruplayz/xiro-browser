import type { WindowTheme } from "../../types";
import { Group, Select, Toggle, type SectionProps } from "./controls";

export function Appearance({ settings, patch }: SectionProps) {
  return (
    <>
      <Group title="Theme">
        <Select<WindowTheme>
          label="Colour scheme"
          detail="Private windows are always dark."
          value={settings.colorScheme}
          options={[
            ["system", "Follow Windows"],
            ["light", "Light"],
            ["dark", "Dark"],
          ]}
          onChange={(colorScheme) => patch({ colorScheme })}
        />
        <Toggle
          label="Reduce motion"
          detail="Turns off animations in XIRO's own interface."
          checked={settings.reduceMotion}
          onChange={(reduceMotion) => patch({ reduceMotion })}
        />
      </Group>
      <Group title="Window">
        <Toggle
          label="Window buttons on the left"
          detail="Round close, minimise and maximise buttons on the left side."
          checked={settings.windowButtonsLeft}
          onChange={(windowButtonsLeft) => patch({ windowButtonsLeft })}
        />
        <Toggle
          label="Show the bookmarks bar"
          detail="Ctrl+Shift+B"
          checked={settings.showBookmarksBar}
          onChange={(showBookmarksBar) => patch({ showBookmarksBar })}
        />
      </Group>
    </>
  );
}
