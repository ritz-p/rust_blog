const assert = require('node:assert/strict');
const { test } = require('node:test');
const { chromium, firefox } = require('playwright');

const baseURL = process.env.STATIC_SITE_URL;
assert.ok(baseURL, 'Set STATIC_SITE_URL to the nginx preview URL');

async function checkWidth(page) {
  const overflow = await page.locator('html').evaluate(el => el.scrollWidth - el.clientWidth);
  assert.ok(overflow <= 1, `${page.url()} overflows by ${overflow}px`);
}

for (const engine of [chromium, firefox]) {
  test(engine.name(), async t => {
    const browser = await engine.launch();
    t.after(() => browser.close());
    for (const width of [1280, 375]) {
      await t.test(`search and footnotes at ${width}px`, async t => {
        const page = await browser.newPage({ baseURL, viewport: { width, height: 800 } });
        t.after(() => page.close());
        page.setDefaultTimeout(10000);
        const errors = [];
        page.on('pageerror', error => errors.push(error.message));
        await page.goto('/');
        if (width === 375) {
          const menu = page.getByRole('button', { name: 'メニュー' });
          for (const expanded of [true, false]) {
            await menu.press('Enter');
            assert.equal(await menu.getAttribute('aria-expanded'), String(expanded));
            assert.equal(await page.locator('#mainNav').isVisible(), expanded);
          }
        }
        await checkWidth(page);
        const search = page.locator('#search-query');
        await search.fill('記事内リンクと脚注');
        await search.press('Enter');
        await page.waitForURL(url => url.pathname === '/search/' && url.searchParams.get('q') === '記事内リンクと脚注');
        const result = page.locator('#index-results .article-card-title a').filter({ hasText: '記事内リンクと脚注' });
        await result.waitFor();
        await checkWidth(page);
        await result.click();
        await page.waitForURL(url => url.pathname === '/posts/46/');
        await checkWidth(page);
        for (const index of [1, 2]) {
          const ref = `#footnote-ref-1-${index}`;
          await page.locator(`${ref} a`).click();
          await page.waitForURL(url => url.hash === '#footnote-1');
          await page.getByRole('link', { name: `脚注 1 の参照 ${index} に戻る` }).click();
          await page.waitForURL(url => url.hash === ref);
        }
        assert.deepEqual(errors, []);
      });
    }
  });
}
