-- Import the navigational registry (search/data/sites.tsv -> official_sites).
-- Run from the directory holding sites.csv.
begin;
drop table if exists staging.sites;
create unlogged table staging.sites (
    url text, title text, domain text, aliases text, category text, blurb text
);
\copy staging.sites from 'sites.csv' with (format csv, header true)

insert into official_sites (domain, url, title, aliases, category, blurb)
select lower(btrim(domain)),
       btrim(url),
       btrim(title),
       -- "youtube,yt,youtube com" -> {youtube,yt,youtube com}, lowercased
       coalesce((
           select array_agg(lower(btrim(a)))
           from unnest(string_to_array(coalesce(s.aliases, ''), ',')) as a
           where btrim(a) <> ''
       ), '{}'),
       btrim(coalesce(category, '')),
       btrim(coalesce(blurb, ''))
from (
    -- A couple of registry lines share a host under different aliases; the first
    -- one wins, deterministically.
    select distinct on (lower(btrim(domain))) *
    from staging.sites
    where coalesce(btrim(url), '') <> '' and coalesce(btrim(domain), '') <> ''
    order by lower(btrim(domain)), length(btrim(aliases)) desc
) s
on conflict (domain) do update set
    url      = excluded.url,
    title    = excluded.title,
    aliases  = excluded.aliases,
    category = excluded.category,
    blurb    = excluded.blurb;
commit;
select count(*) as official_sites from official_sites;
