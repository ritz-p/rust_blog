const { test } = require('node:test');
const assert = require('node:assert/strict');
const { readFileSync } = require('node:fs');
const { JSDOM } = require('jsdom');

test('article Markdown opens as text and copies the exact body', async () => {
  const dom = new JSDOM('<button data-show-markdown hidden></button><dialog class="markdown-source"><p role="status"></p><code></code><button data-copy-markdown></button></dialog>', { runScripts: 'outside-only' });
  try {
    const { document } = dom.window;
    await new Promise(resolve => document.addEventListener('DOMContentLoaded', resolve, { once: true }));
    const source = document.querySelector('dialog');
    const body = '\n  日本語\r\n```html\n<script>example</script>\n```\n| A | B |\n';
    source.dataset.source = JSON.stringify(body);
    source.showModal = () => { source.open = true; };
    let copied;
    Object.defineProperty(dom.window.navigator, 'clipboard', { value: { writeText: async value => { copied = value; } } });
    dom.window.eval(readFileSync('core/assets/nav.js', 'utf8'));
    document.dispatchEvent(new dom.window.Event('DOMContentLoaded'));
    document.querySelector('[data-show-markdown]').click();
    assert.equal(source.open, true);
    assert.equal(source.querySelector('script'), null);
    assert.equal(source.querySelector('code').textContent, body);
    source.querySelector('[data-copy-markdown]').click();
    await new Promise(resolve => setImmediate(resolve));
    assert.equal(copied, body);
  } finally { dom.window.close(); }
});
