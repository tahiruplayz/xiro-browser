// XIRO search results — one interface over XIRO's index and any external provider.
//
// Three things can answer a query: the cloud index, the index on this computer (also
// the fallback), and an external web provider. They are fetched in parallel with
// independent deadlines, merged by `search/aggregate.ts`, and rendered as XIRO cards.
// A provider that fails costs only its own results — the page never goes blank and
// never shows an error unless *every* source failed.
//
// Nothing on this page names a provider. The chips describe the *site* (its host) and
// whether the card came from the index or the open web; engine names, latencies and
// failure reasons live behind the "Sources" disclosure at the bottom, because that is
// diagnostic information, not part of the answer.

import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { command } from "../api";
import { merge, pageOf, type Merged, type Result, type Source } from "../search/aggregate";
import type { Settings, Tab } from "../types";
import "./search.css";

const PER_PAGE = 10;
const INDEX_TIMEOUT_MS = 7000;
const WEB_TIMEOUT_MS = 5000;
const WEB_FETCH = 25;
const BREAKER_KEY = "xiro.search.breaker";

type SearchSettings = Pick<
  Settings,
  "xiroBackend" | "xiroCloudUrl" | "xiroCloudKey" | "xiroCloudFallback" | "xiroSearchUrl"
>;

interface SourceReport {
  source: Source;
  ok: boolean;
  ms: number;
  count: number;
  detail?: string;
}

/** Consecutive failures per source; after two, that source is skipped for a while. */
function readBreaker(): Record<string, { fails: number; until: number }> {
  try {
    return JSON.parse(localStorage.getItem(BREAKER_KEY) ?? "{}");
  } catch {
    return {};
  }
}

function trip(source: Source, failed: boolean) {
  const state = readBreaker();
  const now = Date.now();
  const entry = state[source] ?? { fails: 0, until: 0 };
  if (failed) {
    entry.fails += 1;
    // Two failures in a row: stop asking for two minutes. One success clears it.
    if (entry.fails >= 2) entry.until = now + 120_000;
  } else {
    entry.fails = 0;
    entry.until = 0;
  }
  state[source] = entry;
  try {
    localStorage.setItem(BREAKER_KEY, JSON.stringify(state));
  } catch {
    /* storage full or disabled: the breaker is an optimisation, not a requirement */
  }
}

function open(source: Source): boolean {
  return (readBreaker()[source]?.until ?? 0) < Date.now();
}

async function timedFetch(url: string, init: RequestInit, ms: number): Promise<Response> {
  const controller = new AbortController();
  const timer = setTimeout(() => controller.abort(), ms);
  try {
    return await fetch(url, { ...init, signal: controller.signal });
  } finally {
    clearTimeout(timer);
  }
}

interface Ask {
  results: Result[];
  corrected: string | null;
  total: number;
  report: SourceReport;
}

