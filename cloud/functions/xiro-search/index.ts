// XIRO Cloud Search — the public search endpoint.
//
// Deno / Supabase Edge Function. It does four things and nothing else:
//
//   1. Validate the request so a bad query costs microseconds, not a scan.
//   2. Run one RPC (`xiro_search_next`) that returns at most `per_page` compact
//      rows: registry card, corrected query, bm25 ranking, freshness.
//      The document body never leaves Postgres.
//   3. Optionally merge external web results from the XIRO gateway, labelled
//      separately, so a cloud answer looks the same as the desktop one.
//   4. Record the query in `search_metadata` (fire and forget) and report
//      provider health so the client can explain a degraded answer.
//
// No npm/deno dependencies on purpose: one fewer thing to break at boot, and the
// function answers faster cold. PostgREST is called over plain fetch.
//
// Secrets: SUPABASE_URL / SUPABASE_SERVICE_ROLE_KEY are injected by the platform.
// XIRO_GATEWAY_URL and XIRO_GATEWAY_TOKEN are optional project secrets. Nothing
// secret is ever returned to the client, and the service key never leaves Deno.

const MAX_QUERY = 200;
const MAX_PER_PAGE = 25;
const MAX_PAGE = 50;
const WEB_BUDGET_MS = 900;

const CORS: Record<string, string> = {
  "access-control-allow-origin": "*",
  "access-control-allow-headers": "content-type, authorization, apikey",
  "access-control-allow-methods": "GET, POST, OPTIONS",
  "access-control-max-age": "86400",
};

// Best-effort per-instance limiter. Edge instances are recycled and there can be
// several, so this is a speed bump, not a quota; the real protection is that a
// search is one indexed query returning a bounded payload.
const buckets = new Map<string, { tokens: number; updated: number }>();
const RATE_PER_MINUTE = 60;
const RATE_BURST = 20;

function rateLimited(key: string): boolean {
  const now = Date.now();
  const bucket = buckets.get(key) ?? { tokens: RATE_BURST, updated: now };
  const refill = ((now - bucket.updated) / 60000) * RATE_PER_MINUTE;
  bucket.tokens = Math.min(RATE_BURST, bucket.tokens + refill);
  bucket.updated = now;
  if (bucket.tokens < 1) {
    buckets.set(key, bucket);
    return true;
  }
  bucket.tokens -= 1;
  buckets.set(key, bucket);
  if (buckets.size > 5000) {
    for (const [k, b] of buckets) {
      if (now - b.updated > 600000) buckets.delete(k);
    }
  }
  return false;
}

function json(body: unknown, status = 200, extra: Record<string, string> = {}) {
  return new Response(JSON.stringify(body), {
    status,
    headers: {
      "content-type": "application/json; charset=utf-8",
      "cache-control": "public, max-age=15, stale-while-revalidate=30",
      ...CORS,
      ...extra,
    },
  });
}

function clampInt(raw: string | null, fallback: number, min: number, max: number) {
  const value = Number.parseInt(raw ?? "", 10);
  if (Number.isNaN(value)) return fallback;
  return Math.min(max, Math.max(min, value));
}

function normaliseQuery(raw: string | null): string {
  return (raw ?? "")
    .replace(/[\u0000-\u001f\u007f]/g, " ")
    .replace(/\s+/g, " ")
    .trim()
    .slice(0, MAX_QUERY);
}

function restBase(): { url: string; key: string } {
  const url = Deno.env.get("SUPABASE_URL") ?? "";
  const key = Deno.env.get("SUPABASE_SERVICE_ROLE_KEY") ?? "";
  return { url, key };
}

/** One PostgREST RPC call, service role, server-side only. */
async function rpc(name: string, args: Record<string, unknown>): Promise<unknown> {
  const { url, key } = restBase();
  const response = await fetch(`${url}/rest/v1/rpc/${name}`, {
    method: "POST",
    headers: {
      "content-type": "application/json",
      apikey: key,
      authorization: `Bearer ${key}`,
    },
    body: JSON.stringify(args),
  });
  if (!response.ok) {
    const text = await response.text();
    throw new Error(`rpc ${name} -> ${response.status}: ${text.slice(0, 200)}`);
  }
  return response.json();
}

