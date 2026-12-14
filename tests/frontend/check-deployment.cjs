const assert = require('node:assert/strict');
const { readFileSync } = require('node:fs');
const path = require('node:path');
const { setTimeout: delay } = require('node:timers/promises');

const site = new URL(process.argv[2]);
const output = process.argv[3] || 'dist';
const checks = [
  ['/', ['text/html']],
  ['/posts/46/', ['text/html']],
  ['/search/', ['text/html']],
  ['/search-index.json', ['application/json']],
  ['/js/search.js', ['text/javascript', 'application/javascript']],
  ['/image/fox_girl.png', ['image/png']],
];

async function verify([route, types]) {
  const file = route.endsWith('/') ? route + 'index.html' : route;
  const expected = readFileSync(path.join(output, file));
  assert.ok(expected.length, `Empty artifact: ${file}`);
  for (let attempt = 1; attempt <= 6; attempt++) {
    try {
      const response = await fetch(new URL(route, site), {
        redirect: 'error', cache: 'no-store', signal: AbortSignal.timeout(10000),
      });
      const actual = Buffer.from(await response.arrayBuffer());
      assert.equal(response.status, 200, `HTTP ${response.status}`);
      const type = response.headers.get('content-type')?.split(';')[0].trim().toLowerCase();
      assert.ok(types.includes(type), `Unexpected MIME type: ${type}`);
      assert.ok(actual.equals(expected), `Content differs from ${file}`);
      console.log(`Verified ${route} (${actual.length} bytes)`);
      return;
    } catch (error) {
      console.error(`${route} attempt ${attempt}/6: ${error.message}`);
      if (attempt === 6) throw error;
      await delay(5000);
    }
  }
}

Promise.allSettled(checks.map(verify)).then(results => {
  results.forEach((result, i) => {
    if (result.status === 'rejected') {
      console.error(`Failed ${checks[i][0]}: ${result.reason.message}`);
      process.exitCode = 1;
    }
  });
});
