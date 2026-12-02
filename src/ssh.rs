use std::{
    path::PathBuf,
    sync::{Arc, Mutex},
    time::Duration,
};

use anyhow::{Context, Result, bail, ensure};
use russh::{
    Channel, ChannelMsg,
    client::{self, Msg},
    keys::{HashAlg, PrivateKeyWithHashAlg, PublicKeyOrCertificate, load_secret_key},
};
use russh_sftp::client::SftpSession;
use tokio::{sync::mpsc, time::timeout};
use uuid::Uuid;

use crate::store::{self, Profile, Recipe};

const OPEN_TIMEOUT: Duration = Duration::from_secs(20);
const MAX_OUTPUT: usize = 1024 * 1024;

#[derive(Debug, thiserror::Error)]
pub(crate) enum ConnectionError {
    #[error("The server presented an unrecognized SSH host key: {0}")]
    UnknownHost(String),
    #[error(
        "The SSH host key changed. The server presented {0}. Verify the change before forgetting the saved host key in Edit server."
    )]
    HostKeyChanged(String),
    #[error("The server rejected SSH authentication")]
    Authentication,
}

struct Verifier {
    expected: String,
    observed: Arc<Mutex<Option<String>>>,
}

impl client::Handler for Verifier {
    type Error = russh::Error;

    async fn check_server_key(
        &mut self,
        host_key: &PublicKeyOrCertificate,
    ) -> Result<bool, Self::Error> {
        let fingerprint = host_key
            .public_key()
            .fingerprint(HashAlg::Sha256)
            .to_string();
        let matches = fingerprint == self.expected;
        if !matches && let Ok(mut observed) = self.observed.lock() {
            *observed = Some(fingerprint);
        }
        Ok(matches)
    }
}

#[derive(Clone)]
pub struct Session(Arc<client::Handle<Verifier>>);

impl Session {
    pub async fn connect(profile: Profile) -> Result<Self> {
        let observed = Arc::new(Mutex::new(None));
        let verifier = Verifier {
            expected: profile.fingerprint.clone(),
            observed: observed.clone(),
        };
        let config = client::Config {
            keepalive_interval: Some(Duration::from_secs(15)),
            keepalive_max: 3,
            ..Default::default()
        };
        let result = timeout(
            OPEN_TIMEOUT,
            client::connect(
                Arc::new(config),
                (profile.host.as_str(), profile.port),
                verifier,
            ),
        )
        .await
        .context("SSH connection timed out")?;
        let mut handle = match result {
            Ok(handle) => handle,
            Err(error) => {
                if let Some(actual) = observed.lock().ok().and_then(|value| value.clone()) {
                    let error = if profile.fingerprint.is_empty() {
                        ConnectionError::UnknownHost(actual)
                    } else {
                        ConnectionError::HostKeyChanged(actual)
                    };
                    return Err(error.into());
                }
                return Err(error).context("SSH handshake failed");
            }
        };
        let for_auth = profile.clone();
        let (secret, key) = tokio::task::spawn_blocking(move || -> Result<_> {
            let secret = store::credential(&for_auth.credential_id)?;
            let key = if for_auth.key_path.is_empty() {
                None
            } else {
                let path = local_path(&for_auth.key_path)?;
                let passphrase = secret
                    .as_ref()
                    .map(|s| std::str::from_utf8(s))
                    .transpose()?;
                Some(
                    load_secret_key(path, passphrase)
                        .context("Could not load the SSH private key")?,
                )
            };
            Ok((secret, key))
        })
        .await??;
        let accepted = timeout(OPEN_TIMEOUT, async {
            let auth = if let Some(key) = key {
                let hash = if key.algorithm().is_rsa() {
                    match handle.best_supported_rsa_hash().await? {
                        Some(Some(hash)) => Some(hash),
                        Some(None) => bail!("Server does not support RSA SHA-2 signatures"),
                        None => Some(HashAlg::Sha256),
                    }
                } else {
                    None
                };
                handle
                    .authenticate_publickey(
                        profile.user,
                        PrivateKeyWithHashAlg::new(Arc::new(key), hash),
                    )
                    .await?
            } else {
                let password = secret.as_ref().context("This profile has no password")?;
                handle
                    .authenticate_password(profile.user, std::str::from_utf8(password)?)
                    .await?
            };
            Ok::<_, anyhow::Error>(auth.success())
        })
        .await
        .context("SSH authentication timed out")??;
        ensure!(accepted, ConnectionError::Authentication);
        tracing::info!("SSH session connected");
        Ok(Self(Arc::new(handle)))
    }

