import { useEffect, useState } from "react";
import type { Settings } from "../../types";
import { Group, Row, Select, type SectionProps } from "./controls";

export function Search({ settings, patch }: SectionProps) {
  const [engine, setEngine] = useState(settings.searchEngine);
  const [name, setName] = useState(settings.customSearchName);
  const [url, setUrl] = useState(settings.customSearchUrl);
  useEffect(() => setEngine(settings.searchEngine), [settings.searchEngine]);

  return (
    <Group title="Search engine">
      <Select<Settings["searchEngine"]>
        label="Used by the address bar"
        value={engine}
        options={[
          ["brave", "Brave Search"],
          ["google", "Google"],
          ["bing", "Bing"],
          ["duckDuckGo", "DuckDuckGo"],
          ["startpage", "Startpage"],
          ["ecosia", "Ecosia"],
          ["custom", "Custom…"],
        ]}
        onChange={(searchEngine) => {
          setEngine(searchEngine);
          // A custom engine is applied once its address is given.
          if (searchEngine !== "custom") patch({ searchEngine });
        }}
      />
      {engine === "custom" && (
        <Row block label="Custom search engine" detail="Use %s where the search words go.">
          <input
            className="text-input"
            aria-label="Name"
            placeholder="Name"
            value={name}
            onChange={(e) => setName(e.target.value)}
          />
          <input
            className="text-input"
            aria-label="Search address"
            placeholder="https://example.com/search?q=%s"
            value={url}
            spellCheck={false}
            onChange={(e) => setUrl(e.target.value)}
          />
          <button
            className="button primary"
            disabled={!url.includes("%s")}
            onClick={() => patch({ searchEngine: "custom", customSearchName: name, customSearchUrl: url })}
          >
            Use this engine
          </button>
        </Row>
      )}
    </Group>
  );
}