/** Read the provider row without the service key leaving the server. */
async function providerStatus(): Promise<Record<string, unknown> | null> {
  const { url, key } = restBase();
  try {
    const response = await fetch(
      `${url}/rest/v1/xiro_provider_status?select=name,state,retry_in_ms,total_ok,total_failed,last_error&limit=1`,
      { headers: { apikey: key, authorization: `Bearer ${key}` } },
    );
    if (!response.ok) return null;
    const rows = await response.json();
    return Array.isArray(rows) && rows.length > 0 ? rows[0] : null;
  } catch (_error) {
    return null;
  }
}

interface WebResult {
  url: string;
  title: string;
  snippet: string;
  engine: string;
}

async function fetchWeb(query: string, limit: number) {
  const base = Deno.env.get("XIRO_GATEWAY_URL");
  const token = Deno.env.get("XIRO_GATEWAY_TOKEN") ?? "";
  if (!base) {
    return { results: [] as WebResult[], state: "not_configured", took_ms: 0, engines: [] as string[] };
  }
  const began = performance.now();
  const controller = new AbortController();
  const timer = setTimeout(() => controller.abort(), WEB_BUDGET_MS);
  try {
    const response = await fetch(
      `${base.replace(/\/$/, "")}/api/web?q=${encodeURIComponent(query)}&limit=${limit}`,
      { headers: token ? { authorization: `Bearer ${token}` } : {}, signal: controller.signal },
    );
    if (!response.ok) {
      return {
        results: [] as WebResult[],
        state: `failed_${response.status}`,
        took_ms: performance.now() - began,
        engines: [] as string[],
      };
    }
    const payload = await response.json();
    return {
      results: (payload.results ?? []) as WebResult[],
      state: (payload.state ?? "ok") as string,
      took_ms: (payload.took_ms ?? performance.now() - began) as number,
      engines: (payload.engines ?? []) as string[],
    };
  } catch (_error) {
    // A provider that does not answer costs the reader nothing: the index answer
    // is already computed and is returned regardless.
    return {
      results: [] as WebResult[],
      state: controller.signal.aborted ? "timeout" : "failed",
      took_ms: performance.now() - began,
      engines: [] as string[],
    };
  } finally {
    clearTimeout(timer);
  }
}

// ---------------------------------------------------------------- response cache
//
// A search is a pure function of (query, page, per_page, kind, wantWeb): no user
// identity enters the answer, so identical requests may share a response. The cache
// is per isolate and small — a cold isolate simply misses. What is never cached:
// failures, rate-limited calls, empty answers (a corpus gap a recrawl may fill) and
// degraded answers (a provider outage must not be frozen in).
const CACHE_TTL_MS = 60_000;
const CACHE_MAX = 200;
const cache = new Map<string, { at: number; body: string }>();

function cacheKey(query: string, page: number, perPage: number, kind: string | null, web: boolean): string {
  return `${query}\u0000${page}\u0000${perPage}\u0000${kind ?? ""}\u0000${web ? 1 : 0}`;
}

function cacheGet(key: string): string | null {
  const hit = cache.get(key);
  if (!hit) return null;
  if (Date.now() - hit.at > CACHE_TTL_MS) {
    cache.delete(key);
    return null;
  }
  cache.delete(key); // refresh recency
  cache.set(key, hit);
  return hit.body;
}

function cachePut(key: string, body: string): void {
  if (cache.size >= CACHE_MAX) {
    const oldest = cache.keys().next();
    if (!oldest.done) cache.delete(oldest.value);
  }
  cache.set(key, { at: Date.now(), body });
}