/** XIRO's own index, from the cloud or from this computer. */
async function askIndex(
  settings: SearchSettings,
  query: string,
  source: "index",
  timeout: number,
): Promise<Ask> {
  const began = performance.now();
  const mode = settings.xiroBackend;
  const base = settings.xiroSearchUrl.replace(/\/$/, "");

  const fromLocal = async (reason: string | null): Promise<Ask> => {
    const params = new URLSearchParams({ q: query, page: "1", per_page: String(PER_PAGE * 3), web: "0" });
    const response = await timedFetch(`${base}/api/search?${params}`, {}, timeout);
    if (!response.ok) throw new Error(reason ?? `local HTTP ${response.status}`);
    const payload = await response.json();
    const results: Result[] = (payload.results ?? []).map((row: Record<string, unknown>, index: number) => ({
      url: String(row.url ?? ""),
      title: String(row.title ?? ""),
      snippet: String(row.snippet ?? row.description ?? ""),
      host: String(row.host ?? ""),
      source: "index" as Source,
      published: (row.published_at as string | null) ?? null,
      rank: index + 1,
      relaxed: Boolean(row.relaxed),
    }));
    return {
      results,
      corrected: payload.corrected ?? null,
      total: Number(payload.total ?? results.length),
      report: {
        source,
        ok: true,
        ms: Math.round(performance.now() - began),
        count: results.length,
        detail: reason ? `${reason} — answered locally` : "answered by the local index",
      },
    };
  };

  if (mode === "local") return fromLocal(null);

  try {
    const params = new URLSearchParams({
      q: query,
      page: "1",
      per_page: String(PER_PAGE * 3),
      web: "0",
    });
    const response = await timedFetch(
      `${settings.xiroCloudUrl}?${params}`,
      { headers: { apikey: settings.xiroCloudKey, authorization: `Bearer ${settings.xiroCloudKey}` } },
      timeout,
    );
    if (!response.ok) throw new Error(`cloud HTTP ${response.status}`);
    const payload = await response.json();
    const results: Result[] = (payload.results ?? []).map((row: Record<string, unknown>, index: number) => ({
      url: String(row.url ?? ""),
      title: String(row.title ?? ""),
      snippet: String(row.snippet ?? ""),
      host: String(row.host ?? ""),
      source: "index" as Source,
      published: (row.published_at as string | null) ?? null,
      rank: index + 1,
      relaxed: Boolean(row.relaxed),
    }));
    return {
      results,
      corrected: payload.corrected ?? null,
      total: Number(payload.total ?? results.length),
      report: {
        source,
        ok: true,
        ms: Math.round(performance.now() - began),
        count: results.length,
        detail: "answered by XIRO Cloud",
      },
    };
  } catch (error) {
    if (!settings.xiroCloudFallback) throw error;
    return fromLocal(`cloud unavailable (${(error as Error).message})`);
  }
}

/** Open-web results from whichever provider the local service has configured. */
async function askWeb(settings: SearchSettings, query: string): Promise<Ask> {
  const began = performance.now();
  const base = settings.xiroSearchUrl.replace(/\/$/, "");
  const params = new URLSearchParams({ q: query, limit: String(WEB_FETCH) });
  const response = await timedFetch(`${base}/api/web?${params}`, {}, WEB_TIMEOUT_MS);
  if (!response.ok) throw new Error(`provider HTTP ${response.status}`);
  const payload = await response.json();
  const results: Result[] = (payload.results ?? []).map((row: Record<string, unknown>, index: number) => ({
    url: String(row.url ?? ""),
    title: String(row.title ?? ""),
    snippet: String(row.snippet ?? ""),
    host: "",
    source: "web" as Source,
    engine: typeof row.engine === "string" ? row.engine : undefined,
    rank: index + 1,
  }));
  const engines = [...new Set(results.map((item) => item.engine).filter(Boolean))] as string[];
  return {
    results,
    corrected: null,
    total: results.length,
    report: {
      source: "web",
      ok: results.length > 0,
      ms: Math.round(performance.now() - began),
      count: results.length,
      detail:
        results.length === 0
          ? String(payload.state ?? "no web results")
          : `${results.length} results from ${engines.length || 1} upstream engine(s)`,
    },
  };
}

