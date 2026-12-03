# Mumcord test servers

Local Mumble servers for manual and automated tests. Server configuration only; nothing here changes Mumble itself.
Requires: Docker (with compose), `openssl`, `sqlite3` on the host.

## Setup (once)

    cp testenv/.env.example testenv/.env   # then edit the passwords; .env is git-ignored

## Start / stop

    testenv/up.sh <v16|v15|v15b|v14|v13|limit> [--cert A|B]
    testenv/down.sh [service]              # no argument stops everything; data is kept

| Service | Server | Host port (TCP+UDP) |
|---|---|---|
| `v15` | Mumble 1.5.735 | 64738 |
| `v16` | Mumble 1.6.1001 (release candidate 2, official image `mumblevoip/mumble-server:v1.6.1001-0`) | 64743 |
| `v14` | Mumble 1.4.230 | 64739 |
| `v13` | Mumble 1.3.x (Debian bullseye `mumble-server` package, built locally on first start) | 64740 |
| `v15b` | second 1.5.735 server (own data, name "Mumcord Test Server B") for multi-server tests | 64742 |
| `limit` | 1.5.735 with `listenersperchannel=0` and `listenersperuser=0` (Listen refused) | 64741 |

Superuser name is `SuperUser`, password is `SUPERUSER_PASSWORD` from `.env`. `SERVER_PASSWORD` (optional) is the connect password; leave it empty for an open server.

### One password for the shared servers

The SuperUser password is applied on every container start (`up.sh` recreates the container). The default servers (project `testenv`, ports 64738-64743) are shared by all git worktrees, so every worktree needs the same `testenv/.env` as the main checkout. `up.sh` refuses to run when it differs, and `e2e/run.sh` copies the main checkout's `.env` into a new worktree. Live tests read the password from their own checkout's `.env`, so a mismatch shows up as a failed SuperUser login.

If SuperUser logins fail against a running shared server, apply the main checkout's password again:

    cp <main-checkout>/testenv/.env testenv/.env
    testenv/up.sh v15        # recreates the container with that password; data is kept

For a private server with its own password use a parallel instance (below).

## Parallel instances

Two optional env vars (read by `up.sh`, `down.sh`, `reset.sh` and the E2E helpers) let several people or agents run their own servers side by side:

    MUMCORD_PORT_BASE=64900 MUMCORD_PROJECT=qa1 testenv/up.sh v15

- `MUMCORD_PORT_BASE` (default 64738): port of `v15`; `v14`, `v13`, `limit`, `v15b`, `v16` follow at +1 to +5. E2E netsim ports are +62/+63 (64800/64801 by default). Give each instance a base at least 100 apart.
- `MUMCORD_PROJECT` (default `testenv`): compose project name. Containers are `<project>-<service>-1`; a non-default project keeps its data in `testenv/data/_<project>/`.
- Stop with the same variables set: `MUMCORD_PROJECT=qa1 testenv/down.sh`.
- Defaults reproduce the original ports and names. Certificates are shared.

## Running the live tests against Mumble 1.6

The live tests talk to `v15` on `MUMCORD_PORT_BASE`. To run them against 1.6 instead, start `v16` and point that variable at its port (base + 5):

    testenv/up.sh v16
    MUMCORD_LIVE=1 MUMCORD_PORT_BASE=64743 cargo test -p mumcord-engine --features test-backend --test live -- --ignored --test-threads=1

Tests that also need `v14`, `v13`, `limit` or `v15b` find no server at the shifted ports and fail; that is expected.

## Channels

On the first start of each service, `up.sh` writes the channels Lobby, Raid and AFK (under Root) directly into the server's SQLite database while the server is stopped, then restarts it. No client is needed. Mumble 1.6 has a new database layout (other column names, first virtual server 0), which `up.sh` handles for `v16`. State lives in `testenv/data/<service>/` (git-ignored). Autoban is disabled on all servers (`autobanAttempts=0`), so tests can reconnect as often as they like.

## Reset to the fresh state

    testenv/reset.sh [v16|v15|v15b|v14|v13|limit] [--cert A|B]   # no service resets all six

Live tests leave self-registered users behind. `reset.sh` stops the service, deletes its database and restarts it via `up.sh`: only SuperUser is registered, channels are Lobby, Raid and AFK. It interrupts connected clients, so do not run it during another test. Cert set defaults to A; pass `--cert B` to keep B.

## Certificates

