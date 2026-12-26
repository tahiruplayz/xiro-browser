const { chromium } = require('/opt/playwright/node_modules/playwright');

// Screenshots of the provider states a reader can actually hit: a healthy
// multi-engine answer that names its engines, and the paused state after the
// circuit breaker opens. Both are rendered pages, not JSON.
//
//   PORT=<serving port> SHOT_PREFIX=state node tools/shot-states.cjs
(async () => {
  const PORT = process.env.PORT || '8798';
  const PREFIX = process.env.SHOT_PREFIX || 'state';
  const shots = [
    ['engines', '/search?q=rust%20programming%20language', true],
    ['paused', '/search?q=youtube', false],
  ];
  const browser = await chromium.launch({ args: ['--no-sandbox'] });
  const page = await browser.newPage({ viewport: { width: 1280, height: 1000 }, deviceScaleFactor: 1.5 });
  for (const [name, path, waitForWeb] of shots) {
    await page.goto('http://127.0.0.1:' + PORT + path, { waitUntil: 'domcontentloaded' });
    await page
      .waitForFunction(
        (wait) => {
          const el = document.getElementById('xiro-web');
          if (!el) return true;
          if (el.querySelector('.webstatus.pending')) return false;
          return wait ? el.querySelectorAll('.webb').length > 0 : true;
        },
        waitForWeb,
        { timeout: 20000 }
      )
      .catch(() => console.log('  (timed out waiting:', name, ')'));
    await page.waitForTimeout(300);
    await page.screenshot({
      path: `/home/user/xiro-browser/docs/screenshots/search-${PREFIX}-${name}.png`,
      fullPage: true,
    });
    const status = await page.evaluate(() => {
      const el = document.querySelector('.webstatus');
      return el ? el.textContent.trim() : '(no web block)';
    });
    console.log(`  ${name}: ${status.slice(0, 160)}`);
  }
  await browser.close();
})();
