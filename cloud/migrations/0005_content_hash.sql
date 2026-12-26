-- content_hash identifies a page's content for change detection; it is not a
-- global uniqueness constraint. The first import proved that: mirrors and print
-- views repeat a title and body under different URLs.
drop index if exists pages_content_hash_idx;
create index if not exists pages_content_hash_idx on pages (content_hash)
    where content_hash is not null;
