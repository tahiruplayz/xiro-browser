//! Server-rendered pages for XIRO Search.  Everything is inline (stylesheet,
//! script, SVG) so the pages work with no third-party requests at all.

use crate::db::Stats;
use crate::hybrid::WebSection;
use crate::search::SearchResponse;

pub fn escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 8);
    for ch in s.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            _ => out.push(ch),
        }
    }
    out
}

fn urlencode(s: &str) -> String {
    let mut out = String::new();
    for byte in s.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(byte as char)
            }
            b' ' => out.push('+'),
            _ => out.push_str(&format!("%{byte:02X}")),
        }
    }
    out
}

pub fn human_date(ts: i64) -> String {
    let days = ts / 86_400;
    // Civil-from-days (Howard Hinnant).
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = if m <= 2 { y + 1 } else { y };
    const MONTHS: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    let month = MONTHS[((m - 1).clamp(0, 11)) as usize];
    let _ = ts;
    format!("{d} {month} {year}")
}

pub fn number(n: i64) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (index, ch) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index) % 3 == 0 {
            out.push(',');
        }
        out.push(ch);
    }
    out
}

const BRAND: &str = r##"<a class="brand" href="/"><span class="mark" aria-hidden="true"><img src="/favicon?u=xiro" alt="" width="28" height="28"></span><span class="brand-text">XIRO<span class="brand-accent">SEARCH</span></span></a>"##;

