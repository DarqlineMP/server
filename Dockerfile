# syntax=docker/dockerfile:1@sha256:572cebbc2b15e6f84c077742952674889cb63cd5e9b80abdffcbe587b6f19183
# DarqlineMP server: the server binary and its licenses on Debian. The image holds no resources.
#
#   docker build -t darqlinemp-server .
#   docker run -d -p 23277:23277/udp -p 23277:23277/tcp -v ./server:/srv/darqlinemp darqlinemp-server
#
# /srv/darqlinemp is the server folder and belongs on a volume: `resources/`, the optional `server.toml`, the key files,
# `bans.toml`, the resource storage `data/` and the cache of compiled model images `cache/`. The image writes nothing
# there, so an update leaves resources and data as they are; without a `resources` folder the server refuses to start.
# Settings can also come from DARQLINEMP_* environment variables (see server.toml). The server runs as uid 1000.
# `docker stop` is a clean shutdown.
# The same image runs under Pterodactyl: see packaging/docker-entrypoint.sh.

FROM rust:1-trixie@sha256:df62ac7989cb1de3fe91497ed50fdb5148534baafcb75bdabef0a5f7b965f7a2 AS build
ARG CARGO_ABOUT_VERSION=0.9.3
WORKDIR /src
COPY . .
ARG DARQLINEMP_BUILD_ID=dev
ENV DARQLINEMP_BUILD_ID=${DARQLINEMP_BUILD_ID}
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/src/target \
    cargo install --locked --root /tmp/about cargo-about --version ${CARGO_ABOUT_VERSION} --features cli \
    && cargo build --release --locked --bin darqlinemp-server \
    && mkdir -p /out \
    && cp target/release/darqlinemp-server LICENSE /out/ \
    && PATH="/tmp/about/bin:$PATH" cargo about generate --locked --fail -c packaging/about.toml \
        -o /out/THIRD_PARTY_LICENSES.html packaging/about.hbs

FROM debian:trixie-slim@sha256:8aa5a7bf5a1955bddbe7d74fcdd0b91ab30e74362a8b73af672b0481b35b44a0
# Pterodactyl requires a user named `container` whose home is /home/container.
RUN useradd --create-home --home-dir /home/container --uid 1000 --user-group --shell /usr/sbin/nologin container \
    && mkdir -p /srv/darqlinemp \
    && chown container:container /srv/darqlinemp
COPY --from=build /out/ /opt/darqlinemp/
COPY --chmod=0755 packaging/docker-entrypoint.sh /opt/darqlinemp/docker-entrypoint.sh
USER container
WORKDIR /srv/darqlinemp
EXPOSE 23277/udp 23277/tcp
ENTRYPOINT ["/opt/darqlinemp/docker-entrypoint.sh"]
