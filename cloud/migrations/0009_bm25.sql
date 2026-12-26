-- XIRO Cloud Search — a real BM25 base score, and a two-stage ranker.
--
-- The local engine's base score is FTS5's bm25(title 8, headings 4, body 1,
-- anchors 2, stems 3). The previous cloud ranker used ts_rank_cd with weights
-- {0.05, 0.1, 0.2, 1.0} as a stand-in. Those two disagree in ways that matter:
--
--   * bm25 weights a term by how *rare* it is (idf); ts_rank_cd does not.
--     A query with one rare word and one common word is ordered differently.
--   * bm25 saturates term frequency (k1); ts_rank_cd grows with coverage and
--     proximity instead, so a long page repeating a word can outrank a page that
--     is actually about it.
--
-- Now that page_terms and term_stats exist, bm25 is computable directly:
--
--     score(d, q) = Σ_t idf(t) · (w_tf · (k1+1)) / (w_tf + k1 · (1 − b + b · dl/avgdl))
--
-- with k1 = 1.2, b = 0.75 — the same constants FTS5 uses, and w_tf carrying the
-- field weights (title 8, headings 4, body 1, anchors 2, stems 3) so the column
-- weighting survives.
--
-- Two-stage retrieval, because scoring every match is wasteful: candidates come
-- from the GIN index ordered by ts_rank_cd (cheap, no side lookups), the top
-- SHORTLIST are re-scored with bm25, and only then are the additive boosts
-- applied. The shortlist is 600 documents; on this corpus the largest query
-- matches ~2 300, so the cut can in principle lose a document — it is reported
-- here rather than hidden.

-- Dependencies, declared here rather than only in later files so this migration
-- can be applied on its own: the settings table (0011) and the freshness rule
-- (0019) are both used by the ranker below.
create table if not exists xiro_settings (
    key        text primary key,
    value      double precision not null,
    note       text
);
alter table xiro_settings enable row level security;
revoke all on xiro_settings from anon, authenticated;

create or replace function xiro_setting(k text, fallback double precision default 0)
returns double precision
language sql
stable
security definer
set search_path = public, pg_temp
as $$
    select coalesce((select value from xiro_settings where key = k), fallback);
$$;

create or replace function xiro_freshness(p_published_at timestamptz)
returns real
language sql
immutable
as $$
    select case
        when p_published_at is null then 0.0::real
        else greatest(1e-9, exp(-(greatest(0, extract(epoch from (now() - p_published_at)) / 86400.0)) / 45.0)::double precision)::real
    end;
$$;

