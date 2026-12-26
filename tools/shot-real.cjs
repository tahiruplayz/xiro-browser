const { chromium } = require('/opt/playwright/node_modules/playwright');

// Screenshots of the result page against a *real* SearXNG instance, so the web
// half of the page is live web data rather than the mock used by the tests.
(async () => {
  const PORT = process.env.PORT || '8795';
  const shots = [
    ["real-youtube", "/search?q=youtube"],
    ["real-github", "/search?q=github"],
    ["real-reddit", "/search?q=reddit"],
    ["real-google", "/search?q=google"],
    ["real-wikipedia", "/search?q=wikipedia"],
    ["real-stackoverflow", "/search?q=stack%20overflow"],
    ["real-roblox", "/search?q=roblox"],
    ["real-minecraft", "/search?q=minecraft"],
    ["real-twitch", "/search?q=twitch"],
    ["real-discord", "/search?q=discord"],
    ["real-informational", "/search?q=how%20to%20use%20github%20actions"],
    ["real-typo", "/search?q=youtub"],
  ];
  const browser = await chromium.launch({ args: ['--no-sandbox'] });
  const page = await browser.newPage({ viewport: { width: 1280, height: 1000 }, deviceScaleFactor: 1.5 });
  for (const [name, path] of shots) {
    await page.goto("http://127.0.0.1:" + PORT + path, { waitUntil: "domcontentloaded" });
    await page
      .waitForFunction(() => {
        const el = document.getElementById('xiro-web');
        return !el || !el.querySelector('.webstatus.pending');
      }, { timeout: 20000 })
      .catch(() => console.log("  (still pending:", name, ")"));
    await page.waitForTimeout(200);
    await page.screenshot({
      path: `/home/user/xiro-browser/docs/screenshots/search-${name}.png`,
      fullPage: true,
    });
    const info = await page.evaluate(() => {
      const rows = [...document.querySelectorAll('.webb')].map(a => ({
        host: (a.querySelector('.site span') || {}).textContent || '',
        engine: (a.querySelector('.badge.web') || {}).textContent || '',
        title: (a.querySelector('h3') || {}).textContent || '',
        href: (a.querySelector('h3 a') || {}).href || '',
      }));
      const status = (document.querySelector('.webstatus') || {}).textContent || '';
      const count = (document.querySelector('.countline, .meta, p') || {}).textContent || '';
      return { webRows: rows, status: status.trim() };
    });
    console.log(name, JSON.stringify({ n: info.webRows.length, first: info.webRows[0], status: info.status }));
  }
  await browser.close();
})();
