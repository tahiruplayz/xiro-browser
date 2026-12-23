import type { Settings } from "../../types";
import { Group, Select, type SectionProps } from "./controls";

export function Performance({ settings, patch }: SectionProps) {
  return (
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
}
