#!/usr/bin/env bash
# Usage: tests/accuracy/run.sh [--compared]
set -euo pipefail
cd "$(dirname "$0")/../.."
directory=$(mktemp -d)
name=personsweep-accuracy-$$
trap 'docker rm --force "$name" > /dev/null 2>&1; rm -r "$directory"' EXIT
cargo build --release --locked
mkdir "$directory/sets"
docker create --name "$name" --cpus 3 --memory 2g --pids-limit 256 python:3.13-slim \
  sh -c 'pip install --quiet --root-user-action ignore python-stdnum==2.2 && python /make.py /sets '"${1:-}" > /dev/null
docker cp --quiet tests/accuracy/make.py "$name:/make.py"
docker start --attach "$name"
docker cp --quiet "$name:/sets" "$directory/"
code=0
target/release/personsweep scan --json --possible "$directory/sets" > "$directory/found.jsonl" || code=$?
[ "$code" = 1 ] || { echo "personsweep ended with $code" >&2; exit 1; }
mv "$directory/found.jsonl" "$directory/sets/"
python3 tests/accuracy/judge.py "$directory/sets"
