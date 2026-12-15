# CI

Cargo Fmt, Clippy, Cargo Test, Markdown and JavaScript checks target pull requests to `develop`. Markdown and JavaScript also run on pushes to `develop`. Cargo Test runs only when its Rust build inputs, CI container configuration, shared preparation action or workflow change; see [the testing guide](testing.md).

These checks and the release/export-tool builds run Rust commands in the `web` service using `docker-compose.ci.yml`. The dedicated CI image includes Rust, Node and SQLite, without interactive development tools. The shared `prepare-checks` action builds and starts this container. BuildKit caches its layers in Actions.

Markdown and JavaScript use the action's default `build-tools: "true"` to cache `format_markdown`, `migration`, `seed`, `export` and `rust_blog`. The cache key covers Rust sources, embedded assets/templates, manifests, the lockfile, toolchain and build scripts. Changed build inputs force a rebuild. Markdown-only changes reuse the binaries and still validate/export the current checkout.

The JavaScript job runs `tests/frontend/scheduled-series.test.cjs` with the cached tools. It exports once before midnight in Tokyo and compares the static pages with Rocket serving the same database snapshot. The web images include `libfaketime` so only the test processes use a fixed clock.

Cargo Fmt, Clippy, Cargo Test and release/export-tool builds set `build-tools: "false"` to skip the helper cache and compilation. Rust unit tests, including formatter tests, remain in Cargo Test. Release workflows copy binaries from the container's `/tmp/rust-blog-target` directory before uploading artifacts. Release and export-tool builds run on `v*` tags; the export-tool build also supports manual runs and publishes a verified bundle to GitHub Releases on pushes to the `release` branch. See [Export Bundle Usage](export-bundle-usage.md).

For a local equivalent of the Markdown/export checks:

```sh
export COMPOSE_FILE=docker-compose.yml:docker-compose.ci.yml
docker compose up -d --build web
docker compose exec web sh docker/build-check-tools.sh
docker compose exec web .ci-tools/format_markdown --check content/articles
docker compose exec -e RUST_BLOG_TOOLS_DIR=.ci-tools web sh docker/export-articles.sh
```

The `.ci-tools` directory is generated and ignored by Git. `RUST_BLOG_TOOLS_DIR` is optional; without it, the export script builds and runs Cargo as before. Cache misses are expected on the first run and after Rust changes. Inspect Actions step timings to measure cold and warm runs separately.

## Browser tests

The JavaScript job runs Playwright against the exported site served by nginx. Chromium and Firefox exercise search, article navigation and both footnote return links at 1280 and 375 CSS pixels. The narrow viewport also checks the keyboard menu toggle. The tests fail on page overflow or uncaught script errors.

After `npm ci`, export and static preview startup, run these commands in the development environment. Install the browser binaries as the same container user that runs the tests.

```sh
docker compose exec -T --user root web ./node_modules/.bin/playwright install-deps chromium firefox
docker compose exec -T web ./node_modules/.bin/playwright install chromium firefox
docker compose exec -T -e STATIC_SITE_URL=http://static web npm run test:browser
```

Browser tests are separate from `npm run test:js` and require the preview URL.