    pub fn is_closed(&self) -> bool {
        self.0.is_closed()
    }

    pub async fn disconnect(&self) {
        let _ = timeout(
            Duration::from_secs(2),
            self.0
                .disconnect(russh::Disconnect::ByApplication, "Ferrum disconnected", ""),
        )
        .await;
    }

    async fn channel(&self) -> Result<Channel<Msg>> {
        Ok(timeout(OPEN_TIMEOUT, self.0.channel_open_session())
            .await
            .context("Opening an SSH channel timed out")??)
    }

    pub async fn exec(&self, command: &str) -> Result<String> {
        self.exec_for(command, OPEN_TIMEOUT, false).await
    }

    pub async fn exec_action(&self, command: &str) -> Result<String> {
        self.exec_for(command, Duration::from_secs(300), false)
            .await
    }

    async fn exec_for(
        &self,
        command: &str,
        limit: Duration,
        include_stderr: bool,
    ) -> Result<String> {
        let mut channel = self.channel().await?;
        let output = timeout(limit, async {
            channel.exec(true, command).await?;
            channel.eof().await?;
            let mut stdout = Vec::new();
            let mut stderr = Vec::new();
            let mut status = None;
            while let Some(event) = channel.wait().await {
                match event {
                    ChannelMsg::Data { data } => append(&mut stdout, &data)?,
                    ChannelMsg::ExtendedData { data, .. } => append(&mut stderr, &data)?,
                    ChannelMsg::ExitStatus { exit_status } => status = Some(exit_status),
                    ChannelMsg::Failure => bail!("The server refused the remote command"),
                    ChannelMsg::Close => break,
                    _ => {}
                }
            }
            let details = String::from_utf8_lossy(&stderr);
            if status != Some(0) {
                let message = if details.trim().is_empty() {
                    String::from_utf8_lossy(&stdout)
                } else {
                    details
                };
                let message: String = message.trim().chars().take(1500).collect();
                bail!(
                    "Remote command failed ({}){}",
                    status.map_or_else(|| "no exit status".into(), |code| format!("exit {code}")),
                    if message.is_empty() {
                        String::new()
                    } else {
                        format!(" · {message}")
                    }
                );
            }
            let mut output = String::from_utf8_lossy(&stdout).into_owned();
            if include_stderr && !stderr.is_empty() {
                if !output.is_empty() && !output.ends_with('\n') {
                    output.push('\n');
                }
                output.push_str(&details);
            }
            Ok(output)
        })
        .await;
        let _ = timeout(Duration::from_secs(2), channel.close()).await;
        output
            .context("Remote command timed out")
            .and_then(|result| result)
    }

    pub async fn follow(
        &self,
        command: String,
        sender: mpsc::Sender<Vec<u8>>,
        mut stop: tokio::sync::oneshot::Receiver<()>,
    ) -> Result<()> {
        let mut channel = self.channel().await?;
        let result = async {
            channel.exec(true, command).await?;
            channel.eof().await?;
            loop {
                let event = tokio::select! {
                    _ = &mut stop => return Ok(()),
                    event = channel.wait() => event,
                };
                let data = match event {
                    Some(ChannelMsg::Data { data } | ChannelMsg::ExtendedData { data, .. }) => data,
                    Some(ChannelMsg::Failure) => bail!("The server refused the log command"),
                    Some(ChannelMsg::ExitStatus { exit_status }) if exit_status != 0 => {
                        bail!("Log stream exited with status {exit_status}");
                    }
                    Some(ChannelMsg::Close) | None => return Ok(()),
                    _ => continue,
                };
                tokio::select! {
                    _ = &mut stop => return Ok(()),
                    sent = sender.send(data.to_vec()) => {
                        if sent.is_err() { return Ok(()); }
                    }
                }
            }
        }
        .await;
        let _ = timeout(Duration::from_secs(2), channel.close()).await;
        result
    }

