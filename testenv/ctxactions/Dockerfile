# Test-only context-action script for v15 (spec 24); see testenv/README.md. Ice 3.7 from the
# distribution, the same major version the server image links (libIce.so.37); no compiler, no pip.
FROM debian:bookworm-slim@sha256:e67eeead736ff7bbe258ef088bff683635c561b1fcfefad0806c1df4ab49ce0e
RUN apt-get update \
 && apt-get install -y --no-install-recommends python3-zeroc-ice zeroc-ice-slice \
 && rm -rf /var/lib/apt/lists/*
COPY MumbleServer.ice ctxactions.py entries.json /app/
# The Slice preprocessor writes a temporary file into the working directory.
WORKDIR /tmp
USER 65534:65534
CMD ["python3", "-u", "/app/ctxactions.py"]
