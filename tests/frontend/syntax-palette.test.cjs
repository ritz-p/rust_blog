const { test } = require('node:test');
const assert = require('node:assert/strict');
const { readFileSync } = require('node:fs');
const { JSDOM } = require('jsdom');

function luminance(rgb) {
  const [r, g, b] = rgb.match(/\d+/g).map(value => {
    const channel = Number(value) / 255;
    return channel <= 0.04045 ? channel / 12.92 : ((channel + 0.055) / 1.055) ** 2.4;
  });
  return 0.2126 * r + 0.7152 * g + 0.0722 * b;
}

test('syntax colors retain 4.5:1 contrast on added and deleted text in both themes', () => {
  const css = readFileSync('core/assets/site.css', 'utf8');
  for (const theme of ['light', 'dark']) {
    const dom = new JSDOM('<div class="content"><pre><code><span><span>let</span></span></code></pre></div>');
    try {
      const { document } = dom.window;
      const style = document.createElement('style');
      style.textContent = css.replace(/light-dark\((#[\da-f]+),\s*(#[\da-f]+)\)/gi,
        (_, light, dark) => theme === 'light' ? light : dark);
      document.head.append(style);
      const token = document.querySelector('code > span');
      const diff = token.firstElementChild;
      for (const name of ['keyword', 'storage', 'constant', 'variable', 'support', 'string', 'comment',
        'entity syntax-name syntax-function', 'entity syntax-name syntax-type', 'entity syntax-name syntax-tag']) {
        token.className = 'syntax-' + name;
        for (const change of ['diff-added', 'diff-deleted']) {
          diff.className = change;
          const { color, backgroundColor } = dom.window.getComputedStyle(diff);
          assert.match(backgroundColor, /^rgb\(/);
          const [low, high] = [luminance(color), luminance(backgroundColor)].sort((a, b) => a - b);
          assert.ok((high + 0.05) / (low + 0.05) >= 4.5, [theme, name, change, color, backgroundColor].join(' '));
        }
      }
    } finally { dom.window.close(); }
  }
});

test('PowerShell variables have a visible syntax color distinct from ordinary code', () => {
  const dom = new JSDOM('<div class="content"><pre><code><span class="syntax-variable syntax-other syntax-powershell">$names</span><span id="plain"> ordinary text</span></code></pre></div>');
  try {
    const document = dom.window.document;
    const style = document.createElement('style');
    style.textContent = readFileSync('core/assets/site.css', 'utf8');
    document.head.append(style);
    const variable = dom.window.getComputedStyle(document.querySelector('.syntax-variable')).color;
    const plain = dom.window.getComputedStyle(document.querySelector('#plain')).color;
    assert.equal(variable, 'rgb(5, 80, 174)');
    assert.notEqual(variable, plain);
  } finally { dom.window.close(); }
});
