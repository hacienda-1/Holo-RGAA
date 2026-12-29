#!/bin/sh
# Test réel (#574) : deux instances d'agence avec Docker, sans simulation.
# Root requis : montage tmpfs, et données PostgreSQL détenues par l'UID du conteneur.
set -eu

root=$(CDPATH='' cd "$(dirname "$0")/../.." && pwd)
script=$root/deploy/instance-agence.sh
tmp=$(mktemp -d "${TMPDIR:-/tmp}/instance-agence-reel.XXXXXX")
suffix=$$
a=test-a-$suffix
b=test-b-$suffix

cleanup() {
  for id in "$a" "$b"; do
    ids=$(docker ps -aq --filter "label=com.docker.compose.project=holo-$id")
    # shellcheck disable=SC2086
    [ -z "$ids" ] || docker rm -f $ids >/dev/null
    docker network rm "holo-${id}_database" "holo-${id}_egress" >/dev/null 2>&1 || :
  done
  umount "$tmp/data" 2>/dev/null || :
  rm -rf "$tmp"
}
trap cleanup 0
trap 'exit 1' HUP INT TERM

mkdir "$tmp/data"
mount -t tmpfs tmpfs "$tmp/data"

pinned() {
  docker pull --quiet "$1" >/dev/null
  docker image inspect --format '{{index .RepoDigests 0}}' "$1"
}
postgres_image=$(pinned postgres:17-alpine)
# Doublure de l'API : seul le provisionnement est testé ; `nc` sert à sonder le réseau.
api_image=$(pinned nginx:alpine)

write_env() {
  {
    printf '%s=%s\n' POSTGRES_USER holo POSTGRES_DB rgaa POSTGRES_PASSWORD "pw-$1"
    printf '%s=%s\n' POSTGRES_IMAGE "$postgres_image" API_IMAGE "$api_image" API_PORT "$2"
  } > "$tmp/$1.env"
}
write_env "$a" 38101
write_env "$b" 38102

agency() {
  id=$1
  shift
  AGENCY_ID=$id AGENCY_ENV_FILE=$tmp/$id.env AGENCY_DATA_DIR=$tmp/data sh "$script" "$@"
}
dc() {
  id=$1
  shift
  AGENCY_DATA_DIR=$tmp/data/$id DATABASE_URL=unused docker compose --project-name "holo-$id" \
    --env-file "$tmp/$id.env" -f "$root/deploy/instance-agence.compose.yml" "$@"
}
sql() {
  id=$1
  shift
  dc "$id" exec -T postgres psql -U holo -d rgaa -v ON_ERROR_STOP=1 -tAc "$1"
}
fail() {
  echo "ECHEC: $1" >&2
  exit 1
}

# Critère 1 : création puis destruction par script en moins de 30 minutes.
start=$(date +%s)
agency "$a" create
agency "$b" create
sql "$a" "CREATE TABLE secret_agence(v text); INSERT INTO secret_agence VALUES ('donnee-de-a')"

# Critère 3 : aucune donnée d'une agence n'est lisible depuis une autre.
[ -z "$(sql "$b" "SELECT to_regclass('secret_agence')")" ] || fail "B voit la table de A"
ip_a=$(docker inspect --format "{{(index .NetworkSettings.Networks \"holo-${a}_database\").IPAddress}}" "$(dc "$a" ps -q postgres)")
dc "$a" exec -T api nc -z -w 3 "$ip_a" 5432 || fail "témoin : l'API de A ne joint pas sa base"
if dc "$b" exec -T api nc -z -w 3 "$ip_a" 5432; then fail "l'API de B joint la base de A"; fi
[ "$(stat -c %a "$tmp/data/$a")" = 700 ] || fail "répertoire de A lisible par d'autres comptes"

# Critère 2 : sauvegarde restaurée.
agency "$a" backup
set -- "$tmp/data/$a/backups/${a}_"*.sql.gz
sql "$a" "UPDATE secret_agence SET v = 'corrompu'"
dc "$a" stop api
agency "$a" restore "$1"
[ "$(sql "$a" 'SELECT v FROM secret_agence')" = donnee-de-a ] || fail "donnée non restaurée"

CONFIRM_DESTROY=$a agency "$a" destroy
CONFIRM_DESTROY=$b agency "$b" destroy
for id in "$a" "$b"; do
  [ -z "$(docker ps -aq --filter "label=com.docker.compose.project=holo-$id")" ] || fail "conteneurs de $id restants"
  [ ! -e "$tmp/data/$id/postgres_data" ] || fail "données de $id restantes"
done
elapsed=$(($(date +%s) - start))
[ "$elapsed" -lt 1800 ] || fail "cycle de vie en ${elapsed}s (limite 1800s)"
echo "OK: création, isolation, restauration et destruction réelles en ${elapsed}s"
