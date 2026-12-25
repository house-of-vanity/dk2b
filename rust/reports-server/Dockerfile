FROM rust:bookworm AS build
WORKDIR /build
ARG BUDDY_REPORT_GAMES=dota2
RUN apt-get update && apt-get install -y --no-install-recommends python3 && rm -rf /var/lib/apt/lists/*
COPY Cargo.lock ./
RUN rustup target add wasm32-unknown-unknown \
    && cargo install wasm-bindgen-cli --locked --version "$(python3 -c 'import tomllib; print(next(p["version"] for p in tomllib.load(open("Cargo.lock","rb"))["package"] if p["name"]=="wasm-bindgen"))')"
COPY Cargo.toml ./
COPY rust/ rust/
RUN python3 rust/reports-web/build.py --games "$BUDDY_REPORT_GAMES" \
    && cargo build --locked --release -p dk2b-reports --no-default-features --features "$BUDDY_REPORT_GAMES"

FROM debian:bookworm-slim
RUN apt-get update && apt-get install -y --no-install-recommends ca-certificates \
    && rm -rf /var/lib/apt/lists/* && useradd -m -u 10001 reports \
    && install -d -o reports -g reports /var/lib/dk2b
COPY --from=build /build/target/release/dk2b-reports /opt/dk2b/dk2b-reports
COPY --from=build /build/target/reports-web/ /opt/dk2b/reports-web/
ENV DK2B_REPORT_LISTEN=0.0.0.0:8090 DK2B_REPORT_DATA_DIR=/var/lib/dk2b
USER reports
EXPOSE 8090
ENTRYPOINT ["/opt/dk2b/dk2b-reports"]
