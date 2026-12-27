import { useEffect, useState } from "react";
import type { Settings } from "../../types";
import { Group, Row, Select, Toggle, type SectionProps } from "./controls";

type SearchStatus =
  | { kind: "checking" }
  | { kind: "online"; documents: number; hosts?: number }
  | { kind: "offline"; reason: string };


/** XIRO's own deployment, so the field can always be put back to something that works. */
const DEFAULT_CLOUD_ENDPOINT =
  "https://hcndeseeuflgnqpbzoor.supabase.co/functions/v1/xiro-search";

type CloudStatus =
  | { kind: "idle" }
  | { kind: "checking" }
  | { kind: "online"; results: number; tookMs: number; corrected: string | null }
  | { kind: "offline"; reason: string };

/**
 * XIRO Cloud Search: where searches are answered, the endpoint to use, and a
 * connection test that performs a real search rather than a ping — a key that is
 * rejected or a function that returns 500 both have to show up as failures here.
 */
function CloudSettings({ settings, patch }: Pick<SectionProps, "settings" | "patch">) {
  const [endpoint, setEndpoint] = useState(settings.xiroCloudUrl);
  const [status, setStatus] = useState<CloudStatus>({ kind: "idle" });
  const [lastOk, setLastOk] = useState<string | null>(null);

  useEffect(() => setEndpoint(settings.xiroCloudUrl), [settings.xiroCloudUrl]);

  const test = (address: string) => {
    const base = address.trim().replace(/\/+$/, "");
    if (!base) {
      setStatus({ kind: "offline", reason: "no endpoint configured" });
      return;
    }
    setStatus({ kind: "checking" });
    const started = performance.now();
    const controller = new AbortController();
    const timer = setTimeout(() => controller.abort(), 8000);
    fetch(`${base}?q=rust&web=0&per_page=1`, {
      cache: "no-store",
      headers: {
        apikey: settings.xiroCloudKey,
        authorization: `Bearer ${settings.xiroCloudKey}`,
      },
      signal: controller.signal,
    })
      .then(async (response) => {
        if (!response.ok) throw new Error(`HTTP ${response.status}`);
        const payload = (await response.json()) as {
          results?: unknown[];
          took_ms?: number;
          corrected?: string | null;
        };
        setStatus({
          kind: "online",
          results: (payload.results ?? []).length,
          tookMs: payload.took_ms ?? performance.now() - started,
          corrected: payload.corrected ?? null,
        });
        setLastOk(new Date().toLocaleTimeString());
      })
      .catch((error) =>
        setStatus({
          kind: "offline",
          reason: controller.signal.aborted ? "timed out after 8 s" : String(error.message ?? error),
        }),
      )
      .finally(() => clearTimeout(timer));
  };

  const detail =
    status.kind === "online"
      ? `Connected — a test search returned ${status.results} result${status.results === 1 ? "" : "s"} in ${Math.round(status.tookMs)} ms.`
      : status.kind === "offline"
        ? `Not reachable (${status.reason}).`
        : status.kind === "checking"
          ? "Testing the connection…"
          : settings.xiroBackend === "local"
            ? "Cloud search is not in use while the backend is set to Local."
            : "Not tested yet this session.";

  return (
    <>
      <Select<string>
        label="Answer searches with"
        detail="Local uses the index on this computer. Cloud sends the query to XIRO Cloud Search. Automatic tries the cloud first and falls back to the local index when it cannot be reached — the results page always says which one answered."
        value={settings.xiroBackend}
        options={[
          ["auto", "Automatic (cloud, then local)"],
          ["cloud", "XIRO Cloud Search only"],
          ["local", "Local index only"],
        ]}
        onChange={(value) => patch({ xiroBackend: value as Settings["xiroBackend"] })}
      />
      <Row block label="Cloud endpoint" detail={detail}>
        <input
          className="text-input"
          aria-label="Cloud endpoint"
          placeholder={DEFAULT_CLOUD_ENDPOINT}
          value={endpoint}
          spellCheck={false}
          onChange={(event) => setEndpoint(event.target.value)}
          onBlur={() => {
            const trimmed = endpoint.trim().replace(/\/+$/, "");
            if (trimmed && trimmed !== settings.xiroCloudUrl) patch({ xiroCloudUrl: trimmed });
            if (trimmed) test(trimmed);
          }}
        />
        <button type="button" className="text-button" onClick={() => test(endpoint)}>
          Test connection
        </button>
        <button
          type="button"
          className="text-button"
          disabled={settings.xiroCloudUrl === DEFAULT_CLOUD_ENDPOINT}
          onClick={() => {
            setEndpoint(DEFAULT_CLOUD_ENDPOINT);
            patch({ xiroCloudUrl: DEFAULT_CLOUD_ENDPOINT });
            test(DEFAULT_CLOUD_ENDPOINT);
          }}
        >
          Use XIRO's endpoint
        </button>
        {lastOk && <span className="hint">Last successful test: {lastOk}</span>}
      </Row>
      <Toggle
        label="Fall back to the local index"
        detail="When the cloud cannot be reached, the same search runs against the index on this computer instead of showing an error. Fallback results are labelled as local, never as cloud results."
        checked={settings.xiroCloudFallback}
        onChange={(xiroCloudFallback) => patch({ xiroCloudFallback })}
      />
      <Toggle
        label="Start the local search service too"
        detail="Only needed for the local index and for fallback. With cloud-only search you can leave this off to keep the browser light; turn it back on before relying on fallback."
        checked={settings.xiroSearchAutostart}
        onChange={(xiroSearchAutostart) => patch({ xiroSearchAutostart })}
      />
    </>
  );
}

