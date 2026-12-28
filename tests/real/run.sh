#!/usr/bin/env bash
# Lets real databases write a dump in every form that they have, and compares what
# is found with what is in the database. Usage: tests/real/run.sh [name...]
set -euo pipefail
cd "$(dirname "$0")/../.."
cargo build --release --locked
program=$PWD/target/release/personsweep
work=$(mktemp -d)
container=personsweep-real-$$
failed=0
trap 'docker rm --force --volumes "$container" > /dev/null 2>&1; rm -r "$work"' EXIT

start() {
  docker rm --force --volumes "$container" > /dev/null 2>&1 || true
  docker run --detach --name "$container" --cpus 2 --memory 1536m --pids-limit 512 "$@" > /dev/null
}

ready() {
  for _ in {1..120}; do
    ! docker exec "$container" "$@" > /dev/null 2>&1 || return 0
    sleep 1
  done
  echo "the database does not start" >&2
  exit 1
}

# What has to be found: the kind and the rows of each, by the name of the column
# where the form has names, and by its number otherwise. A drawn table has the rest of
# a value of several lines in its first column.
expected='email 3 mail|4
email 1 note|7|1|id
iban 2 account|5
nl-bsn 4 bsn|3'

check() {
  local name=$1 file=$2 code=0 found missing=0
  "$program" scan --json "$file" > "$work/found" 2> "$work/messages" || code=$?
  found=$(jq -r 'select(.type == "finding") | "\(.kind) \(.rows) \(.column_name // .column // "text")"' "$work/found" | sort)
  while read -r kind rows columns; do
    grep -qE "^$kind $rows ($columns)\$" <<< "$found" || missing=1
  done <<< "$expected"
  if [ "$missing" = 0 ] && [ "$(wc -l <<< "$found" | tr -d ' ')" = 4 ] && [ "$code" = 1 ] && [ ! -s "$work/messages" ]; then
    echo "right  $name"
  else
    failed=1
    printf 'WRONG  %s, exit code %s\n%s\n' "$name" "$code" "$found"
    cat "$work/messages"
  fi
}

mysql_like() {
  local image=$1 dump=$2 client=$3
  start --env MARIADB_ROOT_PASSWORD=made-up --env MYSQL_ROOT_PASSWORD=made-up --env MYSQL_DATABASE=shop --env MARIADB_DATABASE=shop "$image"
  ready "$client" --host 127.0.0.1 --user root --password=made-up --execute 'select 1' shop
  docker exec --interactive "$container" "$client" --host 127.0.0.1 --user root --password=made-up --default-character-set=utf8mb4 shop < tests/real/shop.sql 2> /dev/null
  for options in '' --skip-extended-insert --complete-insert --compact '--no-create-info --complete-insert' --skip-quote-names '--compact --skip-quote-names' '--compact --skip-quote-names --skip-extended-insert' --compatible=ansi --hex-blob; do
    # shellcheck disable=SC2086
    docker exec "$container" "$dump" --host 127.0.0.1 --user root --password=made-up $options shop > "$work/dump.sql" 2> /dev/null
    check "$image $dump $options" "$work/dump.sql"
  done
  for options in --table --batch; do
    docker exec "$container" "$client" --host 127.0.0.1 --user root --password=made-up --default-character-set=utf8mb4 $options --execute 'select * from customers' shop > "$work/shown.txt" 2> /dev/null
    check "$image $client $options" "$work/shown.txt"
  done
}

postgres_like() {
  local image=$1
  start --env POSTGRES_PASSWORD=made-up "$image"
  ready psql --host 127.0.0.1 --username postgres --command 'select 1'
  # A backslash means nothing in a string here.
  sed 's/\\\\/\\/g' tests/real/shop.sql | docker exec --interactive "$container" psql --quiet --username postgres --set ON_ERROR_STOP=1
  for options in '' --inserts --column-inserts '--inserts --rows-per-insert=2' '--data-only' '--inserts --quote-all-identifiers'; do
    # shellcheck disable=SC2086
    docker exec "$container" pg_dump --username postgres $options > "$work/dump.sql"
    check "$image pg_dump $options" "$work/dump.sql"
  done
  docker exec "$container" pg_dump --username postgres --format custom > "$work/dump.custom"
  "$program" scan "$work/dump.custom" > "$work/found" 2>&1 || true
  grep -q 'pg_restore -f - FILE' "$work/found" || { failed=1; echo "WRONG  $image, no advice for its own format"; }
  docker exec "$container" pg_dump --username postgres --format tar > "$work/dump.tar"
  "$program" scan "$work/dump.tar" > "$work/found" 2>&1 || true
  grep -q 'pg_restore -f - FILE' "$work/found" || { failed=1; echo "WRONG  $image, no advice for a tar archive"; }
  docker exec --interactive "$container" pg_restore -f - < "$work/dump.custom" | "$program" scan --quiet - > "$work/piped" || true
  grep -q 'column bsn .*Dutch BSNs .*4 rows' "$work/piped" || { failed=1; echo "WRONG  $image, pg_restore"; cat "$work/piped"; }
  docker exec "$container" psql --username postgres --command '\copy customers to stdout csv header' > "$work/dump.csv"
  check "$image csv" "$work/dump.csv"
  for options in '' --no-align; do
    # shellcheck disable=SC2086
    docker exec "$container" psql --username postgres $options --command 'select * from customers' > "$work/shown.txt"
    check "$image psql $options" "$work/shown.txt"
  done
  docker exec "$container" psql --username postgres --expanded --command 'select * from customers' > "$work/shown.txt"
  "$program" scan "$work/shown.txt" > "$work/found" 2>&1 || true
  grep -q 'column 2 .*Dutch BSNs .*4 rows' "$work/found" || { failed=1; echo "WRONG  $image psql --expanded"; cat "$work/found"; }
}

sqlite() {
  start --entrypoint sleep alpine:latest 600
  docker exec "$container" apk add --quiet sqlite
  sed 's/\\\\/\\/g' tests/real/shop.sql | docker exec --interactive "$container" sqlite3 /shop.db
  docker cp --quiet "$container:/shop.db" "$work/shop.db"
  "$program" scan "$work/shop.db" > "$work/found" 2>&1 || true
  grep -q 'sqlite3 FILE .dump' "$work/found" || { failed=1; echo "WRONG  sqlite, no advice"; }
  docker exec "$container" sqlite3 /shop.db .dump > "$work/dump.sql"
  check "sqlite .dump" "$work/dump.sql"
  docker exec "$container" sqlite3 -header -csv /shop.db 'select * from customers' > "$work/dump.csv"
  check "sqlite csv" "$work/dump.csv"
}

for name in ${*:-sqlite mariadb mysql postgres}; do
  case $name in
    sqlite) sqlite ;;
    mariadb) mysql_like mariadb:11.8 mariadb-dump mariadb ;;
    mysql) mysql_like mysql:8.4 mysqldump mysql ;;
    postgres) postgres_like postgres:18 ;;
    *) echo "unknown: $name" >&2; exit 2 ;;
  esac
done
exit "$failed"
