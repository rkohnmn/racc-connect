#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."

for package in racc-app racc-host-agent; do
    tree="$(cargo tree --locked --edges normal,build,features --target all --package "$package")"
    if grep -Fq 'racc-core feature "loopback-test"' <<< "$tree"; then
        printf 'Forbidden loopback-test feature enabled in shipped binary dependency tree: %s\n' "$package" >&2
        exit 1
    fi
    if grep -Fq 'racc-net feature "test-bind"' <<< "$tree"; then
        printf 'Forbidden test-bind feature enabled in shipped binary dependency tree: %s\n' "$package" >&2
        exit 1
    fi
done

printf 'Feature gate check passed for racc-app and racc-host-agent.\n'