export function Search({ settings, tab }: { settings: SearchSettings; tab: Tab }) {
  const query = useMemo(
    () => new URLSearchParams(tab.url.split("?")[1] ?? "").get("q") ?? "",
    [tab.url],
  );
  const [page, setPage] = useState(1);
  const [merged, setMerged] = useState<Merged[]>([]);
  const [reports, setReports] = useState<SourceReport[]>([]);
  const [corrected, setCorrected] = useState<string | null>(null);
  const [phase, setPhase] = useState<"loading" | "done" | "failed">("loading");
  const [reason, setReason] = useState("");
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
    const text = query.trim();
    if (!text) {
      setMerged([]);
      setReports([]);
      setPhase("done");
      return;
    }
    setPhase("loading");
    const useWeb = open("web");
    const useIndex = open("index");

    const settled = await Promise.allSettled([
      useIndex
        ? askIndex(settings, text, "index", INDEX_TIMEOUT_MS)
        : Promise.reject(new Error("skipped: too many recent failures")),
      useWeb
        ? askWeb(settings, text)
        : Promise.reject(new Error("skipped: too many recent failures")),
    ]);

    const lists: { index?: Result[]; web?: Result[] } = {};
    const nextReports: SourceReport[] = [];
    let anyOk = false;

    settled.forEach((outcome, position) => {
      const source: Source = position === 0 ? "index" : "web";
      if (outcome.status === "fulfilled") {
        anyOk = true;
        trip(source, false);
        lists[source] = outcome.value.results;
        if (outcome.value.corrected) setCorrected(outcome.value.corrected);
        nextReports.push(outcome.value.report);
      } else {
        trip(source, true);
        nextReports.push({
          source,
          ok: false,
          ms: 0,
          count: 0,
          detail: String((outcome.reason as Error)?.message ?? outcome.reason),
        });
      }
    });

    if (!alive.current) return;
    setReports(nextReports);
    if (!anyOk) {
      setPhase("failed");
      setReason(
        "Neither XIRO's index nor the web provider answered. The query is unchanged — try again in a moment.",
      );
      return;
    }
    setMerged(merge(text, lists));
    setPhase("done");
  }, [query, settings, attempt]);

  useEffect(() => {
    void run();
  }, [run]);

  const go = (url: string) => {
    command({ type: "open", url, disposition: "current" }).catch((error) =>
      console.error("open failed", error),
    );
  };

  const visible = pageOf(merged, page, PER_PAGE);
  const pages = Math.max(1, Math.ceil(merged.length / PER_PAGE));
  const bySource = (source: Source) => merged.filter((item) => item.source === source).length;

  return (
    <div className="search-page">
      <header className="search-head">
        <h1>{query || "Search"}</h1>
        <div className="search-meta">
          {phase === "loading" && <span className="search-badge loading">Searching…</span>}
          {phase === "done" && merged.length > 0 && (
            <>
              <span className="search-stat">{merged.length} results</span>
              {bySource("web") > 0 && (
                <span className="search-stat">{bySource("web")} from the open web</span>
              )}
              {corrected && (
                <span className="search-stat">
                  searched for <strong>{corrected}</strong>
                </span>
              )}
            </>
          )}
        </div>
      </header>

      {phase === "failed" && (
        <div className="search-error">
          <p>{reason}</p>
          <button type="button" onClick={() => setAttempt((n) => n + 1)}>
            Try again
          </button>
        </div>
      )}

      <ol className="search-results">
        {visible.map((hit, index) => (
          <li key={`${hit.url}-${index}`} className="search-result">
            <div className="search-result-top">
              <img
                className="search-favicon"
                alt=""
                src={`https://icons.duckduckgo.com/ip3/${hit.host}.ico`}
                onError={(event) => {
                  // No favicon is fine; the card must not shift when it is missing.
                  (event.currentTarget as HTMLImageElement).style.visibility = "hidden";
                }}
              />
              <span className="search-host">{hit.host}</span>
              {hit.source === "web" && <span className="search-tag">Web</span>}
              {hit.published && (
                <span className="search-stat">{new Date(hit.published).toLocaleDateString()}</span>
              )}
            </div>
            <button type="button" className="search-title" onClick={() => go(hit.url)}>
              {hit.title || hit.url}
            </button>
            {hit.snippet && <p className="search-snippet">{hit.snippet}</p>}
            <span className="search-url">{hit.url}</span>
          </li>
        ))}
      </ol>

      {phase === "done" && merged.length === 0 && (
        <p className="search-empty">
          Nothing matched. Try fewer words, or a different spelling — XIRO will correct obvious typos
          itself.
        </p>
      )}

      {pages > 1 && (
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

      {/* Diagnostics, folded away: which sources answered and how long they took.
          Provider names live here and nowhere else in the interface. */}
      {reports.length > 0 && (
        <details className="search-sources">
          <summary>Sources</summary>
          <ul>
            {reports.map((report) => (
              <li key={report.source}>
                <strong>{report.source === "index" ? "XIRO index" : report.source === "web" ? "Web provider" : "YaCy"}</strong>
                {" — "}
                {report.ok ? `${report.count} results in ${report.ms} ms` : `unavailable (${report.detail})`}
                {report.ok && report.detail ? ` · ${report.detail}` : ""}
              </li>
            ))}
          </ul>
        </details>
      )}
    </div>
  );
}
