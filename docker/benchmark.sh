#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."
: "${RUST_BLOG_TOOLS_DIR:=.ci-tools}"
export RUST_BLOG_TOOLS_DIR

measure() (
  count=$1
  root=$(mktemp -d .ci-tools/benchmark-XXXXXXXX)
  name="rust-blog-${root##*/}"
  name=${name,,}
  container=
  cleanup() {
    if [[ -n "$container" ]]; then docker stop "$container" >/dev/null; fi
    rm -rf -- "$root"
  }
  trap cleanup EXIT
  docker compose exec -T -e RUST_BLOG_TOOLS_DIR web node tests/frontend/benchmark-export.cjs "$count" "$root"
  mkdir "$root/dist"
  tar -C "$root/dist" -xf "$root/site.tar"
  container=$(docker compose run -d --rm --no-deps --name "$name" \
    --volume "$PWD/$root/dist:/usr/share/nginx/html:ro" static)
  docker compose exec -T web node tests/frontend/benchmark-search.cjs "http://$name" "$count"
)

for count in 1000 5000; do
  measure "$count"
done
