const { test } = require('node:test');
const assert = require('node:assert/strict');
const { readFileSync } = require('node:fs');
const { JSDOM } = require('jsdom');

test('copy controls preserve source and select the correct block when clipboard access fails', async () => {
  const dom = new JSDOM('<div class="content"><pre><code data-language="rust"><span>\t世界 &lt;x&gt;</span>\n</code></pre><pre><code>second\n</code></pre></div>', { runScripts: 'outside-only' });
  try {
    await new Promise(resolve => dom.window.document.addEventListener('DOMContentLoaded', resolve, { once: true }));
    let copied;
    Object.defineProperty(dom.window.navigator, 'clipboard', { configurable: true, value: { writeText: async value => { copied = value; } } });
    dom.window.eval(readFileSync('core/assets/nav.js', 'utf8'));
    dom.window.document.dispatchEvent(new dom.window.Event('DOMContentLoaded'));
    const toolbars = dom.window.document.querySelectorAll('.code-toolbar');
    assert.equal(toolbars.length, 2);
    assert.equal(toolbars[0].firstElementChild.textContent, 'rust');
    assert.equal(toolbars[1].firstElementChild.textContent, 'Text');
    toolbars[0].querySelector('button').click();
    await new Promise(resolve => setImmediate(resolve));
    assert.equal(copied, '\t世界 <x>\n');
    assert.equal(toolbars[0].textContent, 'rust');
    assert.equal(toolbars[0].querySelector('button').getAttribute('aria-label'), 'コードをコピー');
    dom.window.navigator.clipboard.writeText = async () => { throw new Error('denied'); };
    toolbars[1].querySelector('button').click();
    await new Promise(resolve => setImmediate(resolve));
    assert.equal(dom.window.getSelection().toString(), 'second\n');
    assert.match(toolbars[1].textContent, /手動でコピー/);
    delete dom.window.navigator.clipboard;
    const button = toolbars[0].querySelector('button');
    button.focus();
    assert.equal(dom.window.document.activeElement, button);
    assert.equal(button.type, 'button');
    button.click();
    await new Promise(resolve => setImmediate(resolve));
    assert.equal(dom.window.getSelection().toString(), '\t世界 <x>\n');
    assert.match(toolbars[0].querySelector('[role="status"]').textContent, /手動でコピー/);
  } finally { dom.window.close(); }
});

test('paired diff fences preserve exact source and leave unpaired fences alone', async () => {
  const dom = new JSDOM('<div class="content"></div>', { runScripts: 'outside-only' });
  try {
    const { document } = dom.window;
    await new Promise(resolve => document.addEventListener('DOMContentLoaded', resolve, { once: true }));
    for (const [left, right] of [['a\nb\n', 'a\n\tb2\n\n'], ['', 'added\n'], ['removed\n', ''], ['same\n', 'same\n']]) {
      for (const [mode, source] of [['before', left], ['after', right]]) {
        const pre = document.createElement('pre'), code = document.createElement('code');
        code.dataset.diff = mode;
        code.dataset.language = 'rust';
        code.textContent = source;
        pre.append(code);
        document.querySelector('.content').append(pre);
      }
    }
    document.querySelector('.content').insertAdjacentHTML('beforeend', '<pre><code data-diff="before">only</code></pre>');
    let copy;
    Object.defineProperty(dom.window.navigator, 'clipboard', { value: { writeText: async text => { copy = text; } } });
    dom.window.eval(readFileSync('core/assets/nav.js', 'utf8'));
    document.dispatchEvent(new dom.window.Event('DOMContentLoaded'));
    const groups = document.querySelectorAll('.code-comparison');
    assert.equal(groups.length, 4);
    groups[0].querySelectorAll('button')[1].click();
    assert.equal(copy, 'a\n\tb2\n\n');
    assert.equal(groups[1].querySelector('.diff-added').textContent, 'added\n');
    assert.equal(groups[2].querySelector('.diff-deleted').textContent, 'removed\n');
    assert.equal(groups[3].querySelector('.diff-added, .diff-deleted'), null);
    assert.equal(document.querySelector('.content > .scroll-frame:last-child code').textContent, 'only');
  } finally { dom.window.close(); }
});
