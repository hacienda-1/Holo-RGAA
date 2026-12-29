# Base image of the "docker-ssh" per-workspace environment (see README.md).
# Agent sign-in is NOT in this image: docker-auth.sh commits it as a second layer.
FROM ubuntu:24.04

ENV DEBIAN_FRONTEND=noninteractive
# Build deps match CI (CLAUDE.md "System packages"); nodejs/npm for the JS probe harnesses.
RUN apt-get update && apt-get install -y --no-install-recommends \
      openssh-server git curl ca-certificates build-essential pkg-config libssl-dev \
      protobuf-compiler cmake clang lld mold nodejs npm python3 \
    && rm -rf /var/lib/apt/lists/* \
    # The package generated host keys; each container must make its own (entrypoint).
    && rm -f /etc/ssh/ssh_host_*

# rustup only: rgaa-rs/rust-toolchain.toml pins and installs the real toolchain on first cargo run.
RUN curl -fsSL https://sh.rustup.rs | sh -s -- -y --profile minimal --default-toolchain none \
    && curl -fsSL https://claude.ai/install.sh | bash

# SSH sessions get their PATH from pam_env, not from Docker's ENV.
RUN echo 'PATH="/root/.local/bin:/root/.cargo/bin:/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin"' > /etc/environment \
    && printf 'PermitRootLogin prohibit-password\nPasswordAuthentication no\nKbdInteractiveAuthentication no\n' \
       > /etc/ssh/sshd_config.d/orca.conf \
    && git config --system credential.https://github.com.helper orca-env
ENV PATH="/root/.local/bin:/root/.cargo/bin:${PATH}"

COPY entrypoint.sh /usr/local/bin/orca-docker-ssh-entrypoint
COPY git-credential-orca-env /usr/local/bin/git-credential-orca-env
RUN chmod 755 /usr/local/bin/orca-docker-ssh-entrypoint /usr/local/bin/git-credential-orca-env

EXPOSE 22
ENTRYPOINT ["/usr/local/bin/orca-docker-ssh-entrypoint"]