const STYLE: &str = r#"
:root{--bg:#08080a;--bg2:#0f0f13;--panel:#141419;--line:#26262e;--text:#f2f2f5;--muted:#9a9aa6;
--accent:#ff3b52;--accent2:#c40016;--ok:#38d39f;--radius:18px}
*{box-sizing:border-box}
html,body{margin:0;padding:0;background:var(--bg);color:var(--text);
font-family:"Segoe UI Variable","Segoe UI",Inter,system-ui,-apple-system,sans-serif}
body{min-height:100vh;background:
 radial-gradient(1100px 520px at 50% -180px,rgba(255,59,82,.18),transparent 70%),
 radial-gradient(800px 400px at 90% 10%,rgba(196,0,22,.10),transparent 60%),var(--bg)}
a{color:inherit;text-decoration:none}
.wrap{max-width:960px;margin:0 auto;padding:0 20px}
header.top{display:flex;align-items:center;gap:24px;padding:18px 0 8px}
.brand{display:flex;align-items:center;gap:10px}
.brand-text{font-weight:800;letter-spacing:.14em;font-size:15px}
.brand-accent{color:var(--accent);margin-left:6px;font-weight:600;letter-spacing:.22em}
.mark{display:grid;place-items:center;filter:drop-shadow(0 0 12px rgba(255,59,82,.45))}
nav.tabs{display:flex;gap:6px;margin-left:auto;flex-wrap:wrap}
nav.tabs a{padding:8px 14px;border-radius:999px;font-size:13.5px;color:var(--muted);
border:1px solid transparent;transition:.18s ease}
nav.tabs a:hover{color:var(--text);background:var(--panel)}
nav.tabs a.on{color:#fff;background:linear-gradient(180deg,rgba(255,59,82,.22),rgba(255,59,82,.08));
border-color:rgba(255,59,82,.45)}
.hero{display:flex;flex-direction:column;align-items:center;justify-content:center;
min-height:72vh;text-align:center;gap:26px;padding:40px 0 60px;animation:fade .5s ease both}
@keyframes fade{from{opacity:0;transform:translateY(10px)}to{opacity:1;transform:none}}
.hero .logo{font-size:clamp(34px,6vw,52px);font-weight:800;letter-spacing:.06em;display:flex;
align-items:center;gap:14px;animation:rise .55s cubic-bezier(.2,.8,.2,1) both}
@keyframes rise{from{opacity:0;transform:translateY(16px) scale(.98)}to{opacity:1;transform:none}}
.logo .accent{color:var(--accent)}
.hero .tag{color:var(--muted);font-size:15px;margin-top:-12px;letter-spacing:.01em}
.searchbox{position:relative;width:100%;max-width:660px}
.searchbox form{display:flex;align-items:center;gap:10px;background:linear-gradient(180deg,#16161c,#101014);
border:1px solid var(--line);border-radius:999px;padding:8px 8px 8px 20px;
transition:border-color .2s,box-shadow .2s,transform .2s}
.searchbox form:focus-within{border-color:rgba(255,59,82,.6);
box-shadow:0 0 0 4px rgba(255,59,82,.12),0 18px 40px -24px rgba(255,59,82,.7);transform:translateY(-1px)}
.searchbox input{flex:1;background:transparent;border:0;outline:0;color:var(--text);font-size:17px;padding:12px 0}
.searchbox input::placeholder{color:#6d6d79}
.btn{border:0;border-radius:999px;padding:11px 20px;font-size:14.5px;font-weight:600;cursor:pointer;
background:linear-gradient(180deg,var(--accent),var(--accent2));color:#fff;
box-shadow:0 10px 24px -12px rgba(255,59,82,.9);transition:.18s}
.btn:hover{transform:translateY(-1px);filter:brightness(1.06)}
.btn.ghost{background:var(--panel);color:var(--text);border:1px solid var(--line);box-shadow:none}
.suggest{position:absolute;left:0;right:0;top:calc(100% + 10px);background:#121217;border:1px solid var(--line);
border-radius:16px;overflow:hidden;box-shadow:0 24px 60px -30px #000;z-index:20;display:none}
.suggest.open{display:block;animation:fade .16s ease both}
.suggest div{padding:11px 18px;font-size:14.5px;display:flex;gap:10px;align-items:center;cursor:pointer;color:#dcdce4}
.suggest div .ic{color:var(--accent);opacity:.8}
.suggest div:hover,.suggest div.sel{background:#1b1b22}
.chips{display:flex;gap:10px;flex-wrap:wrap;justify-content:center;max-width:660px}
.chip{font-size:13px;color:var(--muted);border:1px solid var(--line);background:#101015;
padding:8px 14px;border-radius:999px;transition:.16s}
.chip:hover{color:var(--text);border-color:rgba(255,59,82,.5)}
.coverage{color:#6f6f7c;font-size:12.5px;line-height:1.7;max-width:640px}
.coverage b{color:#c9c9d4;font-weight:600}
main.results{padding:8px 0 80px}
.statsline{color:var(--muted);font-size:13px;margin:14px 0 18px;display:flex;gap:10px;flex-wrap:wrap;align-items:center}
.badge{font-size:11.5px;border:1px solid var(--line);border-radius:999px;padding:3px 10px;color:#b8b8c4;background:#101015}
.badge.web{color:#cdd7ff;border-color:rgba(124,92,255,.45);background:rgba(124,92,255,.12)}
.webhead{display:flex;align-items:center;gap:10px;margin:30px 0 4px;padding-top:20px;border-top:1px solid var(--line)}
.webhead h2{font-size:15px;font-weight:600;color:#e9e9f1;margin:0;letter-spacing:.01em}
.webtag{font-size:11.5px;border:1px solid var(--line);border-radius:999px;padding:3px 10px;color:#8b8b98;background:#0f0f14}
.webresults .result{border-bottom:0;padding:14px 0 12px}
.webstatus{margin:14px 0 4px;color:#8b8b98;font-size:12.5px;line-height:1.5}
.webstatus .muted{color:#63636f}
.webstatus.pending{color:#a9a9b8;animation:webpulse 1.6s ease-in-out infinite}
@keyframes webpulse{0%,100%{opacity:.55}50%{opacity:1}}
@media (prefers-reduced-motion: reduce){.webstatus.pending{animation:none}}
.badge.hot{color:#ffb3bd;border-color:rgba(255,59,82,.35);background:rgba(255,59,82,.08)}
.result{padding:16px 18px;border-radius:16px;margin-bottom:10px;transition:.16s;border:1px solid transparent}
.result:hover{background:#0e0e12;border-color:#1d1d24}
.result .site{display:flex;align-items:center;gap:9px;font-size:12.5px;color:var(--muted)}
.result.official{border:1px solid rgba(255,59,82,.38);border-radius:var(--radius);
padding:16px 18px;background:linear-gradient(180deg,rgba(255,59,82,.10),rgba(255,59,82,.02));
box-shadow:0 18px 40px -30px rgba(255,59,82,.8);margin-bottom:6px}
.result.official h3{font-size:21px}
.result.official .site img{border-radius:6px}
.badge.official{color:#ffd7dd;border-color:rgba(255,59,82,.55);background:rgba(255,59,82,.16);
font-weight:600;letter-spacing:.02em}
p.intent{margin:0 0 14px;color:var(--muted);font-size:13px}
p.intent b{color:#e9e9f1;font-weight:600}
.result .site img{width:18px;height:18px;border-radius:5px;background:#1b1b22}
.brand .mark img,.hero .logo .mark img{border-radius:7px;display:block}
.result h3{margin:7px 0 5px;font-size:19px;font-weight:600;line-height:1.35}
.result h3 a{color:#e9e9f1}
.result h3 a:hover{text-decoration:underline;text-decoration-color:rgba(255,59,82,.7)}
.result p.desc{margin:0;color:#b6b6c2;font-size:14px;line-height:1.62}
.result p.desc mark{background:transparent;color:#fff;font-weight:600;
border-bottom:2px solid rgba(255,59,82,.65);padding-bottom:1px}
.result .meta{margin-top:8px;font-size:12px;color:#77778a;display:flex;gap:12px;flex-wrap:wrap}
.pager{display:flex;gap:8px;justify-content:center;margin:28px 0 10px;flex-wrap:wrap}
.pager a,.pager span{min-width:40px;text-align:center;padding:9px 13px;border-radius:12px;font-size:13.5px;
border:1px solid var(--line);background:#101015;color:#c9c9d4}
.pager a:hover{border-color:rgba(255,59,82,.5)}
.pager .current{background:linear-gradient(180deg,var(--accent),var(--accent2));color:#fff;border-color:transparent}
.cards{display:grid;grid-template-columns:repeat(auto-fill,minmax(240px,1fr));gap:14px}
.card{border:1px solid var(--line);border-radius:16px;overflow:hidden;background:#0e0e12;transition:.18s}
.card:hover{transform:translateY(-2px);border-color:rgba(255,59,82,.4)}
.card img{width:100%;height:150px;object-fit:cover;display:block;background:#16161c}
.card .body{padding:12px 14px}
.card .t{font-size:14px;font-weight:600;color:#e9e9f1;line-height:1.4}
.card .d{font-size:12px;color:#8b8b99;margin-top:6px}
.webbar{display:flex;flex-wrap:wrap;gap:8px;align-items:center;margin:10px 0 4px;font-size:12.5px;color:var(--muted)}
.webbar span{margin-right:2px}
.webbar a{padding:4px 10px;border:1px solid var(--line);border-radius:999px;color:var(--text);text-decoration:none;transition:border-color .16s ease,background .16s ease}
.webbar a:hover{border-color:var(--accent);background:rgba(255,255,255,.06)}
.empty{border:1px dashed var(--line);border-radius:20px;padding:34px;text-align:center;color:var(--muted);background:#0c0c10}
.didyou{font-size:15px;margin:6px 0 18px;color:#c9c9d4}
.didyou a{color:var(--accent);font-weight:600}
.related{margin-top:30px;border-top:1px solid var(--line);padding-top:20px}
.related h4{margin:0 0 12px;font-size:14px;color:#d3d3de;letter-spacing:.04em;text-transform:uppercase}
.related .chips{justify-content:flex-start}
footer{border-top:1px solid #17171d;margin-top:40px;padding:22px 0 40px;color:#6b6b78;font-size:12.5px;
display:flex;gap:18px;flex-wrap:wrap;align-items:center}
footer a:hover{color:#bbb}
.filters{display:flex;gap:8px;flex-wrap:wrap;margin:0 0 14px}
.filters a{font-size:12.5px;color:#a7a7b4;border:1px solid var(--line);padding:7px 12px;border-radius:999px}
.filters a:hover,.filters a.on{color:#fff;border-color:rgba(255,59,82,.45);background:rgba(255,59,82,.08)}
.kbar{display:flex;align-items:center;gap:14px;padding:14px 0}
.kbar .searchbox{max-width:100%}
.kbar .searchbox input{font-size:15px;padding:8px 0}
.small{font-size:12px;color:#6f6f7c}
@media(max-width:640px){.result h3{font-size:17px}header.top{gap:12px}nav.tabs a{padding:6px 10px}}
"#;

const SCRIPT: &str = r#"
(function(){
  var box=document.querySelector('.searchbox'), input=box&&box.querySelector('input'),
      list=box&&box.querySelector('.suggest');
  if(!input||!list) return;
  var timer=null, idx=-1, items=[];
  function close(){list.classList.remove('open');list.innerHTML='';idx=-1;items=[];}
  function render(values){
    items=values; list.innerHTML='';
    values.forEach(function(v,i){
      var d=document.createElement('div'); d.innerHTML='<span class="ic">&#9906;</span><span></span>';
      d.lastChild.textContent=v;
      d.addEventListener('mousedown',function(e){e.preventDefault();input.value=v;submit();});
      list.appendChild(d);
    });
    list.classList.toggle('open',values.length>0); idx=-1;
  }
  function submit(){
    var q=input.value.trim(); if(!q) return;
    var url=new URL('/search',location.origin);
    url.searchParams.set('q',q);
    var t=new URLSearchParams(location.search).get('type');
    if(t&&t!=='all') url.searchParams.set('type',t);
    location.href=url.toString();
  }
  input.addEventListener('input',function(){
    var q=input.value.trim();
    clearTimeout(timer);
    if(!q){close();return;}
    timer=setTimeout(function(){
      fetch('/api/suggest?q='+encodeURIComponent(q)).then(function(r){return r.json();})
        .then(function(d){ if(input.value.trim()===q) render(d.suggestions||[]); }).catch(function(){});
    },90);
  });
  input.addEventListener('keydown',function(e){
    var nodes=list.querySelectorAll('div');
    if(e.key==='ArrowDown'&&nodes.length){e.preventDefault();idx=(idx+1)%nodes.length;}
    else if(e.key==='ArrowUp'&&nodes.length){e.preventDefault();idx=(idx-1+nodes.length)%nodes.length;}
    else if(e.key==='Escape'){close();return;}
    else if(e.key==='Enter'){ if(idx>=0&&nodes[idx]){e.preventDefault();input.value=items[idx];submit();} return; }
    else return;
    nodes.forEach(function(n,i){n.classList.toggle('sel',i===idx);});
    if(nodes[idx]) input.value=items[idx];
  });
  input.addEventListener('blur',function(){setTimeout(close,120);});
  box.querySelector('form').addEventListener('submit',function(e){e.preventDefault();submit();});
})();
"#;

fn head(title: &str, description: &str) -> String {
    format!(
        "<!doctype html><html lang=\"en\"><head><meta charset=\"utf-8\">\
<meta name=\"viewport\" content=\"width=device-width,initial-scale=1\">\
<title>{title}</title><meta name=\"description\" content=\"{desc}\">\
<link rel=\"icon\" href=\"/favicon?v=xiro\">\
<link rel=\"search\" type=\"application/opensearchdescription+xml\" title=\"XIRO Search\" href=\"/opensearch.xml\">\
<style>{style}</style></head><body>",
        title = escape(title),
        desc = escape(description),
        style = STYLE
    )
}

fn searchbox(query: &str, hotkey: bool) -> String {
    format!(
        r#"<div class="searchbox"><form action="/search" method="get" role="search">
<input name="q" type="search" value="{q}" placeholder="Search the XIRO index…" autocomplete="off"
 spellcheck="false" {focus} aria-label="Search">
<button class="btn" type="submit">Search</button></form>
<div class="suggest" role="listbox"></div></div>"#,
        q = escape(query),
        focus = if hotkey { "autofocus" } else { "" }
    )
}

fn footer() -> String {
    r#"<footer class="wrap"><span>XIRO Search · independent index, no third-party engines</span>
<a href="/about">About the index</a><a href="/api/stats">Index API</a>
<a href="/robots.txt">robots.txt</a><span>Queries stay on this machine.</span></footer>
<script>SCRIPT</script></body></html>"#
        .replace("SCRIPT", SCRIPT)
}

pub fn home(stats: &Stats, recent: &[(String, i64)]) -> String {
    let chips = if recent.is_empty() {
        ["how browsers work", "rust ownership", "sqlite full text search", "webview2"]
            .iter()
            .map(|q| format!("<a class=\"chip\" href=\"/search?q={}\">{}</a>", urlencode(q), escape(q)))
            .collect::<Vec<_>>()
            .join("")
    } else {
        recent
            .iter()
            .take(8)
            .map(|(q, _)| {
                format!(
                    "<a class=\"chip\" href=\"/search?q={}\">{}</a>",
                    urlencode(q),
                    escape(&q.chars().take(40).collect::<String>())
                )
            })
            .collect::<Vec<_>>()
            .join("")
    };
    let last = stats
        .last_crawl
        .map(|ts| format!("Last crawl: <b>{}</b>.", human_date(ts)))
        .unwrap_or_else(|| "No crawl has run yet.".to_string());
    let body = format!(
        "{head}<div class=\"wrap\"><div class=\"hero\">
<div class=\"logo\"><span class=\"mark\"><img src=\"/favicon?u=xiro\" alt=\"\" width=\"46\" height=\"46\"></span>XIRO<span class=\"accent\">SEARCH</span></div>
<div class=\"tag\">An independent index of the open web — crawled, extracted and ranked here.</div>
{searchbox}
<div class=\"chips\">{chips}</div>
<div class=\"coverage\"><b>{docs}</b> pages from <b>{hosts}</b> sites · <b>{words}</b> words indexed ·
<b>{links}</b> links mapped · {last}<br>No Google, Bing, Brave or DuckDuckGo behind this box:
every result comes from XIRO's own crawler and index.</div>
</div>{footer}</div>",
        footer = footer(),
        head = head("XIRO Search", "XIRO Search — the independent search engine built into XIRO Browser."),
        searchbox = searchbox("", true),
        chips = chips,
        docs = number(stats.documents),
        hosts = number(stats.hosts),
        words = number(stats.words),
        links = number(stats.links),
        last = last
    );
    body
}

fn type_link(query: &str, kind: &str, current: &str, label: &str) -> String {
    format!(
        "<a class=\"{cls}\" href=\"/search?q={q}&type={k}\">{label}</a>",
        cls = if kind == current { "on" } else { "" },
        q = urlencode(query),
        k = kind,
        label = label
    )
}

fn web_status_text(section: &WebSection) -> String {
    use crate::providers::ProviderState;
    let detail = section
        .detail
        .as_deref()
        .map(|d| format!(" <span class=\"muted\">({})</span>", escape(d)))
        .unwrap_or_default();
    let deduped = if section.duplicates_removed > 0 {
        format!(
            " {} duplicate(s) already in the index were removed.",
            section.duplicates_removed
        )
    } else {
        String::new()
    };
    let status = match section.state {
        ProviderState::Ok if section.cached => "Web results served from a 90-second cache.",
        // Naming the engines is the honest version of "from the web": it says
        // whose index these rows came from, and it shows when several answered.
        ProviderState::Ok if !section.engines.is_empty() => {
            return format!(
                "Web results came from {} over the configured provider.{}{}",
                list_of(&section.engines),
                detail,
                deduped
            );
        }
        ProviderState::Ok => "Web results came from the configured web provider.",
        ProviderState::Empty => "The web provider answered with no results for this query.",
        ProviderState::Timeout => {
            "The web provider did not answer in time; showing XIRO's own results only."
        }
        ProviderState::Failed => {
            "The web provider could not be used; showing XIRO's own results only."
        }
        ProviderState::NotConfigured => {
            "These results come from the XIRO index. Web results are not enabled on this installation."
        }
        ProviderState::Paused => {
            "The web provider is paused after repeated failures; XIRO answered from its own index."
        }
        ProviderState::Pending => "Searching the web for more results…",
    };
    format!("{status}{detail}{deduped}")
}

/// "bing", "bing and wikipedia", "bing, google cse and yandex".
fn list_of(items: &[String]) -> String {
    match items.len() {
        0 => String::new(),
        1 => items[0].clone(),
        2 => format!("{} and {}", items[0], items[1]),
        _ => format!(
            "{} and {}",
            items[..items.len() - 1].join(", "),
            items[items.len() - 1]
        ),
    }
}

/// The web half of a result page, as one self-contained block.
///
/// Used three ways: inline when the answer was already cached or when no
/// provider is configured, as an empty placeholder that `/api/web` fills in,
/// and as the fragment `/api/web` returns. One builder, so all three look and
/// read the same.
pub fn web_section_html(section: &WebSection) -> String {
    use crate::providers::ProviderState;
    let mut out = String::from("<div class=\"webwrap\">");
    if matches!(section.state, ProviderState::Pending) {
        // Nothing is claimed here and nothing spins forever: the block is
        // replaced as soon as the provider answers, or says it could not.
        out.push_str(
            "<div class=\"webhead\"><h2>From the web</h2>\
<span class=\"webtag\">not from XIRO's index</span></div>\
<p class=\"webstatus pending\">Searching the web for more results…</p></div>",
        );
        return out;
    }
    if !section.results.is_empty() {
        out.push_str(
            "<div class=\"webhead\"><h2>From the web</h2>\
<span class=\"webtag\">not from XIRO's index</span></div><div class=\"webresults\">",
        );
        for item in &section.results {
            let host = url::Url::parse(&item.url)
                .ok()
                .and_then(|u| u.host_str().map(|h| h.to_string()))
                .unwrap_or_default();
            let snippet = if item.snippet.is_empty() {
                // Nothing is invented to fill the gap.
                String::new()
            } else {
                format!("<p class=\"desc\">{}</p>", escape(&item.snippet))
            };
            out.push_str(&format!(
                r#"<article class="result webb">
<div class="site"><img src="/favicon?u={url}" alt="" loading="lazy" width="18" height="18">
<span>{host}</span><span class="badge web">web · {engine}</span></div>
<h3><a href="{url}">{title}</a></h3>
{snippet}
</article>"#,
                url = escape(&item.url),
                host = escape(&host),
                engine = escape(&item.engine),
                title = escape(&item.title),
                snippet = snippet
            ));
        }
        out.push_str("</div>");
    }
    out.push_str(&format!(
        "<p class=\"webstatus\">{}</p></div>",
        web_status_text(section)
    ));
    out
}

pub fn results_page(
    response: &SearchResponse,
    kind: &str,
    web: Option<&crate::hybrid::WebSection>,
) -> String {
    let q = &response.query;
    let mut items = String::new();

    if response.results.is_empty() {
        // An empty answer is honest, but it must not be a dead end: the same query is
        // offered to public engines the user can pick, clearly marked as leaving XIRO.
        let elsewhere = format!(
            "<p class=\"small\">Or run the same search on \
<a href=\"https://duckduckgo.com/?q={q}\">DuckDuckGo</a>, \
<a href=\"https://www.google.com/search?q={q}\">Google</a>, \
<a href=\"https://search.brave.com/search?q={q}\">Brave</a> or \
<a href=\"https://www.bing.com/search?q={q}\">Bing</a> — this leaves the XIRO index.</p>",
            q = urlencode(q)
        );
        items.push_str(&format!(
            "<div class=\"empty\"><p>No page in the XIRO index matches <b>{}</b>.</p>\
<p class=\"small\">The index currently holds {} pages. XIRO never pads a page with results from \
another search engine — add the site to a crawl instead.</p>{}</div>",
            escape(q),
            number(response.total.max(0)),
            elsewhere
        ));
    } else if kind == "images" || kind == "videos" {
        items.push_str("<div class=\"cards\">");
        for hit in &response.results {
            let media = hit.image.clone().or_else(|| hit.video.clone()).unwrap_or_default();
            let thumb = if media.is_empty() {
                String::from("<div class=\"card\"></div>")
            } else {
                format!(
                    "<a class=\"card\" href=\"{url}\"><img src=\"{media}\" alt=\"{alt}\" loading=\"lazy\">\
<div class=\"body\"><div class=\"t\">{title}</div><div class=\"d\">{host}</div></div></a>",
                    url = escape(&hit.url),
                    media = escape(&media),
                    alt = escape(&hit.title),
                    title = escape(&hit.title),
                    host = escape(&hit.host)
                )
            };
            items.push_str(&thumb);
        }
        items.push_str("</div>");
    } else {
        if response.intent == "navigational" {
            items.push_str(&format!(
                "<p class=\"intent\">Official site first for <b>{}</b>. \
Pages that only mention it are left out of a navigational result.</p>",
                escape(&response.query)
            ));
        }
        for hit in &response.results {
            if hit.source == "registry" {
                // An official address, not a crawled page: no word count, no
                // date, no snippet built from content XIRO has never read.
                let state = if hit.indexed {
                    "official address · XIRO also has pages from this site"
                } else {
                    "official address · XIRO has no crawled pages for this site"
                };
                items.push_str(&format!(
                    r#"<article class="result official">
<div class="site"><img src="/favicon?u={url}" alt="" loading="lazy" width="20" height="20">
<span>{host}</span><span class="badge official">official site</span></div>
<h3><a href="{url}">{title}</a></h3>
<p class="desc">{desc}</p>
<div class="meta"><span>{state}</span></div>
</article>"#,
                    url = escape(&hit.url),
                    host = escape(&hit.host),
                    title = escape(&hit.title),
                    desc = escape(&hit.description),
                    state = state
                ));
                continue;
            }
            let date = hit
                .published_at
                .map(|ts| format!("<span>{}</span>", human_date(ts)))
                .unwrap_or_default();
            let kind_badge = match hit.kind.as_str() {
                "news" => "<span class=\"badge hot\">article</span>".to_string(),
                "video" => "<span class=\"badge\">video</span>".to_string(),
                "image" => "<span class=\"badge\">gallery</span>".to_string(),
                _ => String::new(),
            };
            items.push_str(&format!(
                r#"<article class="result">
<div class="site"><img src="/favicon?u={url}" alt="" loading="lazy" width="18" height="18">
<span>{crumb}</span>{kind_badge}</div>
<h3><a href="{url}">{title}</a></h3>
<p class="desc">{desc}</p>
<div class="meta">{date}<span>{words} words</span><span>{host}</span></div>
</article>"#,
                url = escape(&hit.url),
                crumb = escape(&hit.breadcrumb),
                title = escape(&hit.title),
                desc = hit.description,
                date = date,
                words = hit.words,
                host = escape(&hit.host),
                kind_badge = kind_badge
            ));
        }
    }

    // External results, in their own block with their own attribution. They are
    // never mixed into the crawled list: a reader can always tell which half of
    // the page came from XIRO's crawler.
    //
    // A page that answered almost nothing from the index leads with the web
    // block instead of making people scroll past an empty list.
    let (mut web_top, mut web_section) = match web {
        None => (String::new(), String::new()),
        Some(section) => {
            let block = web_section_html(section);
            use crate::providers::ProviderState;
            let local_count = response.results.len();
            let has_web = !section.results.is_empty();
            // A pending section is a placeholder that gets filled in by script;
            // it belongs where the results would have been.
            // The web block leads when the index has little to say — fewer than
            // three results, or a result set that only matched after relaxing
            // the query. A weak answer first is worse than an honest one second.
            //
            // Never for a navigational query: when the person typed a
            // destination, the official address is the answer and nothing may
            // be placed above it.
            let navigational = response.intent == "navigational";
            let thin_index = !navigational && (local_count < 3 || response.relaxed);
            let lead = (has_web || section.state == ProviderState::Pending) && thin_index;
            if lead {
                (block, String::new())
            } else {
                (String::new(), block)
            }
        }
    };

    // A pending web block is announced before it arrives, so the count line
    // never implies the index is the only source when it is not.
    // A pending web block is announced before it arrives, so the count line
    // never implies the index is the only source when it is not.
    let web_pending = matches!(
        web.map(|section| section.state),
        Some(crate::providers::ProviderState::Pending)
    );

    // A pending block is a placeholder: mark it so the loader below can find it
    // and ask for the web half once the page is already on screen.
    if web_pending {
        let tag = format!(
            "<div class=\"webwrap\" id=\"xiro-web\" data-q=\"{}\">",
            escape(q)
        );
        web_top = web_top.replacen("<div class=\"webwrap\">", &tag, 1);
        web_section = web_section.replacen("<div class=\"webwrap\">", &tag, 1);
    }
    let web_loader = if web_pending {
        r#"<script>
(function(){
  var el = document.getElementById('xiro-web');
  if(!el || !window.fetch){ return; }
  var q = el.getAttribute('data-q') || '';
  var done = false;
  // Slow is not the same as broken: say so once, then keep waiting.
  var slow = setTimeout(function(){
    if(done || !el){ return; }
    var line = el.querySelector('.webstatus');
    if(line){ line.textContent = 'The web provider is taking longer than usual…'; }
  }, 1500);
  function finish(html){
    done = true; clearTimeout(slow);
    if(!el){ return; }
    if(!html){ el.parentNode.removeChild(el); return; }
    var box = document.createElement('div');
    box.innerHTML = html;
    if(box.firstElementChild){ el.parentNode.replaceChild(box.firstElementChild, el); }
    else { el.parentNode.removeChild(el); }
    // The count line promised web results below. If none arrived, take the
    // promise back instead of leaving it standing.
    if(!document.querySelector('.webb')){
      var note = document.querySelector('.webnote');
      if(note){ note.parentNode.removeChild(note); }
    }
  }
  fetch('/api/web?q=' + encodeURIComponent(q), {headers: {'Accept': 'text/html'}})
    .then(function(r){ if(!r.ok){ throw new Error(String(r.status)); } return r.text(); })
    .then(finish)
    .catch(function(){
      done = true; clearTimeout(slow);
      if(!el){ return; }
      el.innerHTML = '<div class="webhead"><h2>From the web</h2>' +
        '<span class="webtag">not from the XIRO index</span></div>' +
        '<p class="webstatus">The web provider could not be reached. ' +
        'The XIRO results above are complete.</p>';
    });
})();
</script>"#
            .to_string()
    } else {
        String::new()
    };

    let mut pager = String::new();
    if response.pages > 1 {
        let link = |page: usize| {
            format!(
                "<a href=\"/search?q={q}&type={k}&page={p}\">{p}</a>",
                q = urlencode(q),
                k = kind,
                p = page
            )
        };
        if response.page > 1 {
            pager.push_str(&link(response.page - 1).replace(&format!(">{}</a>", response.page - 1), ">‹ Prev</a>"));
        }
        let start = response.page.saturating_sub(3).max(1);
        let end = (start + 6).min(response.pages);
        for page in start..=end {
            if page == response.page {
                pager.push_str(&format!("<span class=\"current\">{page}</span>"));
            } else {
                pager.push_str(&link(page));
            }
        }
        if response.page < response.pages {
            pager.push_str(&link(response.page + 1).replace(&format!(">{}</a>", response.page + 1), ">Next ›</a>"));
        }
        pager = format!("<div class=\"pager\">{pager}</div>");
    }

    let related = if response.related.is_empty() {
        String::new()
    } else {
        format!(
            "<div class=\"related\"><h4>Related searches</h4><div class=\"chips\">{}</div></div>",
            response
                .related
                .iter()
                .map(|r| format!(
                    "<a class=\"chip\" href=\"/search?q={}\">{}</a>",
                    urlencode(r),
                    escape(r)
                ))
                .collect::<Vec<_>>()
                .join("")
        )
    };

    let corrected = response
        .corrected
        .as_ref()
        .map(|c| {
            let lead = if response.total == 0 {
                "No page in the XIRO index matches what you typed."
            } else {
                "Searching instead for the spelling XIRO knows:"
            };
            format!(
                "<p class=\"didyou\">{lead} Did you mean <a href=\"/search?q={}\">{}</a>?</p>",
                urlencode(c),
                escape(c)
            )
        })
        .unwrap_or_default();

    let relaxed_note = if response.relaxed {
        "<span class=\"badge\">relaxed match</span>".to_string()
    } else {
        String::new()
    };

    // On the page path the index results and the web block are counted
    // separately; they are never merged into one list.
    let external = response
        .results
        .iter()
        .filter(|r| r.source == "web")
        .count()
        + web.map(|section| section.results.len()).unwrap_or(0);
    let local_shown = response.results.len().saturating_sub(
        response
            .results
            .iter()
            .filter(|r| r.source == "web")
            .count(),
    );
    let web_note = if web_pending {
        " <span class=\"muted webnote\">· web results below</span>"
    } else {
        ""
    };
    let count_line = if external > 0 {
        format!(
            "{local} result{s1} from the XIRO index and {web} from the web ({ms} ms)",
            local = number(local_shown as i64),
            s1 = if local_shown == 1 { "" } else { "s" },
            web = number(external as i64),
            ms = response.elapsed_ms
        )
    } else if response.total > 0 {
        format!(
            "About <b>{}</b> result{s} from the XIRO index ({q} searched in {ms} ms){note}",
            number(response.total),
            s = if response.total == 1 { "" } else { "s" },
            q = "the index",
            ms = response.elapsed_ms,
            note = web_note
        )
    } else {
        format!("No results in the XIRO index{web_note}")
    };

    // The index covers what has been crawled, so the same words are always one
    // click away on a public engine. It sits above the results, not instead of them.
    let web_bar = format!(
        "<div class=\"webbar\"><span>Search the web for the same words:</span> \
<a href=\"https://duckduckgo.com/?q={q}\">DuckDuckGo</a>\
<a href=\"https://www.google.com/search?q={q}\">Google</a>\
<a href=\"https://search.brave.com/search?q={q}\">Brave</a>\
<a href=\"https://www.bing.com/search?q={q}\">Bing</a></div>",
        q = urlencode(q)
    );

    format!(
        "{head}<div class=\"wrap\"><header class=\"top\">{brand}<nav class=\"tabs\">{all}{img}{vid}{news}</nav></header>
<div class=\"kbar\">{box}</div>
<div class=\"filters\">{f_all}{f_news}{f_images}{f_videos}</div>
<div class=\"statsline\">{count}{relaxed}<span class=\"badge\">own index</span></div>
{web}{corrected}{web_top}{items}{web_section}{pager}{related}{web_loader}<footer class=\"footerinner\"></footer></div>{footer}",
        head = head(
            &format!("{q} — XIRO Search"),
            &format!("XIRO Search results for {q}")
        ),
        brand = BRAND,
        all = type_link(q, "all", kind, "All"),
        img = type_link(q, "images", kind, "Images"),
        vid = type_link(q, "videos", kind, "Videos"),
        news = type_link(q, "news", kind, "News"),
        box = searchbox(q, false),
        f_all = type_link(q, "all", kind, "Everything"),
        f_news = type_link(q, "news", kind, "Articles & news"),
        f_images = type_link(q, "images", kind, "With images"),
        f_videos = type_link(q, "videos", kind, "Video pages"),
        count = count_line,
        web = web_bar,
        web_loader = web_loader,
        web_top = web_top,
        web_section = web_section,
        relaxed = relaxed_note,
        corrected = corrected,
        items = items,
        pager = pager,
        related = related,
        footer = footer()
    )
}

pub fn about(stats: &Stats, hosts: &[(String, i64)]) -> String {
    let host_rows = hosts
        .iter()
        .take(40)
        .map(|(h, n)| {
            format!(
                "<tr><td>{}</td><td style=\"text-align:right\">{}</td></tr>",
                escape(h),
                number(*n)
            )
        })
        .collect::<Vec<_>>()
        .join("");
    format!(
        "{head}<div class=\"wrap\"><header class=\"top\">{brand}<nav class=\"tabs\">
<a href=\"/search?q=browser\">Search</a></nav></header>
<main class=\"results\"><h1 style=\"font-size:26px\">About the XIRO index</h1>
<p style=\"color:#b6b6c2;line-height:1.7;max-width:720px\">XIRO Search is a self-hosted engine:
a breadth-first crawler fetches pages it is allowed to fetch, extracts the readable text, headings,
links, metadata and media, stores them in SQLite with an FTS5 inverted index, and ranks matches with
BM25 plus field, host and freshness signals. There is no upstream search API — when the index has no
match, the page says so instead of forwarding the query.</p>
<table style=\"width:100%;border-collapse:collapse;margin:22px 0;font-size:14px\">
<tr><td style=\"padding:8px 0;color:#9a9aa6\">Documents</td><td style=\"text-align:right\">{docs}</td></tr>
<tr><td style=\"padding:8px 0;color:#9a9aa6\">Sites</td><td style=\"text-align:right\">{sites}</td></tr>
<tr><td style=\"padding:8px 0;color:#9a9aa6\">Words indexed</td><td style=\"text-align:right\">{words}</td></tr>
<tr><td style=\"padding:8px 0;color:#9a9aa6\">Links mapped</td><td style=\"text-align:right\">{links}</td></tr>
<tr><td style=\"padding:8px 0;color:#9a9aa6\">Articles with a date</td><td style=\"text-align:right\">{news}</td></tr>
</table>
<h2 style=\"font-size:18px;margin-top:28px\">Crawl policy</h2>
<ul style=\"color:#b6b6c2;line-height:1.8;font-size:14px\">
<li>robots.txt is fetched and obeyed for every host, including <code>Crawl-delay</code>.</li>
<li>One request per second per host by default; the user agent is <code>XiroSearchBot/0.1</code>.</li>
<li><code>noindex</code> pages are not stored; <code>nofollow</code> pages are not followed.</li>
<li>Queries, spelling corrections and suggestions never leave this machine.</li>
</ul>
<h2 style=\"font-size:18px;margin-top:28px\">Pages per host</h2>
<table style=\"width:100%;border-collapse:collapse;font-size:14px\">{rows}</table>
</main></div>{footer}",
        head = head("About — XIRO Search", "How the XIRO Search index is built and what it covers."),
        brand = BRAND,
        docs = number(stats.documents),
        sites = number(stats.hosts),
        words = number(stats.words),
        links = number(stats.links),
        news = number(stats.news_pages),
        rows = host_rows,
        footer = footer()
    )
}

pub fn error_page(code: u16, message: &str) -> String {
    format!(
        "{head}<div class=\"wrap\"><div class=\"hero\"><div class=\"logo\">XIRO<span class=\"accent\">SEARCH</span></div>
<div class=\"tag\">{msg}</div><p class=\"small\">HTTP {code}</p>
<a class=\"btn ghost\" href=\"/\">Back to search</a></div>{footer}</div>",
        head = head("XIRO Search", "XIRO Search"),
        msg = escape(message),
        code = code,
        footer = footer()
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hybrid::WebSection;
    use crate::providers::WebResult;
    use crate::providers::ProviderState;

    fn section(state: ProviderState, results: Vec<WebResult>) -> WebSection {
        WebSection {
            provider: "searxng".to_string(),
            state,
            took_ms: 12.0,
            detail: None,
            results,
            duplicates_removed: 0,
            cached: false,
            engines: Vec::new(),
        }
    }

    fn row(url: &str, title: &str, snippet: &str, engine: &str) -> WebResult {
        WebResult {
            url: url.to_string(),
            title: title.to_string(),
            snippet: snippet.to_string(),
            engine: engine.to_string(),
            rank: 1,
        }
    }

    #[test]
    fn a_pending_block_promises_nothing_and_shows_no_result() {
        let html = web_section_html(&section(ProviderState::Pending, Vec::new()));
        assert!(html.contains("Searching the web"));
        assert!(html.contains("webstatus pending"));
        assert!(!html.contains("<article"), "no results before the provider answers");
        assert!(!html.contains("result(s)"));
    }

    #[test]
    fn an_unconfigured_provider_says_so_plainly() {
        let html = web_section_html(&section(ProviderState::NotConfigured, Vec::new()));
        assert!(html.contains("not enabled on this installation"));
        // The configured service is not named to the reader.
        assert!(!html.contains("SearXNG"));
    }

    #[test]
    fn external_results_carry_their_source_and_are_marked_external() {
        let html = web_section_html(&section(
            ProviderState::Ok,
            vec![row("https://example.org/a", "A page", "A snippet.", "bing")],
        ));
        assert!(html.contains("From the web"));
        assert!(html.contains("not from XIRO&#39;s index") || html.contains("not from XIRO's index"));
        assert!(html.contains("web · bing"));
        assert!(html.contains("A snippet."));
    }

    #[test]
    fn an_empty_snippet_stays_empty_instead_of_being_filled_in() {
        let html = web_section_html(&section(
            ProviderState::Ok,
            vec![row("https://example.org/a", "A page", "", "bing")],
        ));
        assert!(!html.contains("class=\"desc\""));
    }

    #[test]
    fn titles_from_the_web_are_escaped() {
        let html = web_section_html(&section(
            ProviderState::Ok,
            vec![row(
                "https://example.org/?a=1&b=2",
                "<script>alert(1)</script>",
                "",
                "bing",
            )],
        ));
        assert!(!html.contains("<script>alert"));
        assert!(html.contains("&lt;script&gt;"));
        assert!(html.contains("a=1&amp;b=2"));
    }

    #[test]
    fn a_timeout_is_explained_rather_than_hidden() {
        let html = web_section_html(&section(ProviderState::Timeout, Vec::new()));
        assert!(html.contains("did not answer in time"));
    }

    fn response_with(intent: &str, results: Vec<crate::search::SearchResult>, relaxed: bool) -> SearchResponse {
        SearchResponse {
            query: "roblox".to_string(),
            total: results.len() as i64,
            page: 1,
            per_page: 10,
            pages: 1,
            elapsed_ms: 1.4,
            corrected: None,
            relaxed,
            results,
            related: Vec::new(),
            took_candidates: 0,
            intent: intent.to_string(),
            provider: None,
        }
    }

    fn official_card() -> crate::search::SearchResult {
        crate::search::SearchResult {
            rank: 1,
            id: -1,
            url: "https://www.roblox.com/".to_string(),
            title: "Roblox".to_string(),
            host: "roblox.com".to_string(),
            breadcrumb: "roblox.com".to_string(),
            description: "Game platform and creation tool.".to_string(),
            kind: "registry".to_string(),
            image: None,
            video: None,
            published_at: None,
            words: 0,
            score: 0.0,
            matched_terms: 0,
            source: "registry".to_string(),
            indexed: false,
            engine: None,
        }
    }

    fn indexed_row(url: &str) -> crate::search::SearchResult {
        let mut row = official_card();
        row.kind = "index".to_string();
        row.source = "index".to_string();
        row.url = url.to_string();
        row.indexed = true;
        row
    }

    #[test]
    fn a_navigational_query_keeps_the_official_card_above_the_web_block() {
        // Two results only — thin enough that a non-navigational query would
        // lead with the web — but the person named a destination, so the
        // official address must stay first.
        let response = response_with(
            "navigational",
            vec![official_card(), indexed_row("https://www.roblox.com/games")],
            false,
        );
        let web = section(
            ProviderState::Ok,
            vec![
                row("https://www.roblox.com/login", "Log in to Roblox", "", "bing"),
                row("https://play.google.com/store/apps/details?id=com.roblox", "Roblox - Google Play", "", "bing"),
                row("https://about.roblox.com/", "About Roblox", "", "bing"),
            ],
        );
        let html = results_page(&response, "all", Some(&web));
        let card = html.find("official site").expect("the card is rendered");
        let block = html.find("From the web").expect("the block is rendered");
        assert!(card < block, "the web block was placed above the official card");
    }

    #[test]
    fn a_thin_informational_query_leads_with_the_web_block() {
        let response = response_with(
            "informational",
            vec![indexed_row("https://example.org/a")],
            false,
        );
        let web = section(
            ProviderState::Ok,
            vec![row("https://en.wikipedia.org/wiki/Roblox", "Roblox - Wikipedia", "", "bing")],
        );
        let html = results_page(&response, "all", Some(&web));
        let block = html.find("From the web").expect("the block is rendered");
        let first_index_row = html.find("https://example.org/a").expect("the row is rendered");
        assert!(
            block < first_index_row,
            "a one-result non-navigational answer should show the web block first"
        );
    }
}
