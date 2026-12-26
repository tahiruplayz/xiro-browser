import type { Settings } from "../../types";
import { Group, Select, type SectionProps } from "./controls";

const MODE_DETAIL = {
  performance:
    "Animated wallpapers stop, background blur and non-essential transitions are off, and interface timers back off. The plainest, lightest interface XIRO can draw.",
  balanced:
    "Animations and blur on, wallpaper motion kept — the normal experience.",
  quality:
    "Everything the interface can do, including animated wallpapers and full blur. Costs the most GPU and memory.",
} as const;

export function Performance({ settings, patch }: SectionProps) {
  return (
    <>
    <Group title="Performance mode">
      <Select<Settings["performanceMode"]>
        label="How much XIRO spends on the interface"
        detail={MODE_DETAIL[settings.performanceMode]}
        value={settings.performanceMode}
        options={[
          ["performance", "Performance"],
          ["balanced", "Balanced"],
          ["quality", "Quality"],
        ]}
        onChange={(performanceMode) => patch({ performanceMode })}
      />
    </Group>
    <Group title="Memory saver">
      <Select<Settings["memorySaver"]>
        label="Sleeping background tabs"
        detail={
          settings.memorySaver === "maximum"
            ? "Tabs unused for 1 minute pause; after 15 minutes they free their memory and reload when opened."
            : settings.memorySaver === "balanced"
              ? "Tabs unused for 5 minutes pause; after 2 hours they free their memory and reload when opened."
              : "Background tabs keep running."
        }
        value={settings.memorySaver}
        options={[
          ["off", "Off"],
          ["balanced", "Balanced"],
          ["maximum", "Maximum"],
        ]}
        onChange={(memorySaver) => patch({ memorySaver })}
      />
    </Group>
  );
    </>
  );
}
