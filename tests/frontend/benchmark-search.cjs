const assert = require('node:assert/strict');
const { setTimeout: delay } = require('node:timers/promises');
const { chromium } = require('playwright');

async function run() {
  const baseURL = process.argv[2];
  const count = Number(process.argv[3]);
  for (let i = 0; i < 30; i++) {
    try {
      if ((await fetch(baseURL, { method: 'HEAD', signal: AbortSignal.timeout(1000) })).ok) break;
    } catch (error) {
      if (i === 29) throw error;
    }
    await delay(500);
  }
  const browser = await chromium.launch();
  try {
    const first = [];
    const repeat = [];
    for (let i = 0; i < 5; i++) {
      const page = await browser.newPage({ baseURL });
      await page.addInitScript(() => {
        const { document, MutationObserver } = globalThis;
        const observer = new MutationObserver(() => {
          if (!document.getElementById('search-status')?.textContent.endsWith(': 1件')) return;
          if (!document.querySelector('#index-results .article-card-title a[href*="/posts/entry-"]')) return;
          performance.mark('results-ready');
          observer.disconnect();
        });
        observer.observe(document, { childList: true, subtree: true });
      });
      for (const [sample, number] of [[first, i], [repeat, count - 1 - i]]) {
        const slug = 'entry-' + String(number).padStart(5, '0');
        await page.goto('/search/?q=needle-' + slug);
        const link = page.locator(`#index-results .article-card-title a[href^="/posts/${slug}/"]`);
        await page.waitForFunction(() => performance.getEntriesByName('results-ready').length > 0);
        await link.waitFor();
        const elapsed = await page.evaluate(() => performance.getEntriesByName('results-ready')[0].startTime);
        assert.equal(await page.locator('.article-card-title').count(), 1);
        sample.push(Math.round(elapsed));
      }
      await page.close();
    }
    const median = values => [...values].sort((a, b) => a - b)[2];
    console.log(JSON.stringify({ count, chromium: browser.version(), first, repeat,
      firstMedianMs: median(first), repeatMedianMs: median(repeat) }));
  } finally {
    await browser.close();
  }
}

run().catch(error => { console.error(error); process.exitCode = 1; });
