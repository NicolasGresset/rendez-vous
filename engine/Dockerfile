# The engine's image: the Rust binary and the cities' configurations, on a minimal base (no shell, no package manager, non-root
# user), with the C library (glibc): a static musl build was measured 15-20 % slower per request and 1.4 s slower to
# start, musl's memory allocator being slower (2026-12-13). Built from the repository's root
# (`docker build -f engine/Dockerfile .`), since the cities' configurations live in cities/; .dockerignore keeps the context to
# what is needed. A city's data is not in the image: `engine update` makes it in the data folder, mounted on /data
# (engine/src/update.rs, docs/architecture.md § Other cities and self-hosting).
# Bases pinned by digest: a rebuild gives the same image until they are updated on purpose.

# Debian 13 (trixie) on both sides: the binary is linked against the glibc of the final base
FROM rust:1.100.1-slim-trixie@sha256:391b75c3f92c9be38199a8c5b93a4e05394f1b33e288aac99f327706f918a578 AS build
WORKDIR /src
COPY engine/Cargo.toml engine/Cargo.lock ./
COPY engine/src ./src
# --locked: the versions of Cargo.lock, nothing else; --bin: the service, not the measures (src/bin/measure/)
RUN cargo build --release --locked --bin engine && strip target/release/engine

FROM gcr.io/distroless/cc-debian13:nonroot@sha256:147226966a55b5d45e282d5c504872f2b0abcc2ef2a3a7eba44f8e175f872bdd
LABEL org.opencontainers.image.source=https://github.com/NicolasGresset/rendez-vous
COPY --from=build /src/target/release/engine /engine
COPY cities/*.toml /cities/
USER nonroot:nonroot
EXPOSE 8091
ENTRYPOINT ["/engine"]
CMD ["serve", "/cities/toulouse.toml", "/data", "0.0.0.0:8091"]