`up.sh` generates two self-signed sets on first use into `testenv/certs/A` and `testenv/certs/B` (git-ignored, never committed). Default is A. For the "certificate changed" test:

    testenv/up.sh v15            # certificate A
    testenv/up.sh v15 --cert B   # recreates the container with certificate B, same data

Check: `openssl s_client -connect localhost:64738 </dev/null 2>/dev/null | openssl x509 -noout -fingerprint -sha256`

## Restart a container (reconnect tests)

    docker restart testenv-v15-1     # also: testenv-v16-1, testenv-v15b-1, testenv-v14-1, testenv-v13-1, testenv-limit-1
    docker stop testenv-v15-1; docker start testenv-v15-1

Restart keeps the certificate set and data. Logs: `docker logs -f testenv-v15-1`.

## Local mumbot (music and plugins)

An optional [mumbot](https://github.com/Mumcord/mumbot) next to `v15` for the plugin tests: the `music` module (HTTP API on `127.0.0.1:8081`) and the `plugins` module announcing `dice`. It is an ordinary client on the server; nothing on the server changes. Needs Docker, the `v15` server running and `MUMBOT_API_KEY` in `.env` (placeholder in `.env.example`; set your own).

    testenv/up.sh v15
    testenv/mumbot/up.sh      # renders the config, registers the bot once, starts the container
    testenv/mumbot/down.sh    # stops it; certificate and registration stay

- The bot is `MumbotLocal`, registered on `v15`, pinned to the test certificate (set A). It sits in `Lobby` and plays into `Lobby`, `Raid` and `AFK`.
- Play a test track: `curl -X POST http://127.0.0.1:8081/play -H "X-API-Key: $MUMBOT_API_KEY" -d '{"file": "tone-a.mp3"}'`. Test MP3s: `mumbot/media/tone-a.mp3`, `tone-b.mp3` (6 s sine tones).
- URL sources are allowed from `host.docker.internal` (a throwaway HTTP server on the host).
- Version: the image tag in `docker-compose.yml` and `scripts/mumbot.env` move together. The bot needs the `v15` certificate set `A` (the default); after `up.sh v15 --cert B` rerun `mumbot/up.sh` with `CERT_SET=B`.
- Port: `MUMBOT_PORT` (default 8081).
- `up.sh` fetches the tester build of mumbot only to register the bot (`MUMBOT_BIN` overrides).

## Context-action test script (server-defined menu entries)

Server-defined menu entries ("context actions", spec 24) only exist when a server admin runs a script against the server's Ice interface; a plain server never sends any. For the tests, `v15` has Ice switched on and `ctxactions/` holds a small Python script in its own container that plays that admin's script. Test-only: nothing in Mumcord depends on Ice or on this script, and no other service changes.

    testenv/up.sh v15
    testenv/ctxactions/up.sh      # builds and starts the script, waits for its control endpoint
    testenv/ctxactions/down.sh    # stops it; v15 keeps running

- Ice on `v15`: `tcp -h 0.0.0.0 -p 6502`, reachable only inside the compose network (the port is not published). The write secret is `ICE_SECRET` from `.env` (placeholder in `.env.example`); without one, `env.sh` derives it from `SUPERUSER_PASSWORD`, so older `.env` files keep working.
- The script (`ctxactions/ctxactions.py`, Debian `python3-zeroc-ice`, Ice 3.7 like the server; `MumbleServer.ice` copied from Mumble v1.5.735) announces the entries of `ctxactions/entries.json` to every user who connects and to users already connected when it starts: "Show stats" (person), "Start trivia round" (channel), "Show server rules" (server), "Ping" (all three). It records every click and answers it with a private message "Context action <action> received (session <n>, channel <m>)". Mumcord does not show private messages without a sender yet, so the answer is not visible in the client.
- Control endpoint (JSON, loopback only, no authentication): `http://127.0.0.1:64760` (`MUMCORD_PORT_BASE` + 22). `GET /health`, `GET /clicks`, `POST /clicks/clear`, `POST /add {"entries": [{"action", "text", "context"}], "session": n|null}`, `POST /remove {"action"}`, `POST /flood {"action", "text", "context", "session", "count"}`, `POST /defaults {"entries": [...]}`. Example: `curl -s http://127.0.0.1:64760/clicks`.
- The server itself refuses entries whose context names no known place (`InvalidCallbackException`), so a test cannot send those through Ice.
- Live engine tests: `MUMCORD_LIVE=1 cargo test -p mumcord-engine --features test-backend --test live_context_actions -- --ignored --test-threads=1`.