    pub async fn terminal(
        &self,
        cols: u32,
        rows: u32,
        mut input: mpsc::Receiver<TerminalInput>,
        output: mpsc::Sender<Vec<u8>>,
        mut stop: tokio::sync::oneshot::Receiver<()>,
    ) -> Result<()> {
        let channel = self.channel().await?;
        let (mut reader, writer) = channel.split();
        let result = async {
            let setup = async {
                writer
                    .request_pty(true, "xterm-256color", cols, rows, 0, 0, &[])
                    .await?;
                wait_for_terminal_reply(&mut reader, &output)
                    .await
                    .context("PTY request failed")?;
                writer.request_shell(true).await?;
                wait_for_terminal_reply(&mut reader, &output)
                    .await
                    .context("Shell request failed")?;
                Ok::<_, anyhow::Error>(())
            };
            tokio::select! {
                reply = timeout(OPEN_TIMEOUT, setup) => reply.context("Starting the shell timed out")??,
                _ = &mut stop => return Ok(()),
            }
            let receive = async {
                while let Some(event) = reader.wait().await {
                    match event {
                        ChannelMsg::Data { data } | ChannelMsg::ExtendedData { data, .. } => {
                            if output.send(data.to_vec()).await.is_err() {
                                break;
                            }
                        }
                        ChannelMsg::Close | ChannelMsg::Eof => break,
                        _ => {}
                    }
                }
                Ok::<_, anyhow::Error>(())
            };
            let send = async {
                while let Some(message) = input.recv().await {
                    match message {
                        TerminalInput::Bytes(data) => writer.data_bytes(data).await?,
                        TerminalInput::Resize(cols, rows) => {
                            writer.window_change(cols, rows, 0, 0).await?
                        }
                    }
                }
                Ok::<_, anyhow::Error>(())
            };
            tokio::select! {
                result = receive => result,
                result = send => result,
                _ = &mut stop => Ok(()),
            }
        }
        .await;
        let _ = timeout(Duration::from_secs(2), writer.close()).await;
        result
    }

    pub async fn sftp(&self) -> Result<SftpSession> {
        let channel = self.channel().await?;
        channel.request_subsystem(true, "sftp").await?;
        Ok(
            timeout(OPEN_TIMEOUT, SftpSession::new(channel.into_stream()))
                .await
                .context("Starting SFTP timed out")??,
        )
    }

    pub async fn deploy(&self, recipe: Recipe, progress: mpsc::Sender<String>) -> Result<()> {
        ensure!(
            recipe.directory.starts_with('/'),
            "Enter the absolute path to the remote Git checkout"
        );
        let directory = quote(&recipe.directory);
        let steps = [
            ("Git pull", "GIT_TERMINAL_PROMPT=0 git pull --ff-only"),
            ("Build", recipe.build.trim()),
            ("Migrate", recipe.migrate.trim()),
            ("Restart", recipe.restart.trim()),
        ];
        for (name, script) in steps.into_iter().filter(|(_, script)| !script.is_empty()) {
            progress.send(format!("▸ {name}\n")).await?;
            // Each recipe step is intentional shell input. Passing it as a single argument
            // preserves user-written pipelines and confines the directory to a literal path.
            let command = format!("cd {directory} && sh -c {}", quote(script));
            let output = self
                .exec_for(&command, Duration::from_secs(15 * 60), true)
                .await
                .with_context(|| format!("{name} failed"))?;
            if !output.is_empty() {
                progress.send(output).await?;
            }
        }
        Ok(())
    }
}

