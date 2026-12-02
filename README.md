# Ferrum

Ferrum is a native macOS workspace for administering Linux servers. It connects directly over SSH and SFTP. The server needs an SSH daemon and the Linux tools used by the views you open.

## Build and run

On Apple Silicon, use a current stable Rust toolchain and the macOS SDK. Cargo needs access to crates.io for the first build. GPUI compiles the Metal shaders at runtime in this configuration.

```sh
cargo run --release
```

Build the Finder-launchable app bundle with this command.

```sh
./scripts/package-macos.sh
```

Open `target/Ferrum.app` in Finder or copy it to Applications. The bundle includes the Rust executable and its icon, and the interface uses the macOS system font. The build is ad hoc signed for local use. Distributing it as a download generally requires Developer ID signing and Apple notarization.

To update an installed copy, quit Ferrum, rebuild, and copy the new bundle into Applications. Choose **Replace** when Finder asks. Server profiles and credentials are stored outside the app bundle.

## Connect to a server

To add a server, enter its hostname or IP address and choose Password or SSH key. Set a custom name and description on either the add or edit form. An empty name defaults to the hostname, and the description appears in Overview. A bare hostname uses your Mac username. Use `deploy@server.example.com` for another username and append `:2222` for a custom port. For IPv6 with a custom port, use brackets, as in `deploy@[2001:db8::1]:2222`.

On the first connection Ferrum displays the server's SSH host-key fingerprint. Confirm it with an administrator or at the server console, for example with `ssh-keygen -lf /etc/ssh/ssh_host_ed25519_key.pub`. After you approve it, Ferrum saves that fingerprint and checks it before authenticating. If the key changes, Ferrum blocks the connection. After verifying an expected rotation, use **Edit server → More options → Forget trusted host key** and reconnect to review the new fingerprint.

For SSH key authentication, choose an existing private key and enter its passphrase if the key is encrypted. SQLite stores server profiles and deployment recipes under `~/Library/Application Support/Ferrum`. Passwords and key passphrases live in macOS Keychain. Private-key files remain at their original paths.

## Workspace

| View | Available operations |
| --- | --- |
| Overview | Sample CPU, memory, root disk, network, load averages, and uptime every three seconds while viewing Overview. Show recent metrics, running services and containers, journal entries, and disk or service alerts. Disk estimates require at least 15 minutes of sustained sampled growth. |
| Services | Inspect loaded systemd units, start, stop, restart, enable, disable, view unit configuration, edit a readable unit file and reload systemd. |
| Docker | Start, stop and restart containers. Pull, inspect and remove images. Create, inspect and remove volumes. Start, stop and restart discovered Compose projects. |
| Files | Browse remote directories, transfer regular files with macOS file panels and edit UTF-8 files up to 1 MiB. Editing uses OpenSSH's atomic SFTP rename extension. |
| Logs | Follow the system journal or a remote log file and filter the retained lines. |
| Terminal | Open multiple interactive PTY tabs with ANSI colors, scrollback and paste. |
| Deployments | Save a recipe per server, run a fast-forward-only Git pull and execute optional build, migration and restart commands in order. A failure stops the run. |

Ferrum keeps one selected server connected at a time. Last successful SSH and deployment outcomes are saved per profile. Overview retains the most recent sample after disconnecting and labels it as historical. Remote operations run with the SSH user's existing permissions. The services and Docker views require systemd and Docker respectively. Compose actions require the Docker Compose plugin and accessible project files.

## Roadmap

- **Service drill-down.** Open a failed systemd unit from Overview to see its status, last exit code, and recent unit logs. Restart it from the same view.
- **Metric history.** Retain 24 hours of CPU, RAM, disk, and network samples locally. Display sample times when viewing history offline.
- **Command palette.** Use `⌘K` to jump to a server, service, file path, workspace view, or terminal tab.
- **Multi-server sessions.** Keep terminals alive while switching servers. Show active SSH sessions and support optional idle disconnects.
- **Deployment history.** Keep each run's duration, failed step, and output alongside the last successful run.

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
