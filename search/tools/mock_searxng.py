#!/usr/bin/env python3
"""A stand-in SearXNG instance, for testing XIRO's web layer without the internet.

It speaks the documented JSON API (`GET /search?q=…&format=json`) and can be put
into the failure modes real instances show, by choosing the path prefix:

    /ok     200 application/json, hand-written canonical URLs
    /flaky  like /ok, but 1 in 6 requests is a 403 and some answers are slow
    /html   200 text/html — the anti-bot page
    /403    403 text/html — JSON disabled (the default SearXNG config)
    /429    429 — the limiter, for non-browser traffic
    /slow   sleeps 10 s before answering
    /empty  200 application/json with no results
    /recover  the first three requests fail, then it works: exercises the breaker

Usage:
    python3 tools/mock_searxng.py --port 8899
    xiro-search serve --searxng http://127.0.0.1:8899/ok
    xiro-search eval --file eval/web_queries.tsv --searxng http://127.0.0.1:8899/ok

The URL table below is written from general knowledge of where each query
should land. It is deliberately *not* derived from eval/web_queries.tsv's
expected column: this is a fake engine, so the numbers it produces are a test of
the plumbing, never a claim about ranking quality against the real web.
"""

import argparse
import json
import random
import time
import urllib.parse
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

# query fragment -> [(url, title, snippet, engine)]
KNOWN = {
    "roblox": [("https://www.roblox.com/", "Roblox", "Imagine, create and play together.", "bing")],
    "minecraft": [
        ("https://www.minecraft.net/", "Minecraft", "Official Minecraft site.", "bing"),
        ("https://www.minecraft.net/en-us/download", "Download Minecraft", "Get the game.", "bing"),
    ],
    "minecraft pvp": [("https://www.minecraft.net/", "Minecraft", "Official site.", "bing")],
    "lunar": [("https://www.lunarclient.com/", "Lunar Client", "Minecraft client.", "bing")],
    "google maps": [("https://maps.google.com/", "Google Maps", "Find local businesses and directions.", "google")],
    "maps": [("https://maps.google.com/", "Google Maps", "Find local businesses and directions.", "google")],
    "youtube music": [("https://music.youtube.com/", "YouTube Music", "A music streaming service.", "google")],
    "youtube": [
        ("https://www.youtube.com/", "YouTube", "Enjoy the videos and music you love.", "google"),
        ("https://m.youtube.com/", "YouTube Mobile", "YouTube on your phone.", "google"),
    ],
    "github": [
        ("https://github.com/", "GitHub", "Where the world builds software.", "bing"),
        ("https://github.com/features/actions", "GitHub Actions", "Automate your workflow.", "duckduckgo"),
    ],
    "google": [("https://www.google.com/", "Google", "Search the world's information.", "google")],
    "gmail": [("https://mail.google.com/", "Gmail", "Free email from Google.", "google")],
    "reddit": [("https://www.reddit.com/", "Reddit", "The front page of the internet.", "bing")],
    "wikipedia": [("https://www.wikipedia.org/", "Wikipedia", "The free encyclopedia.", "wikipedia")],
    "facebook": [("https://www.facebook.com/", "Facebook", "Log in to Facebook.", "bing")],
    "instagram": [("https://www.instagram.com/", "Instagram", "Photos and short videos.", "bing")],
    "netflix": [("https://www.netflix.com/", "Netflix", "Watch films and series online.", "google")],
    "amazon": [("https://www.amazon.com/", "Amazon", "Online shopping.", "google")],
    "whatsapp": [("https://www.whatsapp.com/", "WhatsApp", "Simple, reliable messaging.", "bing")],
    "chatgpt": [("https://chatgpt.com/", "ChatGPT", "An AI assistant.", "bing")],
    "openai": [("https://openai.com/", "OpenAI", "AI research and deployment.", "bing")],
    "stack overflow": [("https://stackoverflow.com/", "Stack Overflow", "Where developers learn.", "bing")],
    "stackoverflow": [("https://stackoverflow.com/", "Stack Overflow", "Where developers learn.", "bing")],
    "linkedin": [("https://www.linkedin.com/", "LinkedIn", "Professional network.", "bing")],
    "microsoft": [("https://www.microsoft.com/", "Microsoft", "Software and cloud services.", "bing")],
    "apple": [("https://www.apple.com/", "Apple", "iPhone, Mac and more.", "bing")],
    "spotify": [("https://open.spotify.com/", "Spotify", "Music for everyone.", "bing")],
    "twitch": [("https://www.twitch.tv/", "Twitch", "Live streaming.", "bing")],
    "discord": [("https://discord.com/", "Discord", "Group chat that's fun.", "bing")],
    "pinterest": [("https://www.pinterest.com/", "Pinterest", "Visual discovery.", "bing")],
    "quora": [("https://www.quora.com/", "Quora", "A place to share knowledge.", "bing")],
    "notion": [("https://www.notion.so/", "Notion", "Notes, docs and wikis.", "bing")],
    "figma": [("https://www.figma.com/", "Figma", "Design together.", "bing")],
    "canva": [("https://www.canva.com/", "Canva", "Design anything.", "bing")],
    "dropbox": [("https://www.dropbox.com/", "Dropbox", "Cloud storage.", "bing")],
    "slack": [("https://slack.com/", "Slack", "Where work happens.", "bing")],
    "zoom": [("https://zoom.us/", "Zoom", "Video meetings.", "bing")],
    "telegram": [("https://telegram.org/", "Telegram", "Fast, secure messaging.", "bing")],
    "twitter": [("https://x.com/", "X", "What's happening now.", "bing")],
    "tumblr": [("https://www.tumblr.com/", "Tumblr", "Blogs and fandoms.", "bing")],
    "bing": [("https://www.bing.com/", "Bing", "Search engine.", "bing")],
    "duckduckgo": [("https://duckduckgo.com/", "DuckDuckGo", "Private search.", "duckduckgo")],
    "yahoo": [("https://www.yahoo.com/", "Yahoo", "News and mail.", "bing")],
    "yandex": [("https://yandex.com/", "Yandex", "Search and services.", "yandex")],
    "daraz": [("https://www.daraz.pk/", "Daraz Pakistan", "Online shopping in Pakistan.", "bing")],
    "olx": [("https://www.olx.com.pk/", "OLX Pakistan", "Buy and sell locally.", "bing")],
    "jazz": [("https://www.jazz.com.pk/", "Jazz", "Pakistan's mobile network.", "bing")],
    "jazzcash": [("https://www.jazzcash.com.pk/", "JazzCash", "Mobile wallet.", "bing")],
    "zong": [("https://www.zong.com.pk/", "Zong 4G", "Pakistan mobile network.", "bing")],
    "ufone": [("https://www.ufone.com/", "Ufone", "Prepaid and postpaid.", "bing")],
    "telenor": [("https://www.telenor.com.pk/", "Telenor Pakistan", "Mobile network.", "bing")],
    "easypaisa": [("https://easypaisa.com.pk/", "Easypaisa", "Mobile banking.", "bing")],
    "hbl": [("https://www.hbl.com/", "HBL", "Habib Bank Limited.", "bing")],
    "meezan": [("https://www.meezanbank.com/", "Meezan Bank", "Islamic banking in Pakistan.", "bing")],
    "nadra": [("https://www.nadra.gov.pk/", "NADRA", "Identity and registration authority.", "bing")],
    "pta": [("https://www.pta.gov.pk/", "PTA", "Pakistan Telecommunication Authority.", "bing")],
    "hec": [("https://www.hec.gov.pk/", "HEC", "Higher Education Commission.", "bing")],
    "aiou": [("https://www.aiou.edu.pk/", "Allama Iqbal Open University", "Distance learning.", "bing")],
    "nust": [("https://nust.edu.pk/", "NUST", "National University of Sciences and Technology.", "bing")],
    "lums": [("https://lums.edu.pk/", "LUMS", "Lahore University of Management Sciences.", "bing")],
    "fast": [("https://www.nu.edu.pk/", "FAST-NUCES", "National University of Computer and Emerging Sciences.", "bing")],
    "punjab university": [("https://pu.edu.pk/", "University of the Punjab", "Lahore.", "bing")],
    "gc university": [("https://gcu.edu.pk/", "GC University Lahore", "Government College University.", "bing")],
    "bise lahore": [("https://www.biselahore.com/", "BISE Lahore", "Board of Intermediate and Secondary Education.", "bing")],
    "fbr": [("https://www.fbr.gov.pk/", "FBR", "Federal Board of Revenue.", "bing")],
    "punjab": [("https://punjab.gov.pk/", "Government of the Punjab", "Official portal.", "bing")],
    "railways": [("https://www.pakrail.gov.pk/", "Pakistan Railways", "Train timings and booking.", "bing")],
    "pia": [("https://www.piac.com.pk/", "PIA", "Pakistan International Airlines.", "bing")],
    "rust documentation": [("https://doc.rust-lang.org/book/", "The Rust Programming Language", "The official Rust book.", "bing")],
    "rust": [("https://www.rust-lang.org/", "Rust Programming Language", "A language empowering everyone.", "bing")],
    "python": [("https://docs.python.org/3/", "Python 3 Documentation", "Official Python docs.", "bing")],
    "javascript": [("https://developer.mozilla.org/en-US/docs/Web/JavaScript", "JavaScript | MDN", "MDN's JavaScript reference.", "bing")],
    "react": [("https://react.dev/", "React", "The library for web interfaces.", "bing")],
    "node": [("https://nodejs.org/", "Node.js", "JavaScript runtime.", "bing")],
    "typescript": [("https://www.typescriptlang.org/docs/", "TypeScript", "Typed JavaScript.", "bing")],
    "golang": [("https://go.dev/doc/", "Go Documentation", "The Go programming language.", "bing")],
    "django": [("https://docs.djangoproject.com/", "Django documentation", "The web framework for perfectionists.", "bing")],
    "numpy": [("https://numpy.org/doc/", "NumPy documentation", "Arrays and numerics.", "bing")],
    "pandas": [("https://pandas.pydata.org/docs/", "pandas documentation", "Data analysis in Python.", "bing")],
    "pytorch": [("https://pytorch.org/docs/", "PyTorch documentation", "Tensors and neural networks.", "bing")],
    "tensorflow": [("https://www.tensorflow.org/api_docs", "TensorFlow API", "Machine learning platform.", "bing")],
    "docker": [("https://docs.docker.com/", "Docker Docs", "Containers.", "bing")],
    "kubernetes": [("https://kubernetes.io/docs/", "Kubernetes Documentation", "Container orchestration.", "bing")],
    "git": [("https://git-scm.com/doc", "Git documentation", "Distributed version control.", "bing")],
    "npm": [("https://www.npmjs.com/", "npm", "The package registry.", "bing")],
    "crates": [("https://crates.io/", "crates.io", "The Rust package registry.", "bing")],
    "pypi": [("https://pypi.org/", "PyPI", "The Python package index.", "bing")],
    "tailwind": [("https://tailwindcss.com/docs", "Tailwind CSS docs", "Utility-first CSS.", "bing")],
    "vite": [("https://vitejs.dev/", "Vite", "Next generation frontend tooling.", "bing")],
    "nextjs": [("https://nextjs.org/docs", "Next.js docs", "The React framework.", "bing")],
    "next.js": [("https://nextjs.org/docs", "Next.js docs", "The React framework.", "bing")],
    "css grid": [("https://developer.mozilla.org/en-US/docs/Web/CSS/CSS_grid_layout", "CSS grid layout | MDN", "Two-dimensional layout.", "bing")],
    "regex": [("https://regex101.com/", "regex101", "Build, test and debug regex.", "bing")],
    "json": [("https://jsonformatter.org/", "JSON formatter", "Format and validate JSON.", "bing")],
    "vim": [("https://vim.rtorr.com/", "Vim cheatsheet", "Commands at a glance.", "bing")],
    "khan academy": [("https://www.khanacademy.org/", "Khan Academy", "Free lessons.", "bing")],
    "coursera": [("https://www.coursera.org/", "Coursera", "Online courses.", "bing")],
    "edx": [("https://www.edx.org/", "edX", "Courses from universities.", "bing")],
    "mit": [("https://ocw.mit.edu/", "MIT OpenCourseWare", "Free course materials.", "bing")],
    "duolingo": [("https://www.duolingo.com/", "Duolingo", "Learn a language.", "bing")],
    "ielts": [("https://www.ielts.org/", "IELTS", "The English test.", "bing")],
    "ppsc": [("https://www.ppsc.gop.pk/", "PPSC", "Punjab Public Service Commission.", "bing")],
    "nts": [("https://www.nts.org.pk/", "NTS", "National Testing Service.", "bing")],
    "sat": [("https://satsuite.collegeboard.org/sat", "SAT Suite", "College Board.", "bing")],
    "minecraft": [("https://www.minecraft.net/", "Minecraft", "Official site.", "bing")],
    "lunar client": [("https://www.lunarclient.com/", "Lunar Client", "Minecraft client.", "bing")],
    "wikipedia quantum": [("https://en.wikipedia.org/wiki/Quantum_computing", "Quantum computing", "From Wikipedia.", "wikipedia")],
    "quantum": [("https://en.wikipedia.org/wiki/Quantum_computing", "Quantum computing", "From Wikipedia.", "wikipedia")],
    "wifi": [("https://en.wikipedia.org/wiki/Wi-Fi", "Wi-Fi", "From Wikipedia.", "wikipedia")],
    "photosynthesis": [("https://en.wikipedia.org/wiki/Photosynthesis", "Photosynthesis", "From Wikipedia.", "wikipedia")],
    "github actions": [("https://docs.github.com/en/actions", "GitHub Actions documentation", "Automate workflows.", "bing")],
}

