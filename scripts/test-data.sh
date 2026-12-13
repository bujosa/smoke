#!/usr/bin/env bash
# Never use an existing database or listen on a TCP port.
set -euo pipefail
cd "$(dirname "$0")/.."
if [[ -z "${ORKALIO_BIN:-}" ]]; then
  ORKALIO_BIN="$PWD/target/release/orkalio"
  if [[ -x "$PWD/bin/orkalio" ]]; then ORKALIO_BIN="$PWD/bin/orkalio"; fi
fi
compiler="$(cd "$(dirname "$ORKALIO_BIN")" && pwd)/$(basename "$ORKALIO_BIN")"
for cmd in psql initdb pg_ctl redis-server redis-cli node npm; do command -v "$cmd" >/dev/null; done
work="$(mktemp -d /tmp/orkalio-data.XXXXXXXX)"
pg_started=false
redis_pid=""
cleanup() {
  if [[ -n "$redis_pid" ]] && kill -0 "$redis_pid" 2>/dev/null; then
    kill -TERM "$redis_pid"
    wait "$redis_pid" || true
  fi
  if "$pg_started"; then pg_ctl -D "$work/pg" -m fast -w stop >/dev/null; fi
  if [[ "$work" == /tmp/orkalio-data.* && -d "$work" ]]; then rm -rf "$work"; fi
}
trap cleanup EXIT
cp examples/datos/{*.oki,*.mjs,*.sql,package*.json} tests/{data_runtime.mjs,pg_api.oki,pg_server.mjs} "$work/"
cd "$work"
npm ci --ignore-scripts --no-audit --no-fund --prefer-offline
unset ORKALIO_POSTGRES_URL ORKALIO_REDIS_URL PGHOSTADDR PGSERVICE PGOPTIONS PGPASSWORD PGSSLMODE REDISCLI_AUTH
export PGHOST="$work" PGUSER=orkalio PGDATABASE=postgres PGPORT=55442
export ORKALIO_REDIS_SOCKET="$work/redis.sock" AETHER_DB_MEMORY=1
initdb -D "$work/pg" --auth-local=trust --auth-host=reject -U "$PGUSER" -E UTF8 --no-locale >/dev/null
pg_ctl -D "$work/pg" -l "$work/pg.log" -o "-k $work -c listen_addresses='' -p $PGPORT" -w start
pg_started=true
redis-server --port 0 --unixsocket "$ORKALIO_REDIS_SOCKET" --unixsocketperm 700 \
  --save "" --appendonly no --dir "$work" --logfile "$work/redis.log" &
redis_pid=$!
for i in {1..50}; do [[ -S "$ORKALIO_REDIS_SOCKET" ]] && break; sleep 0.1; done
redis-cli -s "$ORKALIO_REDIS_SOCKET" ping | grep -q PONG
psql -X -v ON_ERROR_STOP=1 -f cola.sql
expected='[{"saludo":"Hello, world!"}]'
"$compiler" run app.oki --strict | grep -Fx "$expected"
"$compiler" build app.oki --strict --minify --target console
node dist/console/main.mjs | grep -Fx "$expected"
if command -v bun >/dev/null; then bun dist/console/main.mjs | grep -Fx "$expected"; fi
node data_runtime.mjs
"$compiler" build pg_api.oki --strict --minify --target postgres
node --check dist/postgres/server.mjs
# The generated installation is safe to reapply.
for pass in 1 2; do
  psql -X -v ON_ERROR_STOP=1 -1 -f dist/postgres/schema.sql
done
node --test pg_server.mjs
cat >trabajos.oki <<'EOF'
import "./conectores.oki"
test "la reserva de un trabajo solo se confirma una vez" {
  assert enviar("tres", "hola").unwrap()
  let tarea = reservar(10).unwrap().unwrap()
  assert tarea.carga == "hola"
  assert confirmar(tarea.clave, tarea.reserva).unwrap()
  assert confirmar(tarea.clave, tarea.reserva).unwrap() == false
  assert reservar(10).unwrap().is_none()
}
EOF
"$compiler" test trabajos.oki --strict
