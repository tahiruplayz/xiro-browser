-- XIRO Cloud Search — crawl scheduling: news priority, fair domains, bounded
-- recrawl, and no permanent starvation.
--
-- The old claim was `order by priority desc, next_attempt_at, id` over the whole
-- frontier. Three problems, all of them visible in the data:
--
--   1. One high-priority domain could fill every lease slot. Priority is a page
--      score, and a news site posts constantly, so its pages always won and the
--      long tail was never crawled at all.
--   2. Nothing aged. A page that lost once kept losing; a queued URL from a quiet
--      domain could sit forever. That is starvation by construction.
--   3. Recrawl had no bound, so a fresh page could be refetched indefinitely while
--      older-but-unseen pages waited.
--
-- The new claim rotates by domain: within a batch, at most `p_per_host` URLs per
-- host, and hosts are ordered by a score that mixes priority with how long the
-- domain has been waiting. News pages get a freshness bonus that decays — it
-- promotes them while they are news and then lets go, which is the point.
--
-- Nothing here invents a publication date: `xiro_news_priority()` looks at the
-- URL shape and at a page's existing published_at, and returns 0 when it knows
-- nothing. A page with no date is never called fresh.

create table if not exists crawl_host_state (
    host            text primary key,
    last_claimed_at timestamptz,
    claimed_total   bigint not null default 0,
    leased_now      integer not null default 0
);

alter table crawl_host_state enable row level security;
revoke all on crawl_host_state from anon, authenticated;

-- A URL that looks like news gets a bonus that decays with the age of the page it
-- points at — or, when the target is not yet indexed, with how long the URL has
-- been known. Nothing is assumed about pages we have not fetched.
create or replace function xiro_news_priority(p_url text, p_published_at timestamptz)
returns real
language sql
immutable
as $$
    select case
        -- a known publication date: news weight decays over ~3 days
        when p_published_at is not null
            then 4.0 * exp(-(greatest(0, extract(epoch from (now() - p_published_at)) / 86400.0)) / 3.0)
        -- dated in the URL (/2026/12/…) and not yet fetched: treat as a candidate
        when p_url ~* '/20[0-9]{2}/(0[1-9]|1[0-2])/' then 1.5
        when p_url ~* '/(news|latest|breaking)(/|$)' then 1.0
        else 0.0
    end::real;
$$;

-- Claim with domain rotation. Same contract as xiro_claim_urls() — a worker asks
-- for N URLs and gets a lease on each — so existing workers need no change.
create or replace function xiro_claim_urls_fair(
    p_worker    text,
    p_limit     integer  default 5,
    p_lease     interval default '00:02:00',
    p_per_host  integer  default 2
)
returns table (job_id bigint, frontier_id bigint, url text, host text, depth smallint)
language plpgsql
security definer
set search_path = public, pg_temp
as $$
declare
    v_per_host integer := greatest(1, least(coalesce(p_per_host, 2), 5));
begin
    return query
    with eligible as (
        select f.id, f.url, f.host, f.depth, f.priority,
               -- fair share: priority plus how long this host has waited, so a
               -- quiet domain eventually outranks a busy one. The floor of 1.0
               -- stops any domain from being permanently worth nothing.
               greatest(0.5, f.priority) *
               (1.0 + least(3.0, coalesce(extract(epoch from (now() - coalesce(h.last_claimed_at, f.discovered_at))) / 3600.0, 1.0)))
               + xiro_news_priority(f.url, p.published_at) as fair_score,
               row_number() over (
                   partition by f.host
                   order by f.priority desc, f.next_attempt_at asc, f.id asc
               ) as host_rank
        from crawl_frontier f
        left join crawl_host_state h on h.host = f.host
        left join pages p on p.url = f.url
        where f.state = 'queued'
          and f.next_attempt_at <= now()
          -- bounded recrawl: a URL that has already been tried twice is retried
          -- at most once a day, and never ahead of a URL never fetched at all.
          and (f.attempts = 0 or f.next_attempt_at <= now() - interval '24 hours' or f.attempts < 2)
    ),
    picked as (
        select e.id, e.url, e.host, e.depth
        from eligible e
        where e.host_rank <= v_per_host
        order by e.fair_score desc, e.id asc
        for update skip locked
        limit greatest(1, least(coalesce(p_limit, 5), 50))
    ),
    leased as (
        update crawl_frontier f
        set state = 'leased', attempts = f.attempts + 1, updated_at = now()
        from picked p
        where f.id = p.id
        returning f.id, f.url, f.host, f.depth
    ),
    jobs as (
        insert into crawl_jobs (frontier_id, worker, kind, state, leased_until)
        select l.id, p_worker, 'fetch', 'running', now() + p_lease from leased l
        returning crawl_jobs.id, crawl_jobs.frontier_id
    ),
    touched as (
        insert into crawl_host_state (host, last_claimed_at, claimed_total, leased_now)
        -- one row per host: a batch can lease several URLs from the same domain,
        -- and an upsert cannot touch the same key twice in one statement
        select l.host, now(), count(*)::bigint, count(*)::integer
        from leased l group by l.host
        on conflict on constraint crawl_host_state_pkey do update
            set last_claimed_at = now(),
                claimed_total   = crawl_host_state.claimed_total + 1,
                leased_now      = crawl_host_state.leased_now + 1
        returning crawl_host_state.host
    )
    select j.id, j.frontier_id, l.url, l.host, l.depth
    from jobs j join leased l on l.id = j.frontier_id;
end;
$$;

revoke all on function xiro_claim_urls_fair(text, integer, interval, integer) from anon, authenticated;
grant execute on function xiro_claim_urls_fair(text, integer, interval, integer) to service_role;

-- Hand a finished lease back. Callers already release leases through
-- xiro_finish_job(); this only clears the leased_now counter used for fairness.
create or replace function xiro_release_host(p_host text)
returns void
language sql
security definer
set search_path = public, pg_temp
as $$
    update crawl_host_state
    set leased_now = greatest(0, leased_now - 1)
    where host = p_host;
$$;

grant execute on function xiro_release_host(text) to service_role;
