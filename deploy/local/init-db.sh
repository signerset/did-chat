#!/bin/sh
set -eu
# This hook runs as postgres during first initialization only.
export MAS_DB_PASS="$(cat /run/init/mas-password)" SYN_DB_PASS="$(cat /run/init/syn-password)"
psql -X -v ON_ERROR_STOP=1 --username postgres --dbname postgres <<'SQL'
\getenv mas_pass MAS_DB_PASS
\getenv syn_pass SYN_DB_PASS
CREATE ROLE mas LOGIN PASSWORD :'mas_pass';
CREATE ROLE synapse LOGIN PASSWORD :'syn_pass';
CREATE DATABASE mas OWNER mas TEMPLATE template0 LC_COLLATE 'C' LC_CTYPE 'C';
CREATE DATABASE synapse OWNER synapse TEMPLATE template0 LC_COLLATE 'C' LC_CTYPE 'C';
REVOKE CONNECT ON DATABASE mas FROM PUBLIC;
REVOKE CONNECT ON DATABASE synapse FROM PUBLIC;
SQL

if [ -f /run/init/provider-password ]; then
    export PROVIDER_DB_PASS="$(cat /run/init/provider-password)"
    psql -X -v ON_ERROR_STOP=1 --username postgres --dbname postgres <<'SQL'
\getenv provider_pass PROVIDER_DB_PASS
CREATE ROLE didlogin LOGIN CONNECTION LIMIT 24 PASSWORD :'provider_pass';
CREATE DATABASE didlogin OWNER didlogin TEMPLATE template0 LC_COLLATE 'C' LC_CTYPE 'C';
REVOKE CONNECT ON DATABASE didlogin FROM PUBLIC;
SQL
fi
