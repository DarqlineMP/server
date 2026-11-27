#!/bin/sh
# Runs the server in the working directory with the container's arguments. Pterodactyl mounts the server folder at
# /home/container and passes the egg's start command in STARTUP, with {{VARIABLE}} placeholders for environment
# variables; when STARTUP is set, this script runs that command in that folder instead.
set -eu

if [ -n "${STARTUP:-}" ]; then
    cd /home/container
    command=$(printf '%s' "$STARTUP" | sed -e 's/{{/${/g' -e 's/}}/}/g')
    printf ':/home/container$ %s\n' "$command"
    eval "exec $command"
fi

exec /opt/darqlinemp/darqlinemp-server "$@"
