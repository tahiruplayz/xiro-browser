# SearXNG for XIRO Search

Two files:

* `settings.yml` — enables the JSON API (`search.formats: [html, json]`), which
  stock SearXNG leaves off, and turns the rate limiter off for a private install.
* `docker-compose.yml` — runs the instance on `127.0.0.1:8080` with a 512 MB cap.

```bash
docker compose up -d
curl -s 'http://127.0.0.1:8080/search?q=rust&format=json' | head -c 120
xiro-search serve --db index.db --searxng http://127.0.0.1:8080
```

Read `docs/XIRO_SEARXNG.md` before putting this on the internet: the limiter
matters there, and a public instance is a different threat model.