async fn wait_for_terminal_reply(
    channel: &mut russh::ChannelReadHalf,
    output: &mpsc::Sender<Vec<u8>>,
) -> Result<()> {
    loop {
        match channel.wait().await {
            Some(ChannelMsg::Success) => return Ok(()),
            Some(ChannelMsg::Failure) => bail!("The SSH server refused the request"),
            Some(ChannelMsg::Close) | None => {
                bail!("The SSH channel closed before the server replied")
            }
            Some(ChannelMsg::Data { data } | ChannelMsg::ExtendedData { data, .. }) => {
                output
                    .send(data.to_vec())
                    .await
                    .context("The terminal tab closed")?;
            }
            // OpenSSH can adjust the channel window before acknowledging the shell.
            _ => {}
        }
    }
}

pub enum TerminalInput {
    Bytes(Vec<u8>),
    Resize(u32, u32),
}

pub fn parse_address(address: &str, default_user: &str) -> Result<(String, u16, String)> {
    let (user, address) = address.rsplit_once('@').unwrap_or((default_user, address));
    ensure!(
        !user.is_empty()
            && !user.contains(['@', '/', ':'])
            && !user.chars().any(|c| c.is_whitespace() || c.is_control()),
        "Enter an SSH username as user@host"
    );

    let (host, port) = if let Some(address) = address.strip_prefix('[') {
        let (host, suffix) = address
            .split_once(']')
            .context("Close the IPv6 address with ]")?;
        ensure!(
            host.parse::<std::net::Ipv6Addr>().is_ok(),
            "Enter a valid IPv6 address"
        );
        let port = if suffix.is_empty() {
            None
        } else {
            Some(
                suffix
                    .strip_prefix(':')
                    .context("Enter the port after the closing bracket")?,
            )
        };
        (host, port)
    } else if address.parse::<std::net::Ipv6Addr>().is_ok() {
        (address, None)
    } else {
        address
            .split_once(':')
            .map_or((address, None), |(host, port)| (host, Some(port)))
    };
    ensure!(
        !host.is_empty()
            && !host.contains(['/', '@', '[', ']', '?', '#'])
            && !host.chars().any(|c| c.is_whitespace() || c.is_control()),
        "Enter a hostname or IP address"
    );
    let port = match port {
        Some(port) => port
            .parse::<u16>()
            .ok()
            .filter(|port| *port != 0)
            .context("Enter an SSH port between 1 and 65535")?,
        None => 22,
    };
    Ok((host.to_owned(), port, user.to_owned()))
}

pub fn quote(value: &str) -> String {
    format!("'{}'", value.replace('\'', "'\"'\"'"))
}

pub fn local_path(value: &str) -> Result<PathBuf> {
    if let Some(rest) = value.strip_prefix("~/") {
        let home = std::env::var_os("HOME").context("HOME is unavailable")?;
        return Ok(PathBuf::from(home).join(rest));
    }
    let path = PathBuf::from(value);
    ensure!(
        path.is_absolute(),
        "Enter an absolute local path or a path starting with ~/"
    );
    Ok(path)
}

pub fn unique_file_name() -> String {
    format!(".ferrum-{}.part", Uuid::new_v4())
}

