-- XIRO Cloud Search — the v3 ranker with exactly one change: freshness.
--
-- v3 decayed freshness linearly over 30 days and gave a news page with no
-- publication date a full 2.5 points. The local engine uses exp(-age_days/45)
-- and gives an undated page 0.0 — it never assumes a page is new. This function
-- isolates that difference so the benchmark can say what it is worth on its own,
-- rather than bundling it with the bm25 and registry work.

CREATE OR REPLACE FUNCTION public.xiro_rank_freshness(q_raw text, page_no integer, per_page integer, kind_filter text, strict boolean DEFAULT true)
 RETURNS TABLE(url text, title text, snippet text, host text, kind text, published_at timestamp with time zone, word_count integer, score real, total bigint, relaxed boolean)
 LANGUAGE sql
 STABLE SECURITY DEFINER
 SET search_path TO 'public', 'pg_temp'
AS $function$
with params as (
    select
        greatest(1, least(coalesce(page_no, 1), 50))           as page_no,
        greatest(1, least(coalesce(per_page, 10), 50))          as per_page,
        coalesce(nullif(btrim(q_raw), ''), '')                  as raw,
        lower(coalesce(nullif(btrim(q_raw), ''), ''))           as raw_lower,
        phraseto_tsquery('simple', coalesce(nullif(btrim(q_raw), ''), '')) as phrase,
        -- strict: every term must match. relaxed: any term may match.
        case when strict
             then xiro_tsquery(q_raw, true)
             else xiro_tsquery_or(q_raw)
        end                                                     as tsq
),
tokens as (
    select t.token
    from params p,
         lateral (select tok as token from xiro_tokens(p.raw_lower) as tok) t
    where not xiro_is_stopword(t.token)
),
token_list as (
    select array_agg(distinct token) as tokens, count(distinct token) as n
    from tokens
),
scored as (
    select
        pg.id, pg.url, pg.title, pg.description, pg.path, pg.kind,
        pg.published_at, pg.word_count,
        d.host, d.score as domain_score,
        (
            10.0 * ts_rank_cd('{0.05,0.1,0.2,1.0}', pg.search_vector,
                              (select tsq from params), 32)
            + 8.0 * coalesce((
                select count(*)::real
                from unnest((select tokens from token_list)) as t(token)
                where pg.title_vector @@ plainto_tsquery('simple', t.token)
              ) / nullif((select n from token_list), 0), 0)
            + case when pg.title_vector @@ (select phrase from params) then 7.0 else 0 end
            + case when (select n from token_list) > 0
                    and pg.title_vector @@ (select tsq from params) then 4.0 else 0 end
            + case when pg.headline_vector @@ (select tsq from params) then 1.5 else 0 end
            + 2.0 * d.score
            + case when (select n from token_list) = 1
                    and (replace(d.host, 'www.', '') like (select raw_lower from params) || '%'
                         or replace(d.host, '.', ' ') like '%' || (select raw_lower from params) || '%')
                   then 5.0 else 0 end
            + case when pg.path ilike '%' || (select raw_lower from params) || '%' then 0.8 else 0 end
            -- freshness as the local engine computes it: exp(-age_days/45), and
            -- 0.0 for a page with no publication date (never an invented one).
            + case when pg.published_at is not null
                   then 2.5 * exp(-(greatest(0, extract(epoch from (now() - pg.published_at)) / 86400.0)) / 45.0)
                   else 0 end
            - case when pg.word_count < 60 then 1.2 else 0 end
            - case when length(pg.title) > 110 then 0.5 else 0 end
            - case when length(regexp_replace(pg.title, '[^A-Z]', '', 'g')) > length(pg.title) / 2
                   then 0.7 else 0 end
            + case when (length(pg.path) - length(replace(pg.path, '/', ''))) <= 2 then 0.3 else 0 end
            + case when kind_filter is not null and pg.kind = kind_filter then 2.0 else 0 end
        )::real as score
    from pages pg
    join domains d on d.id = pg.domain_id
    cross join params prm
    where prm.tsq is not null
      and pg.search_vector @@ prm.tsq
      and (kind_filter is null or pg.kind = kind_filter)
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
       not strict as relaxed
from chosen c
order by c.score desc, c.url asc
limit (select per_page from params)
offset ((select page_no from params) - 1) * (select per_page from params);
$function$