# Anything the table above does not know: a plausible encyclopedia-looking hit
# plus one vendor-neutral reference, still with real-looking URLs.
GENERIC = [
    ("https://en.wikipedia.org/wiki/{slug}", "{title} - Wikipedia", "Encyclopedia article.", "wikipedia"),
    ("https://www.britannica.com/search?query={q}", "{title} - Britannica", "Reference entry.", "bing"),
]


def build(query):
    needle = query.lower()
    for key in sorted(KNOWN, key=len, reverse=True):
        if key in needle:
            return [
                {"url": url, "title": title, "content": snippet, "engine": engine}
                for url, title, snippet, engine in KNOWN[key]
            ]
    slug = urllib.parse.quote(query.strip().replace(" ", "_"))
    title = query.strip().capitalize()
    return [
        {
            "url": url.format(slug=slug, title=title, q=urllib.parse.quote(query)),
            "title": title_fmt.format(slug=slug, title=title, q=urllib.parse.quote(query)),
            "content": snippet,
            "engine": engine,
        }
        for url, title_fmt, snippet, engine in GENERIC
    ]


# Requests seen by /recover, so the first few can fail and the rest succeed.
RECOVER_STATE = {"calls": 0}


class Handler(BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"
    server_version = "mock-searxng/1.0"

    def log_message(self, fmt, *args):  # quiet by default
        if self.server.verbose:
            print("%s - %s" % (self.address_string(), fmt % args), flush=True)

    def send(self, status, content_type, body):
        payload = body.encode("utf-8")
        self.send_response(status)
        self.send_header("Content-Type", content_type)
        self.send_header("Content-Length", str(len(payload)))
        self.end_headers()
        self.wfile.write(payload)

    def do_GET(self):
        parts = urllib.parse.urlsplit(self.path)
        segments = parts.path.strip("/").split("/")
        mode = segments[0] or "ok"
        if mode == "recover" and len(segments) > 1 and segments[1] == "reset":
            mode = "recover/reset"
        params = urllib.parse.parse_qs(parts.query)
        query = (params.get("q") or [""])[0]

        if mode == "slow":
            time.sleep(10)
            mode = "ok"
        if mode == "flaky":
            roll = random.random()
            if roll < 1 / 6:
                return self.send(403, "text/html", "<h1>403</h1>JSON format is disabled")
            if roll < 0.34:
                time.sleep(1.4)  # slow, but inside a 2.5 s budget
            mode = "ok"

        if mode == "recover/reset":
            RECOVER_STATE["calls"] = 0
            return self.send(200, "application/json", '{"reset": true}')

        if mode == "recover":
            RECOVER_STATE["calls"] += 1
            if RECOVER_STATE["calls"] <= 3:
                return self.send(500, "text/html", "<h1>500</h1>temporarily broken")
            mode = "ok"

        if mode == "html":
            return self.send(
                200,
                "text/html; charset=utf-8",
                "<html><body>Please enable JavaScript and complete the challenge.</body></html>",
            )
        if mode == "403":
            return self.send(403, "text/html", "<h1>403 Forbidden</h1>Format json is not allowed")
        if mode == "429":
            return self.send(429, "text/html", "Too Many Requests")
        if mode == "empty":
            return self.json({"query": query, "results": [], "number_of_results": 0})
        if mode != "ok":
            return self.send(404, "application/json", json.dumps({"error": "unknown mode"}))

        if params.get("format", [""])[0] != "json":
            # Exactly what a stock instance does: only `html` is enabled.
            return self.send(403, "text/html", "<h1>403</h1>Format html is allowed")
        results = build(query)
        return self.json(
            {
                "query": query,
                "number_of_results": len(results),
                "results": results,
                "unresponsive_engines": [],
            }
        )

    def json(self, payload):
        self.send(200, "application/json; charset=utf-8", json.dumps(payload))


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--port", type=int, default=8899)
    parser.add_argument("--host", default="127.0.0.1")
    parser.add_argument("--verbose", action="store_true")
    args = parser.parse_args()
    server = ThreadingHTTPServer((args.host, args.port), Handler)
    server.verbose = args.verbose
    print("mock searxng on http://%s:%d/{ok,flaky,html,403,429,slow,empty}" % (args.host, args.port), flush=True)
    server.serve_forever()


if __name__ == "__main__":
    main()
