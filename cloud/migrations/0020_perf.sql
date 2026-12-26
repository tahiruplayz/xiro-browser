-- XIRO Cloud Search — latency: the two changes that actually mattered.
--
-- Measured problem. A relaxed query ("best online courses for programming", 1 878
-- index matches) took 181 ms warm and 6.9 s cold on the free-plan instance. The
-- database is 222 MB and the instance has ~0.5 GB of RAM, so `page_terms`
-- (100 MB) does not stay in cache: every shortlisted document costs a random heap
-- fetch into a table that has just been evicted. The API's bimodal latency
-- (≈350 ms vs ≈1 100 ms) was the same effect at request level.
--
-- 1. A covering index was tried and **rejected**. `(page_id, term) include (w_tf)`
--    turns each rescorer lookup into an index-only scan, which is the textbook fix,
--    and it did not help here: warm in-session timing stayed at 180–355 ms per
--    query while `page_terms` grew from 100 MB to 137 MB. On a 0.5 GB instance a
--    37 MB larger index loses more to eviction than the heap visits it saves, which
--    is the opposite of the trade it makes on a server with real memory. Dropped.
--
-- 2. A configurable shortlist, and a smaller default. Stage 1 orders candidates by
--    ts_rank_cd and only the head is rescored exactly; 600 documents was chosen
--    when the rescore was cheap, and it is the term of the cost that grows with
--    candidate count. 400 is the new default, still 40× the page size, tunable
--    through xiro_settings so it can be raised without a migration if a recall
--    problem ever shows up.
--
-- Neither change touches the scoring formula, the index, correction, relaxation or
-- the registry: the ranking semantics are identical, only how many candidates reach
-- the exact rescorer, and how cheaply each one is read.

-- (no covering index: see the note above)

insert into xiro_settings (key, value, note) values
    ('shortlist', 400, 'documents rescored exactly per search; stage 1 shortlist size (0020)')
on conflict (key) do update set value = excluded.value, note = excluded.note;

analyze page_terms;
