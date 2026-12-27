import { canonical, merge, pageOf } from "../.tmp/aggregate.mjs";
let pass = 0, fail = 0;
const ok = (name, cond, extra = "") => { if (cond) { pass++; } else { fail++; console.log("FAIL", name, extra); } };

ok("canonical strips www/trailing slash", canonical("https://www.Example.com/a/") === "example.com/a");
ok("canonical drops tracking", canonical("https://x.com/a?utm_source=t&id=7") === "x.com/a?id=7");
ok("canonical keeps meaningful query", canonical("https://x.com/s?q=rust") === "x.com/s?q=rust");
ok("canonical merges http/https", canonical("http://y.com/p") === canonical("https://y.com/p"));

const index = [
  { url: "https://a.com/1", title: "rust programming guide", snippet: "short", host: "a.com", rank: 1, source: "index" },
  { url: "https://b.com/2", title: "unrelated thing", snippet: "", host: "b.com", rank: 2, source: "index" },
];
const web = [
  { url: "https://www.a.com/1/?utm_source=searx", title: "rust programming guide", snippet: "a much longer snippet about rust", rank: 1, source: "web" },
  { url: "https://c.com/3", title: "rust programming", snippet: "third", host: "c.com", rank: 2, source: "web" },
];
const merged = merge("rust programming", { index, web });
ok("dup across providers collapses", merged.filter((r) => r.host === "a.com").length === 1, JSON.stringify(merged.map((r) => r.host)));
const a = merged.find((r) => r.host === "a.com");
ok("agreement counted", a.seen === 2, `seen=${a?.seen}`);
ok("longest snippet kept", a.snippet.includes("much longer"), a?.snippet);
ok("merge is not empty", merged.length === 3, `${merged.length}`);

// provider-blindness: an identical list scores identically regardless of which source it came from
const solo = merge("rust programming", { web: [{ url: "https://z.com/9", title: "rust programming", snippet: "", rank: 3, source: "web" }] });
const soloIndex = merge("rust programming", { index: [{ url: "https://z.com/9", title: "rust programming", snippet: "", rank: 3, source: "index" }] });
ok("source does not change score", Math.abs(solo[0].score - soloIndex[0].score) < 1e-12, `${solo[0].score} vs ${soloIndex[0].score}`);

// host diversity: five results from one host, two from another -> the fifth is deferred
const many = merge("q", { web: Array.from({ length: 5 }, (_, i) => ({ url: `https://same.com/${i}`, title: `t${i}`, snippet: "", rank: i + 1, source: "web" }))
  .concat([{ url: "https://other.com/x", title: "x", snippet: "", rank: 6, source: "web" }]) });
const firstThree = pageOf(many, 1, 3).map((r) => r.host);
ok("no host dominates the head", new Set(firstThree).size >= 2, firstThree.join(","));
ok("nothing is lost", many.length === 6, `${many.length}`);

console.log(`${pass} passed, ${fail} failed`);
process.exit(fail ? 1 : 0);
