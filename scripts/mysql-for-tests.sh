#!/bin/sh
# A throwaway MySQL or MariaDB in Docker for the storage integration tests (ADR 0070).
#
#   scripts/mysql-for-tests.sh start mysql 8.4|9.7 [port]                 prints the value for DLMP_TEST_MYSQL
#   scripts/mysql-for-tests.sh start mariadb 10.11|11.4|11.8|12.3 [port]
#   scripts/mysql-for-tests.sh stop mysql|mariadb <version>
#
# Then: DLMP_TEST_MYSQL=<printed value> cargo test --lib mysql -- --ignored
set -eu

usage() {
	echo "usage: $0 start|stop mysql 8.4|9.7 [port]" >&2
	echo "       $0 start|stop mariadb 10.11|11.4|11.8|12.3 [port]" >&2
	exit 2
}

command=${1:-}
product=${2:-}
version=${3:-}
case "$product:$version" in
mysql:8.4) offset=1 ;;
mysql:9.7) offset=2 ;;
mariadb:10.11) offset=11 ;;
mariadb:11.4) offset=12 ;;
mariadb:11.8) offset=13 ;;
mariadb:12.3) offset=14 ;;
*) usage ;;
esac
name="darqlinemp-test-$product-$version"
port=${4:-$((55500 + offset))}

# Docker Hub fails a pull now and then: try a few times before giving up.
pull() {
	tries=0
	until docker pull -q "$1" >/dev/null; do
		tries=$((tries + 1))
		if [ "$tries" -ge 5 ]; then
			echo "could not pull $1" >&2
			exit 1
		fi
		sleep $((tries * 15))
	done
}

case "$command" in
start)
	docker rm -f "$name" >/dev/null 2>&1 || true
	pull "$product:$version"
	if [ "$product" = mysql ]; then
		docker run -d --rm --name "$name" -e MYSQL_ROOT_PASSWORD=root -p "127.0.0.1:$port:3306" "mysql:$version" >/dev/null
		client=mysql
	else
		docker run -d --rm --name "$name" -e MARIADB_ROOT_PASSWORD=root -p "127.0.0.1:$port:3306" "mariadb:$version" >/dev/null
		client=mariadb
	fi
	# The image's first start runs its init without networking; TCP answers once the real server is up.
	waited=0
	until docker exec -e MYSQL_PWD=root "$name" "$client" -h 127.0.0.1 -uroot -e "SELECT 1" >/dev/null 2>&1; do
		waited=$((waited + 1))
		if [ "$waited" -ge 180 ]; then
			echo "$name did not answer within 180 seconds:" >&2
			docker logs "$name" >&2 || true
			exit 1
		fi
		sleep 1
	done
	docker exec -e MYSQL_PWD=root "$name" "$client" -h 127.0.0.1 -uroot -e "
		CREATE USER 'darqlinemp'@'%' IDENTIFIED BY 'darqlinemp';
		GRANT CREATE USER ON *.* TO 'darqlinemp'@'%';
		CREATE DATABASE darqlinemp;
		GRANT ALL PRIVILEGES ON darqlinemp.* TO 'darqlinemp'@'%';
		GRANT ALL PRIVILEGES ON \`darqlinemp\\_%\`.* TO 'darqlinemp'@'%' WITH GRANT OPTION;"
	echo "mysql://darqlinemp:darqlinemp@127.0.0.1:$port/darqlinemp"
	;;
stop)
	docker rm -f "$name" >/dev/null
	;;
*)
	usage
	;;
esac