Deno.serve(async (req) => {
  if (req.method === "OPTIONS") {
    return new Response(null, { status: 204, headers: CORS });
  }

  const url = new URL(req.url);
  const clientKey = req.headers.get("x-forwarded-for")?.split(",")[0]?.trim() ?? "unknown";
  if (rateLimited(clientKey)) {
    return json({ error: "rate_limited", retry_after_s: 10 }, 429, { "retry-after": "10" });
  }

  const query = normaliseQuery(url.searchParams.get("q"));
  if (query.length === 0) {
    return json({ error: "missing_query", detail: "pass ?q=your+search" }, 400);
  }

  const page = clampInt(url.searchParams.get("page"), 1, 1, MAX_PAGE);
  const perPage = clampInt(url.searchParams.get("per_page"), 10, 1, MAX_PER_PAGE);
  const kind = url.searchParams.get("kind");
  const wantWeb = url.searchParams.get("web") !== "0";

  const began = performance.now();
  const key = cacheKey(query, page, perPage, kind, wantWeb);
  const cached = cacheGet(key);
  if (cached !== null) {
    return new Response(cached, {
      status: 200,
      headers: { ...CORS, "content-type": "application/json", "x-xiro-cache": "hit" },
    });
  }
  let rows: Array<Record<string, unknown>> = [];
  let provider: Record<string, unknown> | null = null;
  try {
    const [found, status] = await Promise.all([
      rpc("xiro_search_next", {
        q_raw: query,
        page_no: page,
        per_page: perPage,
        kind_filter: kind,
      }),
      providerStatus(),
    ]);
    rows = (found ?? []) as Array<Record<string, unknown>>;
    provider = status;
  } catch (error) {
    console.error("search failed", (error as Error).message);
    return json({ error: "search_failed" }, 500);
  }

  const total = rows.length > 0 ? Number(rows[0].total) : 0;
  const indexMs = performance.now() - began;

  const web = wantWeb && page === 1
    ? await fetchWeb(query, 8)
    : { results: [] as WebResult[], state: "not_requested", took_ms: 0, engines: [] as string[] };

  // Fire and forget: analytics must never delay or fail a search.
  const record = rpc("xiro_record_search", {
    q_text: query,
    latency_ms: Math.round(indexMs * 100) / 100,
    zero_results: total === 0 && web.results.length === 0,
    provider_used: web.results.length > 0,
  }).catch((error: Error) => console.warn("record failed", error.message));
  // Keep the runtime from cancelling the request; the response does not wait on it.
  if (typeof (globalThis as { EdgeRuntime?: { waitUntil?: (p: Promise<unknown>) => void } })
        .EdgeRuntime?.waitUntil === "function") {
    (globalThis as unknown as { EdgeRuntime: { waitUntil: (p: Promise<unknown>) => void } })
      .EdgeRuntime.waitUntil(record);
  }

  // Did-you-mean: the database returns the query it actually searched when it
  // corrected a misspelt word, and null when the query was used as typed.
  const corrected = (rows[0]?.corrected as string | null | undefined) ?? null;

  const payload = {
    query,
    corrected,
    page,
    per_page: perPage,
    pages: Math.max(1, Math.ceil(total / perPage)),
    total,
    took_ms: Math.round((performance.now() - began) * 100) / 100,
    index_took_ms: Math.round(indexMs * 100) / 100,
    // Compact payload only: url, title, snippet, host, kind, date, score.
    // `source` comes from the database: "xiro-index" for a crawled page,
    // "registry" for the official-site card, which is not indexed content.
    results: rows.map((row) => ({
      title: row.title,
      url: row.url,
      snippet: row.snippet,
      host: row.host,
      kind: row.kind,
      published_at: row.published_at,
      score: row.score,
      source: row.source ?? "xiro-index",
      relaxed: row.relaxed ?? false,
    })),
    web: {
      state: web.state,
      took_ms: Math.round(web.took_ms * 100) / 100,
      engines: web.engines,
      results: web.results.map((item) => ({ ...item, source: "web" })),
    },
    provider,
  };

  // Share only a clean answer: something to show, and nothing degraded.
  if (total > 0 && !web.degraded) {
    const body = JSON.stringify(payload);
    cachePut(key, body);
    return new Response(body, {
      status: 200,
      headers: { ...CORS, "content-type": "application/json", "x-xiro-cache": "miss" },
    });
  }
  return new Response(JSON.stringify(payload), {
    status: 200,
    headers: { ...CORS, "content-type": "application/json", "x-xiro-cache": "store-skip" },
  });
});
