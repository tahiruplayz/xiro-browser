import { useEffect, useState } from "react";
import type { Settings } from "../../types";
import { Group, Row, Select, TextSetting, Toggle, type SectionProps } from "./controls";

export function General({ settings, patch }: SectionProps) {
  const [pages, setPages] = useState(settings.startupPages.join("\n"));
  useEffect(() => setPages(settings.startupPages.join("\n")), [settings.startupPages]);
  const list = pages
    .split("\n")
    .map((p) => p.trim())
    .filter(Boolean);

  return (
    <>
      <Group title="On start">
        <Select<Settings["startup"]>
          label="When XIRO starts"
          value={settings.startup}
          options={[
            ["restoreSession", "Restore the last session"],
            ["newTab", "Open a new tab"],
            ["pages", "Open specific pages"],
          ]}
          onChange={(startup) => patch({ startup })}
        />
        {settings.startup === "pages" && (
          <Row block label="Pages" detail="One address per line.">
            <textarea
              className="text-input"
              rows={4}
              value={pages}
              spellCheck={false}
              aria-label="Startup pages"
              onChange={(e) => setPages(e.target.value)}
            />
            <button
              className="button"
              disabled={list.join("\n") === settings.startupPages.join("\n")}
              onClick={() => patch({ startupPages: list })}
            >
              Save pages
            </button>
          </Row>
        )}
      </Group>
      <Group title="Home">
        <TextSetting
          label="Home page"
          value={settings.homepage}
          placeholder="New tab page"
          onSave={(homepage) => patch({ homepage })}
        />
        <Toggle
          label="Show the Home button"
          checked={settings.showHomeButton}
          onChange={(showHomeButton) => patch({ showHomeButton })}
        />
      </Group>
    </>
  );
}
