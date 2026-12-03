# shellcheck shell=bash
# Sourced by up.sh, down.sh and reset.sh. Derives compose variables from two optional overrides:
#   MUMCORD_PORT_BASE   host port of v15 (default 64738); v14/v13/limit/v15b/v16 follow at +1..+5,
#                       the ctxactions control endpoint at +22 (64760)
#   MUMCORD_PROJECT     compose project name (default testenv); a non-default name also gets its
#                       own data dir (data/_<name>, git-ignored) so parallel instances never share databases
# Defaults reproduce the original layout exactly.
MUMCORD_PORT_BASE="${MUMCORD_PORT_BASE:-64738}"
MUMCORD_PROJECT="${MUMCORD_PROJECT:-testenv}"
export COMPOSE_PROJECT_NAME="$MUMCORD_PROJECT"
export PORT_V15=$((MUMCORD_PORT_BASE)) PORT_V14=$((MUMCORD_PORT_BASE + 1)) PORT_V13=$((MUMCORD_PORT_BASE + 2))
export PORT_LIMIT=$((MUMCORD_PORT_BASE + 3)) PORT_V15B=$((MUMCORD_PORT_BASE + 4))
export PORT_V16=$((MUMCORD_PORT_BASE + 5)) PORT_CTXACTIONS=$((MUMCORD_PORT_BASE + 22))
if [ "$MUMCORD_PROJECT" = testenv ]; then DATA_ROOT=data; else DATA_ROOT="data/_$MUMCORD_PROJECT"; fi
export DATA_ROOT

# Ice write secret of v15, only used by the ctxactions test script (spec 24): ICE_SECRET from the
# environment or .env. A .env without one gets a secret derived from its SuperUser password, so
# older .env files keep working and every checkout sharing the servers derives the same value.
if [ -z "${ICE_SECRET:-}" ] && [ -f .env ]; then
  ICE_SECRET="$(sed -n 's/^ICE_SECRET=//p' .env | tail -n 1)"
  if [ -z "$ICE_SECRET" ]; then
    ICE_SECRET="$(sed -n 's/^SUPERUSER_PASSWORD=//p' .env | tail -n 1 | sha256sum | cut -c1-32)"
  fi
fi
# Without a .env no server starts (up.sh refuses); compose only needs the variable to be set.
export ICE_SECRET="${ICE_SECRET:-no-env-file}"
