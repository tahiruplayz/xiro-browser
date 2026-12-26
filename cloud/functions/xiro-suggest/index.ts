// XIRO Cloud Search — suggestion endpoint.
//
// Cheap by design: one indexed query over the vocabulary, no ranking, no body.
// Suggestions come from previously searched phrases (search_metadata) and page
// titles, which is what the local build does too.

import { createClient } from "https://esm.sh/@supabase/supabase-js@2.45.4";

const CORS = {
  "access-control-allow-origin": "*",
  "access-control-allow-headers": "content-type, authorization, apikey",
  "access-control-allow-methods": "GET, POST, OPTIONS",
  "access-control-max-age": "86400",
};

Deno.serve(async (req) => {
  if (req.method === "OPTIONS") return new Response(null, { status: 204, headers: CORS });

  const url = new URL(req.url);
  const prefix = (url.searchParams.get("q") ?? "").replace(/\s+/g, " ").trim().slice(0, 80);
  const limit = Math.min(20, Math.max(1, Number.parseInt(url.searchParams.get("limit") ?? "8", 10) || 8));

  if (prefix.length < 2) {
    return new Response(JSON.stringify({ suggestions: [] }), {
      headers: { "content-type": "application/json", ...CORS },
    });
  }

  const supabase = createClient(
    Deno.env.get("SUPABASE_URL")!,
    Deno.env.get("SUPABASE_SERVICE_ROLE_KEY")!,
    { auth: { persistSession: false } },
  );
  const { data, error } = await supabase.rpc("xiro_suggest", { prefix, max_rows: limit });
  if (error) {
    return new Response(JSON.stringify({ suggestions: [], error: "suggest_failed" }), {
      status: 500,
      headers: { "content-type": "application/json", ...CORS },
    });
  }
  return new Response(
    JSON.stringify({ suggestions: (data ?? []).map((row: { suggestion: string }) => row.suggestion) }),
    {
      // Suggestions are cheap but identical for every user; let the CDN hold them.
      headers: { "content-type": "application/json", "cache-control": "public, max-age=60", ...CORS },
    },
  );
});
