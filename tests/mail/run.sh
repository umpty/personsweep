#!/usr/bin/env bash
# Usage: tests/mail/run.sh [scale]
set -euo pipefail
cd "$(dirname "$0")/../.."
directory=$(mktemp -d)
trap 'rm -r "$directory"' EXIT
cargo build --release --locked
python3 -I tests/mail/make.py "$directory/mails" "${1:-1}"
python3 -I tests/mail/judge.py target/release/personsweep "$directory/mails"
python3 -I tests/mail/fuzz.py "$directory/changed" "${1:-1}" 1
python3 -I tests/mail/compare.py "$directory/changed" target/release/personsweep
