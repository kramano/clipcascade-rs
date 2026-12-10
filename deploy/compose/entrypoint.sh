#!/bin/sh
set -eu
umask 077

if [ "$(id -u)" = 0 ]; then
    # Only initialize the mount root; do not recursively change an existing DB.
    chown 10001:10001 /data
    chmod 0700 /data
    if [ -n "${CLIPCASCADE_BOOTSTRAP_PASSWORD_FILE:-}" ]; then
        source_file=$CLIPCASCADE_BOOTSTRAP_PASSWORD_FILE
        test -f "$source_file"
        test "$(wc -c < "$source_file")" -le 4096
        test -s "$source_file"
        install -d -o 10001 -g 10001 -m 0700 /run/clipcascade
        install -o 10001 -g 10001 -m 0600 "$source_file" /run/clipcascade/bootstrap-password
        export CLIPCASCADE_BOOTSTRAP_PASSWORD_FILE=/run/clipcascade/bootstrap-password
    fi
    # exec in both steps: Rust is PID 1 and receives SIGTERM directly.
    exec gosu 10001:10001 "$@"
fi
# Direct non-root invocation requires pre-owned data and a readable private file.
exec "$@"
