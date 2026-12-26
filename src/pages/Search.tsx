// XIRO Cloud Search results page (xiro://search?q=…).
//
// The fetch happens here, in the trusted chrome WebView, rather than in a remote
// HTML page: the cloud API returns JSON, and this page is what renders cards,
// attribution and the fallback banner. The key used is the *publishable* cloud
// key from Settings — the same key any client of the API would send. It cannot
// read the crawl tables and never reaches the service role.
//
// Failure policy, in order:
//   1. cloud answers            → show cloud results, labelled "XIRO Cloud".
//   2. cloud fails, fallback on → show local index results, labelled "Local
//                                 fallback — cloud unreachable". Never labelled
//                                 as cloud results.
//   3. both fail                → an error card with a retry, never a blank page.

import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { command } from "../api";
import type { Settings, Tab } from "../types";
import "./search.css";

const CLOUD_TIMEOUT_MS = 6000;
const LOCAL_TIMEOUT_MS = 4000;
const PER_PAGE = 10;

interface Hit {
  title: string;
  url: string;
  snippet: string;
  description?: string;
  host: string;
  kind?: string;
  published_at?: string | null;
  source?: string;
  relaxed?: boolean;
}

interface Answer {
  engine: "cloud" | "local";
  hits: Hit[];
  total: number;
  tookMs: number;
  corrected: string | null;
  degraded: boolean;
  note: string | null;
}

type State =
  | { kind: "loading" }
  | { kind: "done"; answer: Answer }
  | { kind: "failed"; reason: string };

async function timedFetch(url: string, init: RequestInit, ms: number): Promise<Response> {
  const controller = new AbortController();
  const timer = setTimeout(() => controller.abort(), ms);
  try {
    return await fetch(url, { ...init, signal: controller.signal });
  } finally {
    clearTimeout(timer);
  }
}

async function askCloud(
  settings: SearchSettings,
  query: string,
  page: number,
): Promise<Answer> {
  const params = new URLSearchParams({
    q: query,
    page: String(page),
    per_page: String(PER_PAGE),
    // The index answer alone: the page shows index and web results separately,
    // and a slow external provider must not delay the page.
    web: "0",
  });
  const response = await timedFetch(
    `${settings.xiroCloudUrl}?${params.toString()}`,
    {
      headers: {
        apikey: settings.xiroCloudKey,
        authorization: `Bearer ${settings.xiroCloudKey}`,
      },
    },
    CLOUD_TIMEOUT_MS,
  );
  if (!response.ok) throw new Error(`cloud HTTP ${response.status}`);
  const payload = await response.json();
  const hits: Hit[] = (payload.results ?? []).map((row: Hit) => ({ ...row }));
  return {
    engine: "cloud",
    hits,
    total: Number(payload.total ?? hits.length),
    tookMs: Number(payload.took_ms ?? 0),
    corrected: payload.corrected ?? null,
    degraded: (payload.results ?? []).some((row: Hit) => row.relaxed),
    note: hits.length === 0 ? "XIRO Cloud has no page for this search." : null,
  };
}

async function askLocal(
  settings: SearchSettings,
  query: string,
  page: number,
  reason: string | null,
): Promise<Answer> {
  const params = new URLSearchParams({
    q: query,
    page: String(page),
    per_page: String(PER_PAGE),
    web: "0",
  });
  const response = await timedFetch(
    `${settings.xiroSearchUrl.replace(/\/$/, "")}/api/search?${params.toString()}`,
    {},
    LOCAL_TIMEOUT_MS,
  );
  if (!response.ok) throw new Error(`local HTTP ${response.status}`);
  const payload = await response.json();
  const hits: Hit[] = (payload.results ?? []).map((row: Hit) => ({
    title: row.title,
    url: row.url,
    snippet: row.snippet ?? row.description ?? "",
    host: row.host,
    kind: row.kind,
    published_at: row.published_at ?? null,
    source: row.source,
  }));
  return {
    engine: "local",
    hits,
    total: Number(payload.total ?? hits.length),
    tookMs: Number(payload.elapsed_ms ?? 0),
    corrected: payload.corrected ?? null,
    degraded: Boolean(payload.relaxed),
    note: reason,
  };
}

/** Only the fields the page reads — the chrome holds UiSettings, which is a
 *  subset of Settings plus display-only values. */
type SearchSettings = Pick<Settings, "xiroBackend" | "xiroCloudUrl" | "xiroCloudKey" | "xiroCloudFallback" | "xiroSearchUrl">;