fn append(target: &mut Vec<u8>, data: &[u8]) -> Result<()> {
    ensure!(
        target.len() + data.len() <= MAX_OUTPUT,
        "Remote output exceeded 1 MiB"
    );
    target.extend_from_slice(data);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use russh::{
        ChannelId,
        keys::{Algorithm, PrivateKey, key::safe_rng},
        server,
    };

    struct Fixture {
        refuse_shell: bool,
    }

    impl server::Handler for Fixture {
        type Error = russh::Error;

        async fn auth_password(
            &mut self,
            user: &str,
            password: &str,
        ) -> Result<server::Auth, Self::Error> {
            Ok(if user == "fixture" && password == "fixture-password" {
                server::Auth::Accept
            } else {
                server::Auth::reject()
            })
        }

        async fn channel_open_session(
            &mut self,
            _channel: Channel<server::Msg>,
            reply: server::ChannelOpenHandle,
            _session: &mut server::Session,
        ) -> Result<(), Self::Error> {
            let _ = reply.accept().await;
            Ok(())
        }

        async fn pty_request(
            &mut self,
            channel: ChannelId,
            _term: &str,
            _cols: u32,
            _rows: u32,
            _pixel_width: u32,
            _pixel_height: u32,
            _modes: &[(russh::Pty, u32)],
            session: &mut server::Session,
        ) -> Result<(), Self::Error> {
            session.channel_success(channel)
        }

        async fn shell_request(
            &mut self,
            channel: ChannelId,
            session: &mut server::Session,
        ) -> Result<(), Self::Error> {
            if self.refuse_shell {
                return session.channel_failure(channel);
            }
            session.data(channel, b"opening shell\r\n".as_slice())?;
            session.channel_success(channel)
        }

        async fn data(
            &mut self,
            channel: ChannelId,
            data: &[u8],
            session: &mut server::Session,
        ) -> Result<(), Self::Error> {
            session.data(channel, data.to_vec())?;
            session.eof(channel)?;
            session.close(channel)
        }

        async fn exec_request(
            &mut self,
            channel: ChannelId,
            command: &[u8],
            session: &mut server::Session,
        ) -> Result<(), Self::Error> {
            session.channel_success(channel)?;
            let output: Option<&[u8]> = match command {
                b"fixture-ok" => Some(b"sample output\n"),
                command if command.starts_with(b"LC_ALL=C systemctl list-units") => Some(
                    b"app.service loaded active running App\ndb.service loaded failed failed Database\n",
                ),
                command if command.starts_with(b"docker ps") => Some(b"abc123\nxyz456\n"),
                command if command.starts_with(b"journalctl ") => Some(
                    br#"{"MESSAGE":"Database failed","SYSLOG_IDENTIFIER":"db","PRIORITY":"3","__REALTIME_TIMESTAMP":"42000000"}"#,
                ),
                _ => None,
            };
            if let Some(output) = output {
                session.data(channel, output)?;
                session.exit_status_request(channel, 0)?;
            } else {
                session.extended_data(channel, 1, b"sample error\n".as_slice())?;
                session.exit_status_request(channel, 3)?;
            }
            session.eof(channel)?;
            session.close(channel)
        }
    }

    async fn fixture(
        expected: Option<&str>,
        refuse_shell: bool,
    ) -> (
        Result<client::Handle<Verifier>, russh::Error>,
        Option<String>,
        String,
    ) {
        let key = PrivateKey::random(&mut safe_rng(), Algorithm::Ed25519).unwrap();
        let actual = key.public_key().fingerprint(HashAlg::Sha256).to_string();
        let config = server::Config {
            keys: vec![key],
            ..Default::default()
        };
        let (left, right) = tokio::io::duplex(64 * 1024);
        tokio::spawn(async move {
            if let Ok(session) =
                server::run_stream(Arc::new(config), left, Fixture { refuse_shell }).await
            {
                let _ = session.await;
            }
        });
        let observed = Arc::new(Mutex::new(None));
        let verifier = Verifier {
            expected: expected.unwrap_or(&actual).to_owned(),
            observed: observed.clone(),
        };
        let handle = timeout(
            Duration::from_secs(5),
            client::connect_stream(Arc::new(client::Config::default()), right, verifier),
        )
        .await
        .unwrap();
        let observed = observed.lock().unwrap().clone();
        (handle, observed, actual)
    }

    async fn authenticated_fixture(refuse_shell: bool) -> Session {
        let (handle, _, _) = fixture(None, refuse_shell).await;
        let mut handle = handle.unwrap();
        assert!(
            handle
                .authenticate_password("fixture", "fixture-password")
                .await
                .unwrap()
                .success()
        );
        Session(Arc::new(handle))
    }

    #[test]
    fn parses_short_addresses_usernames_custom_ports_and_ipv6() {
        for (input, host, port, user) in [
            ("server.example.com", "server.example.com", 22, "local"),
            ("root@192.0.2.1", "192.0.2.1", 22, "root"),
            (
                "server.example.com:2222",
                "server.example.com",
                2222,
                "local",
            ),
            ("deploy@[2001:db8::1]:2222", "2001:db8::1", 2222, "deploy"),
            ("2001:db8::1", "2001:db8::1", 22, "local"),
        ] {
            assert_eq!(
                parse_address(input, "local").unwrap(),
                (host.into(), port, user.into())
            );
        }
        for input in [
            "@host",
            "ssh://host",
            "host:0",
            "host:65536",
            "user@@host",
            "user@[::1",
            "some host",
        ] {
            assert!(parse_address(input, "local").is_err(), "{input}");
        }
    }

    #[tokio::test]
    async fn discovers_an_unpinned_key_without_authenticating() {
        let (session, observed, actual) = fixture(Some(""), false).await;
        assert!(session.is_err());
        assert_eq!(observed.as_deref(), Some(actual.as_str()));
    }

    #[tokio::test]
    async fn rejects_mismatched_host_key_during_handshake() {
        let (session, observed, actual) = fixture(Some("different fingerprint"), false).await;
        assert!(session.is_err());
        assert_eq!(observed.as_deref(), Some(actual.as_str()));
    }

    #[tokio::test]
    async fn produces_remote_output_and_reports_failed_commands() {
        let session = authenticated_fixture(false).await;
        assert_eq!(session.exec("fixture-ok").await.unwrap(), "sample output\n");
        let error = session.exec("fixture-error").await.unwrap_err().to_string();
        assert!(error.contains("exit 3"));
        assert!(error.contains("sample error"));
        session.disconnect().await;
    }

    #[tokio::test]
    async fn collects_overview_services_containers_and_journal_from_ssh() {
        let session = authenticated_fixture(false).await;
        let overview = timeout(
            Duration::from_secs(5),
            crate::operations::overview_details(&session),
        )
        .await
        .unwrap();
        let services = overview.services.unwrap();
        assert_eq!(services.running, 1);
        assert_eq!(services.failed, ["db.service"]);
        assert_eq!(overview.docker.unwrap(), 2);
        let journal = overview.journal.unwrap();
        assert_eq!(journal.len(), 1);
        assert_eq!(journal[0].source, "db");
        assert_eq!(journal[0].text, "Database failed");
        assert_eq!(journal[0].priority, Some(3));
        assert_eq!(journal[0].time, Some(42));
        session.disconnect().await;
    }

    #[tokio::test]
    async fn starts_terminal_when_output_arrives_before_shell_acknowledgment() {
        let session = authenticated_fixture(false).await;
        let (keys, input) = mpsc::channel(4);
        let (output, mut frames) = mpsc::channel(4);
        let (_stop, stopped) = tokio::sync::oneshot::channel();
        timeout(Duration::from_secs(5), async {
            let interaction = async {
                assert_eq!(frames.recv().await.unwrap(), b"opening shell\r\n");
                keys.send(TerminalInput::Bytes(b"echo\r".to_vec()))
                    .await
                    .unwrap();
                assert_eq!(frames.recv().await.unwrap(), b"echo\r");
            };
            let (terminal, ()) = tokio::join!(
                session.terminal(80, 24, input, output, stopped),
                interaction
            );
            terminal.unwrap();
        })
        .await
        .unwrap();
        session.disconnect().await;
    }

    #[tokio::test]
    async fn reports_explicit_shell_refusal() {
        let session = authenticated_fixture(true).await;
        let (_keys, input) = mpsc::channel(4);
        let (output, _frames) = mpsc::channel(4);
        let (_stop, stopped) = tokio::sync::oneshot::channel();
        let error = timeout(
            Duration::from_secs(5),
            session.terminal(80, 24, input, output, stopped),
        )
        .await
        .unwrap()
        .unwrap_err();
        assert_eq!(
            format!("{error:#}"),
            "Shell request failed: The SSH server refused the request"
        );
        session.disconnect().await;
    }
}
