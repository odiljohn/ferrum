# Ferrum

Ferrum is a native macOS workspace for administering Linux servers. It connects directly over SSH and SFTP. The server needs an SSH daemon and the Linux tools used by the views you open.

## Build and run

On Apple Silicon, use a current stable Rust toolchain and the macOS SDK. Cargo needs access to crates.io for the first build. GPUI compiles the Metal shaders at runtime in this configuration.

```sh
cargo run --release
```

To add a server, enter its hostname or IP address and choose Password or SSH key. A bare hostname uses your Mac username. Use `deploy@server.example.com` for another username and append `:2222` for a custom port. For IPv6 with a custom port, use brackets, as in `deploy@[2001:db8::1]:2222`.

On the first connection Ferrum displays the server's SSH host-key fingerprint. Confirm it with an administrator or at the server console, for example with `ssh-keygen -lf /etc/ssh/ssh_host_ed25519_key.pub`. After you approve it, Ferrum saves that fingerprint and checks it before authenticating. If the key changes, Ferrum blocks the connection. After verifying an expected rotation, use **Edit server → More options → Forget trusted host key** and reconnect to review the new fingerprint.

For SSH key authentication, choose an existing private key and enter its passphrase if the key is encrypted. SQLite stores server profiles and deployment recipes under `~/Library/Application Support/Ferrum`. Passwords and key passphrases live in macOS Keychain. Private-key files remain at their original paths.

## Workspace

| View | Available operations |
| --- | --- |
| Overview | Three-second sampling of CPU, memory, root filesystem, network and uptime. The process table uses Linux `ps` CPU and memory figures. |
| Services | Inspect loaded systemd units, start, stop, restart, enable, disable, view unit configuration, edit a readable unit file and reload systemd. |
| Docker | Start, stop and restart containers. Pull, inspect and remove images. Create, inspect and remove volumes. Start, stop and restart discovered Compose projects. |
| Files | Browse remote directories, transfer regular files with macOS file panels and edit UTF-8 files up to 1 MiB. Editing uses OpenSSH's atomic SFTP rename extension. |
| Logs | Follow the system journal or a remote log file and filter the retained lines. |
| Terminal | Open multiple interactive PTY tabs with ANSI colors, scrollback and paste. |
| Deployments | Save a recipe per server, run a fast-forward-only Git pull and execute optional build, migration and restart commands in order. A failure stops the run. |

Ferrum keeps one selected server connected at a time. Remote operations run with the SSH user's existing permissions. The services and Docker views require systemd and Docker respectively. Compose actions require the Docker Compose plugin and accessible project files.

## Development checks

```sh
cargo fmt --all -- --check
cargo check
cargo test
```

For an isolated development launch, set `FERRUM_DATA_DIR` to a writable test directory. The Linux metric tests can also run without downloading dependencies.

```sh
rustc --test --edition 2024 src/monitor.rs -o /tmp/ferrum-monitor-tests
/tmp/ferrum-monitor-tests
```
