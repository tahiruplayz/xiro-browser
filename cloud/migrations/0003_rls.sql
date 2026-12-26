-- XIRO Cloud Search — access control (round 8 prototype)
--
-- The rule: the browser never reads a table. It calls SECURITY DEFINER functions
-- that return a fixed, compact shape. That makes the body column unreachable even
-- with a leaked publishable key, and it makes every query the API can run one of
-- a known list.
--
-- Roles in a Supabase project:
--   anon / authenticated  -> browser. Execute on read functions only.
--   service_role          -> edge functions and crawler workers. Bypasses RLS.
-- RLS is enabled everywhere with no policies, so even a direct PostgREST request
-- to /rest/v1/pages with the anon key returns nothing.

alter table domains          enable row level security;
alter table pages            enable row level security;
alter table page_versions    enable row level security;
alter table crawl_frontier   enable row level security;
alter table crawl_jobs       enable row level security;
alter table sitemap_sources  enable row level security;
alter table search_metadata  enable row level security;
alter table provider_health  enable row level security;

revoke all on domains, pages, page_versions, crawl_frontier, crawl_jobs,
              sitemap_sources, search_metadata, provider_health
    from anon, authenticated;

-- Read path: public.
grant execute on function xiro_search(text, integer, integer, text) to anon, authenticated;
grant execute on function xiro_match_count(text)                             to anon, authenticated;
grant execute on function xiro_suggest(text, integer)                        to anon, authenticated;
grant execute on function xiro_record_search(text, real, boolean, boolean)   to anon, authenticated;
grant execute on function xiro_tsquery(text, boolean)                        to anon, authenticated;

-- Provider state is public information about this deployment; it contains no
-- user data and lets the browser explain a degraded answer.
grant select on xiro_provider_status to anon, authenticated;

-- Write path: workers only. Explicitly revoked from the browser roles.
revoke all on function xiro_upsert_page(text, text, text, text, text, text, text, text,
                                        text, text, text, text, text, text, timestamptz,
                                        integer, integer, bigint) from anon, authenticated;
revoke all on function xiro_claim_urls(text, integer, interval) from anon, authenticated;
revoke all on function xiro_finish_job(bigint, boolean, integer, integer, text, interval)
    from anon, authenticated;
revoke all on function xiro_reap_jobs() from anon, authenticated;
revoke all on function xiro_enqueue_urls(text[], text, smallint) from anon, authenticated;

grant execute on function xiro_upsert_page(text, text, text, text, text, text, text, text,
                                           text, text, text, text, text, text, timestamptz,
                                           integer, integer, bigint) to service_role;
grant execute on function xiro_claim_urls(text, integer, interval)     to service_role;
grant execute on function xiro_finish_job(bigint, boolean, integer, integer, text, interval)
    to service_role;
grant execute on function xiro_reap_jobs()                            to service_role;
grant execute on function xiro_enqueue_urls(text[], text, smallint)    to service_role;
