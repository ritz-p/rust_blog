FROM rust:1.98.1-bookworm

WORKDIR /workspace/rust_blog
COPY rust-toolchain.toml ./
ENV CARGO_HOME=/home/vscode/.cargo
ENV RUSTUP_HOME=/home/vscode/.rustup
ENV CARGO_TARGET_DIR=/home/vscode/.cargo/target
COPY --chmod=755 docker/dev-entrypoint.sh /usr/local/bin/dev-entrypoint.sh
RUN mkdir -p /home/vscode/.cargo /home/vscode/.cargo/target /home/vscode/.rustup && chown -R 1000:1000 /home/vscode/.cargo /home/vscode/.rustup
RUN apt-get update && \
    apt-get install -y --no-install-recommends \
    sqlite3 libfaketime mold clang pkg-config git ca-certificates gnupg && \
    curl -fsSL https://deb.nodesource.com/setup_24.x | bash - && \
    apt-get install -y --no-install-recommends nodejs && \
    npm i -g @openai/codex && \
    apt-get clean && \
    rm -rf /var/lib/apt/lists/*

ARG USERNAME=vscode
ARG USER_UID=1000
ARG USER_GID=1000
RUN groupadd --gid ${USER_GID} ${USERNAME} && \
    useradd --uid ${USER_UID} --gid ${USER_GID} -m ${USERNAME} && \
    chown -R ${USER_UID}:${USER_GID} /home/${USERNAME}
USER ${USERNAME}
ENV PATH=/home/${USERNAME}/.cargo/bin:$PATH
RUN rustup show active-toolchain
RUN cargo install sea-orm-cli --version 1.1.19 --locked
RUN rustup component add rustfmt clippy

EXPOSE 8081

ENV RUST_BACKTRACE=1
RUN echo 'alias seaorm="sea-orm-cli"' >> /home/${USERNAME}/.bashrc
USER ${USERNAME}

ENTRYPOINT ["/usr/local/bin/dev-entrypoint.sh"]
CMD ["sleep"]
