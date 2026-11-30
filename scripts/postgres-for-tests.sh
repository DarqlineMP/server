#!/bin/sh
# A throwaway PostgreSQL in Docker for the storage integration tests (ADR 0069).
#
#   scripts/postgres-for-tests.sh start 16|17|18 [port]   prints the value for DLMP_TEST_POSTGRES
#   scripts/postgres-for-tests.sh stop 16|17|18
#
# Then: DLMP_TEST_POSTGRES=<printed value> cargo test --lib postgres -- --ignored
set -eu

command=${1:-}
version=${2:-}
case "$version" in
16 | 17 | 18) ;;
*)
	echo "usage: $0 start|stop 16|17|18 [port]" >&2
	exit 2
	;;
esac
name="darqlinemp-test-postgres-$version"
port=${3:-$((55400 + version))}

case "$command" in
start)
	docker rm -f "$name" >/dev/null 2>&1 || true
	docker run -d --rm --name "$name" -e POSTGRES_PASSWORD=postgres -p "127.0.0.1:$port:5432" "postgres:$version" >/dev/null
	# The image's first start runs its init on a socket only; TCP answers once the real server is up.
	until docker exec "$name" pg_isready -q -h 127.0.0.1 -U postgres; do sleep 1; done
	# A test sends a 17 MB warning to the client; the database setting keeps it out of the server's log.
	docker exec "$name" psql -q -v ON_ERROR_STOP=1 -h 127.0.0.1 -U postgres \
		-c "CREATE ROLE darqlinemp LOGIN CREATEROLE PASSWORD 'darqlinemp'" \
		-c "CREATE DATABASE darqlinemp OWNER darqlinemp" \
		-c "ALTER DATABASE darqlinemp SET log_min_messages = 'error'"
	echo "postgres://darqlinemp:darqlinemp@127.0.0.1:$port/darqlinemp"
	;;
stop)
	docker rm -f "$name" >/dev/null
	;;
*)
	echo "usage: $0 start|stop 16|17|18 [port]" >&2
	exit 2
	;;
esac
