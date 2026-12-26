-- Ablation: everything the candidate does, but ranking with ts_rank_cd instead of
-- bm25. Same registry, same correction, same relaxation, same card tail — one
-- substitution — so the benchmark can attribute the difference to the base score.

CREATE OR REPLACE FUNCTION public.xiro_search_next_cd(q_raw text, page_no integer DEFAULT 1, per_page integer DEFAULT 10, kind_filter text DEFAULT NULL::text)
 RETURNS TABLE(url text, title text, snippet text, host text, kind text, published_at timestamp with time zone, word_count integer, score real, total bigint, relaxed boolean, source text, corrected text)
 LANGUAGE plpgsql
 STABLE SECURITY DEFINER
 SET search_path TO 'public', 'pg_temp'
AS $function$
declare
    v_per_page integer := greatest(1, least(coalesce(per_page, 10), 50));
    v_page     integer := greatest(1, least(coalesce(page_no, 1), 50));
    v_nav      record;
    v_rows     bigint := 0;
    v_query    text;
    v_fixed    text;
    v_changed  boolean;
begin
    if coalesce(nullif(btrim(q_raw), ''), '') = '' then
        return;
    end if;

    select * into v_nav from xiro_navigational_v2(q_raw);

    if v_page = 1 and v_nav.url is not null then
        return query
            select v_nav.url, v_nav.title, v_nav.blurb, v_nav.host,
                   'site'::text, null::timestamptz, 0, 1000.0::real,
                   1::bigint, false, 'registry'::text, null::text;

        if v_per_page > 1 then
            return query
                select p.url, p.title, p.snippet, p.host_out, p.kind, p.published_at,
                       p.word_count, p.score, 1::bigint, false, 'xiro-index'::text, null::text
                from xiro_site_pages(v_nav.host, q_raw, v_per_page - 1) p;
        end if;
        return;
    end if;

    -- Index first, correction second. The local engine corrects before it
    -- searches, which costs every query an edit-distance pass even when the query
    -- is fine. Here the strict search runs on the query as typed; correction and
    -- relaxation are only paid for when that answer is thin — which is exactly
    -- when a misspelling could be the reason, and the sequence the benchmark
    -- exercises.
    return query
        select r.url, r.title, r.snippet, r.host, r.kind, r.published_at,
               r.word_count, r.score, r.total, r.relaxed, 'xiro-index'::text,
               null::text
        from xiro_rank_freshness(q_raw, v_page, v_per_page, kind_filter, true) r;
    get diagnostics v_rows = row_count;
    if v_rows >= v_per_page then
        return;
    end if;

    -- Thin or empty: is a word misspelt? Addresses are exempt — "crates.io" is
    -- two tokens to a tokeniser, and correcting them turned a working
    -- navigational lookup into a search for "crates io".
    if position('.' in q_raw) > 0 or position('/' in q_raw) > 0 or position(':' in q_raw) > 0 then
        v_fixed := null;
        v_changed := false;
    else
        select c.corrected, c.changed into v_fixed, v_changed from xiro_correct(q_raw) c;
    end if;
    v_query := case when coalesce(v_changed, false) then v_fixed else q_raw end;

    if coalesce(v_changed, false) then
        return query
            select r.url, r.title, r.snippet, r.host, r.kind, r.published_at,
                   r.word_count, r.score, r.total, r.relaxed, 'xiro-index'::text, v_fixed
            from xiro_rank_freshness(v_query, v_page, v_per_page, kind_filter, true) r;
        get diagnostics v_rows = row_count;
        if v_rows >= v_per_page then
            return;
        end if;
    end if;

    -- Relax: any term may match. The local engine does this whenever the strict
    -- set is thinner than a page and the query has more than one word
    -- (search/src/search.rs), not only when the set is empty.
    if array_length(xiro_query_terms(v_query), 1) <= 1 then
        return;
    end if;

    return query
        select r.url, r.title, r.snippet, r.host, r.kind, r.published_at,
               r.word_count, r.score, r.total, r.relaxed, 'xiro-index'::text,
               case when coalesce(v_changed, false) then v_fixed else null end
        from xiro_rank_freshness(v_query, v_page, v_per_page, kind_filter, false) r;
end;
$function$

