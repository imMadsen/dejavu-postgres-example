#!/bin/sh
# Written by dejavu (setup_postgres_cluster).
#
# keepalived runs this as postgres every few seconds. It succeeds, and so
# lets this node hold the VIP, only if the local PostgreSQL is a primary and
# no other member says it is one too. With two primaries nobody gets the
# VIP, so no client writes to the wrong one.
export PGPASSFILE=/var/lib/postgresql/.pgpass
psql={psql}

is_primary() {{
    [ "$("$psql" -X -A -t -q "$1" -c 'select pg_is_in_recovery()' 2>/dev/null)" = f ]
}}

is_primary 'port={port} dbname=postgres connect_timeout=2' || exit 1
for peer in {peers}; do
    is_primary "host=$peer port={port} user=repmgr dbname=repmgr connect_timeout=2" && exit 1
done
exit 0
