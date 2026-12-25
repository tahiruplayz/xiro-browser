const { chromium } = require('/opt/playwright/node_modules/playwright');
(async () => {
  const PORT = process.env.PORT || '8791';
  const shots = [
    ["web-youtube", "/search?q=youtube"],
    ["web-github", "/search?q=github"],
    ["web-informational", "/search?q=how%20to%20use%20github%20actions"],
    ["web-external-only", "/search?q=best%20minecraft%20pvp%20clients"],
    ["web-pakistan", "/search?q=easypaisa"],
  ];
  const browser = await chromium.launch({ args: ['--no-sandbox'] });
  const page = await browser.newPage({ viewport: { width: 1280, height: 1000 }, deviceScaleFactor: 1.5 });
  for (const [name, path] of shots) {
    await page.goto("http://127.0.0.1:" + PORT + path, { waitUntil: "networkidle" });
    // The web block is filled in by script after the page renders; wait for it
    // to stop being the placeholder rather than for a fixed time.
    await page
      .waitForFunction(() => {
        const el = document.getElementById('xiro-web');
        if (!el) return true;
        return !el.querySelector('.webstatus.pending');
      }, { timeout: 15000 })
      .catch(() => console.log("  (placeholder still present in", name, ")"));
    await page.waitForTimeout(250);
    await page.screenshot({
      path: `/home/user/xiro-browser/docs/screenshots/search-${name}.png`,
      fullPage: true,
    });
    const shown = await page.evaluate(() => {
      const wrap = document.querySelector('.webwrap');
      return {
        webResults: document.querySelectorAll('.webb').length,
        status: wrap ? wrap.querySelector('.webstatus').textContent.trim() : null,
      };
    });
    console.log("shot", name, JSON.stringify(shown));
  }
  await browser.close();
})();
