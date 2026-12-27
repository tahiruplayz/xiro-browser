// One result format for every source XIRO can search through.
//
// The browser can get answers from three places at once: XIRO's own index (cloud or
// the copy on this computer), an external web provider (SearXNG fronting Google,
// Brave, Bing, DuckDuckGo, … if one is reachable), and a YaCy peer network if one is
// configured. They disagree about everything — field names, ordering, what a
// "snippet" is — so the merge happens here, once, and nothing above this file needs
// to know which provider a card came from.
//
// Ranking is reciprocal-rank fusion (RRF), which is deliberately blind to *who*
// supplied a result: a document scores by the position it holds in each provider's
// own list, and agreement between providers adds evidence. There is no per-provider
// weight, so a result cannot win because it arrived from the "preferred" engine. The
// only other terms are small and content-based: how much of the query the title
// covers, whether there is a verified date, and a penalty for very deep URLs.
//
// Attribution is kept, but out of the way: `source` rides along so Settings can show
// which provider answered, while the results page never prints an engine name.

export type Source = "index" | "web" | "yacy";

export interface Result {
  url: string;
  title: string;
  snippet: string;
  host: string;
  /** Which surface found it. Shown only in diagnostics, never on the card. */
  source: Source;
  /** Upstream engine, when the provider says (kept for diagnostics only). */
  engine?: string;
  published?: string | null;
  /** Position in the provider's own list, 1-based. */
  rank: number;
  /** The provider described this page with the query's words missing (relaxation). */
  relaxed?: boolean;
}

export interface Merged extends Result {
  score: number;
  /** How many providers returned this URL — evidence, not a brand bonus. */
  seen: number;
  /** Ordering key after merging; the page only ever shows the merged list. */
}

/** Query words that are worth matching in a title; very short words are noise. */
function terms(query: string): string[] {
  return query
    .toLowerCase()
    .split(/\s+/)
    .filter((word) => word.length > 2);
}

/**
 * A URL reduced to what identifies the page: host without `www.`, path without a
 * trailing slash, no tracking parameters, no fragment. Two providers describing the
 * same page differently (`http`/`https`, `?utm_source=…`, `#top`) collapse to one
 * key, which is what removes duplicates from a merged list.
 */
export function canonical(url: string): string {
  let parsed: URL;
  try {
    parsed = new URL(url);
  } catch {
    return url.trim().toLowerCase();
  }
  const host = parsed.hostname.replace(/^www\./, "").toLowerCase();
  let path = parsed.pathname.replace(/\/+$/, "");
  if (path === "") path = "/";
  // Only keep query parameters that identify content; drop the tracking kinds.
  const keep = [...parsed.searchParams.entries()].filter(
    ([key]) => !/^(utm_|fbclid|gclid|ref|ref_src|source|mc_|_ga|igshid)/i.test(key),
  );
  const query = keep.length ? `?${new URLSearchParams(keep).toString()}` : "";
  return `${host}${path}${query}`;
}

export function hostOf(url: string): string {
  try {
    return new URL(url).hostname.replace(/^www\./, "");
  } catch {
    return url;
  }
}

/** How much of the query the title covers, 0…1. */
function titleCoverage(title: string, words: string[]): number {
  if (words.length === 0) return 0;
  const haystack = title.toLowerCase();
  const hits = words.filter((word) => haystack.includes(word)).length;
  return hits / words.length;
}

function freshness(published: string | null | undefined): number {
  if (!published) return 0;
  const then = Date.parse(published);
  if (Number.isNaN(then)) return 0;
  const days = (Date.now() - then) / 86_400_000;
  if (days < 0 || days > 3650) return 0;
  // One year old scores ~0.27, a week old ~0.98: a nudge, never a decider.
  return Math.exp(-days / 365);
}

const RRF_K = 60;

/**
 * Merge provider result lists into one ranked list.
 *
 * `lists` is keyed by source so that the same URL returned twice by the *same*
 * provider is only counted once for RRF (a provider repeating a page says nothing
 * about relevance), while a second provider finding it does add evidence.
 */
export function merge(query: string, lists: Partial<Record<Source, Result[]>>): Merged[] {
  const words = terms(query);
  const byKey = new Map<string, Merged>();

  for (const [source, results] of Object.entries(lists) as [Source, Result[]][]) {
    if (!results?.length) continue;
    const perSourceSeen = new Set<string>();
    results.forEach((item, index) => {
      if (!item.url) return;
      const key = canonical(item.url);
      if (perSourceSeen.has(key)) return;
      perSourceSeen.add(key);
      const rank = item.rank || index + 1;
      const contribution = 1 / (RRF_K + rank);
      const existing = byKey.get(key);
      if (existing) {
        existing.score += contribution;
        existing.seen += 1;
        // Prefer the longer snippet: providers truncate differently, and the
        // longest is the most informative for the card.
        if ((item.snippet?.length ?? 0) > (existing.snippet?.length ?? 0)) {
          existing.snippet = item.snippet;
        }
        if (!existing.published && item.published) existing.published = item.published;
        if (existing.source === "web" && source === "index") existing.source = "index";
        return;
      }
      byKey.set(key, {
        ...item,
        rank,
        source,
        host: item.host || hostOf(item.url),
        score: contribution,
        seen: 1,
      });
    });
  }

  const merged = [...byKey.values()];
  for (const item of merged) {
    // Content terms, not provider terms. Title coverage is the strongest signal a
    // merged list has: RRF knows where a result sat, not what it says.
    item.score += 0.30 * titleCoverage(item.title, words);
    item.score += 0.05 * freshness(item.published);
    // A page at the very root of a host is usually a hub, not an answer.
    let depth = 0;
    try {
      depth = new URL(item.url).pathname.split("/").filter(Boolean).length;
    } catch {
      /* a malformed URL keeps depth 0 */
    }
    if (depth === 0) item.score -= 0.01;
  }

  merged.sort((a, b) => b.score - a.score || (a.title < b.title ? -1 : a.title > b.title ? 1 : 0));

  // Host diversity: never more than two results from one host while other hosts
  // still have something to show. The overflow is not dropped, it is deferred to
  // the tail, so a page that is genuinely the only answer is still reachable.
  const perHost = new Map<string, number>();
  const head: Merged[] = [];
  const tail: Merged[] = [];
  for (const item of merged) {
    const count = perHost.get(item.host) ?? 0;
    perHost.set(item.host, count + 1);
    (count < 2 ? head : tail).push(item);
  }
  return [...head, ...tail];
}

/** Split a merged list into pages; the caller keeps its own page number. */
export function pageOf(all: Merged[], page: number, perPage: number): Merged[] {
  const start = Math.max(0, (page - 1) * perPage);
  return all.slice(start, start + perPage);
}