/** Live status of the local XIRO Search service, checked over HTTP. */
function XiroSettings({ settings, patch }: Pick<SectionProps, "settings" | "patch">) {
  const [url, setUrl] = useState(settings.xiroSearchUrl);
  const [status, setStatus] = useState<SearchStatus>({ kind: "checking" });

  const check = (address: string) => {
    setStatus({ kind: "checking" });
    const base = address.trim().replace(/\/+$/, "");
    fetch(`${base}/api/stats`, { cache: "no-store" })
      .then((response) => (response.ok ? response.json() : Promise.reject(new Error(`HTTP ${response.status}`))))
      .then((data: { documents?: number; hosts?: number }) => {
        if (typeof data.documents !== "number" || data.documents === 0) {
          setStatus({ kind: "offline", reason: "the index is empty" });
        } else {
          setStatus({ kind: "online", documents: data.documents, hosts: data.hosts });
        }
      })
      .catch((error) => setStatus({ kind: "offline", reason: String(error.message ?? error) }));
  };

  useEffect(() => {
    setUrl(settings.xiroSearchUrl);
    check(settings.xiroSearchUrl);
    // Re-check when the stored address changes.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [settings.xiroSearchUrl]);

  const detail =
    status.kind === "checking"
      ? "Checking the service…"
      : status.kind === "online"
        ? `Online — ${status.documents.toLocaleString()} pages indexed${status.hosts ? ` from ${status.hosts} sites` : ""}.`
        : settings.xiroSearchAutostart
          ? `Not reachable (${status.reason}). XIRO starts the service itself — check the log if this stays offline.`
          : `Not reachable (${status.reason}). Starting it with the browser is switched off below.`;

  return (
    <>
    <Toggle
      label="Start XIRO Search with the browser"
      detail="Runs xiro-search.exe next to XIRO, restarts it if it stops, and closes it when XIRO exits. The index stays on this computer."
      checked={settings.xiroSearchAutostart}
      onChange={(xiroSearchAutostart) => patch({ xiroSearchAutostart })}
    />
    <Row block label="XIRO Search address" detail={detail}>
      <input
        className="text-input"
        aria-label="XIRO Search address"
        placeholder="http://127.0.0.1:8720"
        value={url}
        spellCheck={false}
        onChange={(e) => setUrl(e.target.value)}
      />
      <button
        className="button"
        disabled={!url.trim()}
        onClick={() => {
          patch({ xiroSearchUrl: url.trim() });
          check(url.trim());
        }}
      >
        Save and check
      </button>
      <button className="button" onClick={() => check(url.trim())}>
        Check again
      </button>
    </Row>
    </>
  );
}

export function Search({ settings, patch }: SectionProps) {
  const [engine, setEngine] = useState(settings.searchEngine);
  const [name, setName] = useState(settings.customSearchName);
  const [url, setUrl] = useState(settings.customSearchUrl);
  useEffect(() => setEngine(settings.searchEngine), [settings.searchEngine]);

  return (
    <>
    <Group title="XIRO Cloud Search">
      <CloudSettings settings={settings} patch={patch} />
    </Group>
    <Group title="Search engine">
      <Select<Settings["searchEngine"]>
        label="Used by the address bar"
        value={engine}
        options={[
          ["xiro", "XIRO Search (built in)"],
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
      {engine === "xiro" && <XiroSettings settings={settings} patch={patch} />}
      {engine === "xiro" && (
        <>
          <Toggle
            label="Search the web when XIRO has nothing"
            detail="XIRO Search reads an index on this computer. When it holds no page for a search, the same words are sent to the engine chosen below instead of showing an empty page."
            checked={settings.searchWebFallback}
            onChange={(searchWebFallback) => patch({ searchWebFallback })}
          />
          <Select<Settings["searchWebFallbackEngine"]>
            label="Web fallback engine"
            value={settings.searchWebFallbackEngine}
            disabled={!settings.searchWebFallback || engine !== "xiro"}
            options={[
              ["duckDuckGo", "DuckDuckGo"],
              ["google", "Google"],
              ["bing", "Bing"],
              ["brave", "Brave Search"],
              ["startpage", "Startpage"],
              ["ecosia", "Ecosia"],
            ]}
            onChange={(searchWebFallbackEngine) => patch({ searchWebFallbackEngine })}
          />
        </>
      )}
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
    </>
  );
}
