# CI image: every check runs in a stage of this file, built by BuildKit on the GitHub-hosted runner.
# The only dependency is the dev-dependency png-rs (public git), fetched before the source is copied.
FROM rust:1.99.1-bookworm AS toolchain
RUN rustup component add rustfmt clippy && rustup target add aarch64-unknown-linux-gnu
WORKDIR /src

COPY Cargo.toml Cargo.lock ./
RUN mkdir src && touch src/lib.rs && cargo fetch --locked && rm -rf src
ENV CARGO_NET_OFFLINE=true

FROM toolchain AS src
COPY . .

# The checks run in the build, so a red check fails the build. The target dir is a cache mount.
FROM src AS ci
RUN cargo fmt --check
RUN --mount=type=cache,id=barcode-target,target=/src/target \
    cargo clippy --locked --all-targets -- -D warnings
RUN --mount=type=cache,id=barcode-target,target=/src/target \
    cargo clippy --locked --all-targets --target aarch64-unknown-linux-gnu -- -D warnings
RUN --mount=type=cache,id=barcode-target,target=/src/target \
    cargo test --locked -- --show-output
RUN --mount=type=cache,id=barcode-target,target=/src/target \
    cargo build --locked --release --target aarch64-unknown-linux-gnu

# The arm64 job builds this stage on a native arm64 runner.
FROM src AS arm64
RUN --mount=type=cache,id=barcode-arm64-target,target=/src/target \
    cargo test --locked -- --show-output