create or replace function xiro_rank_bm25(
    q_raw       text,
    page_no     integer,
    per_page    integer,
    kind_filter text,
    strict      boolean default true
)
returns table (
    url          text,
    title        text,
    snippet      text,
    host         text,
    kind         text,
    published_at timestamptz,
    word_count   integer,
    score        real,
    total        bigint,
    relaxed      boolean,
    bm25         real,
    shortcuts    real
)
language sql
stable
security definer
set search_path = public, pg_temp
as $$
with params as (
    select
        greatest(1, least(coalesce(page_no, 1), 50))           as page_no,
        greatest(1, least(coalesce(per_page, 10), 50))          as per_page,
        coalesce(nullif(btrim(q_raw), ''), '')                  as raw,
        lower(coalesce(nullif(btrim(q_raw), ''), ''))           as raw_lower,
        phraseto_tsquery('simple', coalesce(nullif(btrim(q_raw), ''), '')) as phrase,
        case when strict then xiro_tsquery(q_raw, true)
             else xiro_tsquery_or(q_raw) end                    as tsq
),
qterms as (
    select coalesce(array_agg(distinct xiro_stem(tok)), '{}'::text[]) as terms,
           count(distinct xiro_stem(tok))                             as n
    from params p, lateral (select tok from xiro_tokens(p.raw) as tok) t
    where not xiro_is_stopword(t.tok)
),
corpus as (
    -- FTS5 normalises by token count, not by weighted term mass, so doc_tok is
    -- the length used here; averaging the weighted length made every long page
    -- look four times longer than it is.
    select coalesce(avg(doc_tok), 1) as avgdl, greatest(count(*), 1) as n_docs from pages
),
shortlist as (
    -- Stage 1: cheap. The GIN index already restricts this to matching rows.
    select pg.id,
           ts_rank_cd('{0.05,0.1,0.2,1.0}', pg.search_vector,
                      (select tsq from params), 32) as cd_rank
    from pages pg
    cross join params prm
    where prm.tsq is not null
      and pg.search_vector @@ prm.tsq
      and (kind_filter is null or pg.kind = kind_filter)
    order by cd_rank desc
    limit greatest(100, xiro_setting('shortlist', 400)::integer)
),
rescored as (
    -- Stage 2: exact bm25 over the shortlist, one index scan per document.
    select s.id,
           coalesce((
               select sum(case when xiro_setting('bm25_idf_fts5', 0) >= 0.5
                               then ts.idf_fts5 else ts.idf end * (pt.w_tf * 2.2) /
                          (pt.w_tf + 1.2 * (0.25 + 0.75 * pg.doc_tok / c.avgdl)))
               from page_terms pt
               join term_stats ts on ts.term = pt.term
               where pt.page_id = s.id
                 and pt.term = any (q.terms)
           ), 0)::real as bm25_score,
           s.cd_rank
    from shortlist s
    join pages pg on pg.id = s.id
    cross join corpus c
    cross join qterms q
),
scored as (
    select
        pg.id, pg.url, pg.title, pg.description, pg.path, pg.kind,
        pg.published_at, pg.word_count,
        d.host, d.score as domain_score,
        r.bm25_score,
        (
            -- base: bm25, scaled to the magnitude the ts_rank_cd base occupied
            -- (see 0011_bm25_scale.sql for how the factor is derived: it is
            -- measured from score distributions, not from benchmark outcomes).
            xiro_setting('bm25_scale', 0.156) * r.bm25_score
            + 8.0 * coalesce((
                select count(*)::real
                from unnest((select terms from qterms)) as t(term)
                where pg.title_vector @@ plainto_tsquery('simple', t.term)
              ) / nullif((select n from qterms), 0), 0)
            + case when pg.title_vector @@ (select phrase from params) then 7.0 else 0 end
            + case when (select n from qterms) > 0
                    and pg.title_vector @@ (select tsq from params) then 4.0 else 0 end
            + case when pg.headline_vector @@ (select tsq from params) then 1.5 else 0 end
            + 2.0 * d.score
            + case when (select n from qterms) = 1
                    and (replace(d.host, 'www.', '') like (select raw_lower from params) || '%'
                         or replace(d.host, '.', ' ') like '%' || (select raw_lower from params) || '%')
                   then 5.0 else 0 end
            + case when pg.path ilike '%' || (select raw_lower from params) || '%' then 0.8 else 0 end
            -- freshness: exp(-age_days / 45) × 2.5, the local curve, and only for
            -- pages that actually carry a publication date. No date is invented.
            + 2.5 * xiro_freshness(pg.published_at)
            + case when pg.kind = 'news' and pg.published_at is null then 0.5 else 0 end
            - case when pg.word_count < 60 then 1.2 else 0 end
            - case when length(pg.title) > 110 then 0.5 else 0 end
            - case when length(regexp_replace(pg.title, '[^A-Z]', '', 'g')) > length(pg.title) / 2
                   then 0.7 else 0 end
            + case when (length(pg.path) - length(replace(pg.path, '/', ''))) <= 2 then 0.3 else 0 end
            + case when kind_filter is not null and pg.kind = kind_filter then 2.0 else 0 end
        )::real as score
    from rescored r
    join pages pg on pg.id = r.id
    join domains d on d.id = pg.domain_id
),
deduped as (
    select s.*,
           row_number() over (partition by lower(s.title) order by s.score desc) as title_rank,
           row_number() over (partition by s.host order by s.score desc)         as host_rank
    from scored s
),
chosen as (
    select * from deduped
    where title_rank = 1
      and (host_rank <= 3 or (select count(*) from deduped) <= (select per_page from params))
)
select c.url, c.title,
       left(coalesce(c.description, ''), 240) as snippet,
       c.host, c.kind, c.published_at, c.word_count, c.score,
       count(*) over () as total,
       not strict as relaxed,
       c.bm25_score as bm25,
       c.score - xiro_setting('bm25_scale', 0.156) * c.bm25_score as shortcuts
from chosen c
order by c.score desc, c.url asc
limit (select per_page from params)
offset ((select page_no from params) - 1) * (select per_page from params);
$$;

revoke all on function xiro_rank_bm25(text, integer, integer, text, boolean) from anon, authenticated;
grant execute on function xiro_rank_bm25(text, integer, integer, text, boolean) to service_role;

-- Keep the ts_rank_cd ranker around: it is the control in the comparison, and
-- the fallback if bm25 turns out worse on this corpus.
comment on function xiro_rank_bm25(text, integer, integer, text, boolean) is
    'Two-stage ranker: ts_rank_cd shortlist then bm25 rescore. Control: xiro_rank().';