export function Search({ settings, tab }: { settings: SearchSettings; tab: Tab }) {
  const query = useMemo(() => new URLSearchParams(tab.url.split("?")[1] ?? "").get("q") ?? "", [tab.url]);
  const [page, setPage] = useState(1);
  const [state, setState] = useState<State>({ kind: "loading" });
  const [attempt, setAttempt] = useState(0);
  const alive = useRef(true);

  useEffect(() => {
    setPage(1);
  }, [query]);

  useEffect(() => {
    alive.current = true;
    return () => {
      alive.current = false;
    };
  }, []);

  const run = useCallback(async () => {
    if (!query.trim()) {
      setState({ kind: "done", answer: { engine: "cloud", hits: [], total: 0, tookMs: 0, corrected: null, degraded: false, note: "Type something to search." } });
      return;
    }
    setState({ kind: "loading" });
    const mode = settings.xiroBackend;
    let cloudError: string | null = null;

    if (mode !== "local") {
      try {
        const answer = await askCloud(settings, query, page);
        if (alive.current) setState({ kind: "done", answer });
        return;
      } catch (error) {
        cloudError = (error as Error).message;
      }
    }
    // Fallback: only when the user allowed it, and never labelled as cloud.
    if (settings.xiroCloudFallback || mode === "local") {
      try {
        const answer = await askLocal(
          settings,
          query,
          page,
          cloudError === null
            ? null
            : `Cloud search unavailable (${cloudError}) — showing results from the index on this computer.`,
        );
        if (alive.current) setState({ kind: "done", answer });
        return;
      } catch (error) {
        if (alive.current) {
          setState({
            kind: "failed",
            reason: cloudError
              ? `Cloud search failed (${cloudError}) and the local index is not answering either.`
              : `The local index is not answering (${(error as Error).message}).`,
          });
        }
        return;
      }
    }
    if (alive.current) {
      setState({ kind: "failed", reason: `Cloud search failed (${cloudError}). Fallback is switched off in Settings.` });
    }
  }, [query, page, settings, attempt]);

  useEffect(() => {
    void run();
  }, [run]);

  const open = (url: string) => {
    command({ type: "open", url, disposition: "current" }).catch((error) =>
      console.error("open failed", error),
    );
  };

  const answer = state.kind === "done" ? state.answer : null;
  const pages = answer ? Math.max(1, Math.ceil(answer.total / PER_PAGE)) : 1;

  return (
    <div className="search-page">
      <header className="search-head">
        <h1>{query || "Search"}</h1>
        <div className="search-meta">
          {state.kind === "loading" && <span className="search-badge loading">Searching…</span>}
          {answer && (
            <>
              <span className={`search-badge ${answer.engine}`}>
                {answer.engine === "cloud" ? "XIRO Cloud" : "Local index"}
              </span>
              <span className="search-stat">{answer.total} results</span>
              <span className="search-stat">{answer.tookMs.toFixed(0)} ms</span>
              {answer.corrected && (
                <span className="search-stat">
                  searched for <strong>{answer.corrected}</strong>
                </span>
              )}
              {answer.degraded && <span className="search-stat warn">relaxed match</span>}
            </>
          )}
        </div>
        {answer?.note && <p className="search-note">{answer.note}</p>}
      </header>

      {state.kind === "failed" && (
        <div className="search-error">
          <p>{state.reason}</p>
          <button type="button" onClick={() => setAttempt((n) => n + 1)}>
            Try again
          </button>
        </div>
      )}

      <ol className="search-results">
        {answer?.hits.map((hit, index) => (
          <li key={`${hit.url}-${index}`} className="search-result">
            <div className="search-result-top">
              <span className="search-host">{hit.host}</span>
              {hit.source === "registry" && <span className="search-tag">Official site</span>}
              {hit.source === "web" && <span className="search-tag web">Web</span>}
              {hit.published_at && (
                <span className="search-stat">{new Date(hit.published_at).toLocaleDateString()}</span>
              )}
            </div>
            <button type="button" className="search-title" onClick={() => open(hit.url)}>
              {hit.title || hit.url}
            </button>
            <p className="search-snippet">{hit.snippet}</p>
            <span className="search-url">{hit.url}</span>
          </li>
        ))}
      </ol>

      {answer && answer.hits.length === 0 && state.kind === "done" && !answer.note && (
        <p className="search-empty">Nothing matched. Try fewer words.</p>
      )}

      {answer && pages > 1 && (
        <nav className="search-pages">
          <button type="button" disabled={page <= 1} onClick={() => setPage((n) => Math.max(1, n - 1))}>
            Previous
          </button>
          <span>
            Page {page} of {pages}
          </span>
          <button type="button" disabled={page >= pages} onClick={() => setPage((n) => n + 1)}>
            Next
          </button>
        </nav>
      )}
    </div>
  );
}
