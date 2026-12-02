use std::{
    collections::VecDeque,
    future::Future,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

use anyhow::{Context as _, Result, ensure};
use gpui::*;
use gpui_component::input::InputState;
use tokio::{
    runtime::Handle,
    sync::{mpsc, oneshot},
};
use uuid::Uuid;
use zeroize::Zeroizing;

use crate::{
    monitor::{self, Metrics, Snapshot},
    operations::{self, Docker, DockerItem, Listing, RemoteText, Unit},
    ssh::{ConnectionError, Session, local_path, parse_address, quote},
    store::{Profile, Recipe, Store},
    terminal::{Shell, Viewport},
};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Page {
    Overview,
    Services,
    Docker,
    Files,
    Logs,
    Terminal,
    Deployments,
}

impl Page {
    pub const ALL: [Self; 7] = [
        Self::Overview,
        Self::Services,
        Self::Docker,
        Self::Files,
        Self::Logs,
        Self::Terminal,
        Self::Deployments,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Overview => "Overview",
            Self::Services => "Services",
            Self::Docker => "Docker",
            Self::Files => "Files",
            Self::Logs => "Logs",
            Self::Terminal => "Terminal",
            Self::Deployments => "Deployments",
        }
    }

    pub fn icon(self) -> &'static str {
        match self {
            Self::Overview => "◫",
            Self::Services => "≋",
            Self::Docker => "◇",
            Self::Files => "▱",
            Self::Logs => "≡",
            Self::Terminal => ">_",
            Self::Deployments => "↗",
        }
    }

    pub fn description(self) -> &'static str {
        match self {
            Self::Overview => "Resource usage and active processes",
            Self::Services => "Systemd units and service configuration",
            Self::Docker => "Containers, images, volumes and Compose projects",
            Self::Files => "Browse and transfer files over SFTP",
            Self::Logs => "Follow the system journal or an application log",
            Self::Terminal => "Interactive SSH shells",
            Self::Deployments => "Run a saved sequence on this server",
        }
    }
}

pub struct ProfileForm {
    pub id: Option<String>,
    pub address: Entity<InputState>,
    pub name: Entity<InputState>,
    pub group: Entity<InputState>,
    pub key_path: Entity<InputState>,
    pub secret: Entity<InputState>,
    pub use_key: bool,
    pub show_options: bool,
}

pub fn input(
    window: &mut Window,
    cx: &mut App,
    hint: &'static str,
    value: &str,
) -> Entity<InputState> {
    cx.new(|cx| {
        InputState::new(window, cx)
            .placeholder(hint)
            .default_value(value.to_owned())
    })
}

pub fn multi_input(
    window: &mut Window,
    cx: &mut App,
    hint: &'static str,
    value: &str,
) -> Entity<InputState> {
    cx.new(|cx| {
        InputState::new(window, cx)
            .multi_line(true)
            .rows(13)
            .placeholder(hint)
            .default_value(value.to_owned())
    })
}

pub fn text(field: &Entity<InputState>, cx: &App) -> String {
    field.read(cx).value().to_string()
}

pub fn set(
    field: &Entity<InputState>,
    value: impl Into<SharedString>,
    window: &mut Window,
    cx: &mut App,
) {
    field.update(cx, |field, cx| field.set_value(value.into(), window, cx));
}

#[derive(Clone)]
pub struct Confirmation {
    pub title: String,
    pub detail: String,
    pub action: Action,
}

#[derive(Clone)]
pub enum Action {
    Remove(Profile),
    TrustHost(Profile, String),
    ForgetHost(Profile),
    Command(String),
    Deploy(Recipe),
}

pub struct Workspace {
    runtime: Handle,
    store: Arc<Mutex<Store>>,
    pub profiles: Vec<Profile>,
    pub selected: Option<String>,
    pub form: Option<ProfileForm>,
    pub confirmation: Option<Confirmation>,
    pub page: Page,
    previous_pages: Vec<Page>,
    pub session: Option<Session>,
    pub connecting: bool,
    connection_id: u64,
    connecting_job: Option<tokio::task::AbortHandle>,
    pub busy: bool,
    pub error: Option<String>,
    pub notice: Option<String>,
    pub metrics_error: Option<String>,
    pub metrics: Option<Metrics>,
    pub history: VecDeque<f64>,
    pub units: Vec<Unit>,
    pub docker_kind: Docker,
    pub docker: Vec<DockerItem>,
    pub docker_resource: Entity<InputState>,
    pub detail: Option<String>,
    pub listing: Option<Listing>,
    pub remote_path: Entity<InputState>,
    pub editor: Option<(RemoteText, Entity<InputState>)>,
    pub log_source: Entity<InputState>,
    pub log_filter: Entity<InputState>,
    pub log_lines: VecDeque<String>,
    pub log_scroll: ScrollHandle,
    log_buffer: Vec<u8>,
    pub log_stop: Option<oneshot::Sender<()>>,
    log_id: u64,
    pub shells: Vec<Shell>,
    pub active_shell: Option<u64>,
    shell_id: u64,
    pub terminal_focus: FocusHandle,
    pub deploy_directory: Entity<InputState>,
    pub deploy_build: Entity<InputState>,
    pub deploy_migrate: Entity<InputState>,
    pub deploy_restart: Entity<InputState>,
    pub deploy_output: VecDeque<String>,
    pub deploying: bool,
}

impl Workspace {
    pub fn new(
        store: Store,
        profiles: Vec<Profile>,
        runtime: Handle,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let selected = profiles.first().map(|profile| profile.id.clone());
        let store = Arc::new(Mutex::new(store));
        let log_filter = input(window, cx, "Filter visible lines", "");
        cx.observe(&log_filter, |_, _, cx| cx.notify()).detach();
        let mut workspace = Self {
            runtime,
            store,
            profiles,
            selected,
            form: None,
            confirmation: None,
            page: Page::Overview,
            previous_pages: Vec::new(),
            session: None,
            connecting: false,
            connection_id: 0,
            connecting_job: None,
            busy: false,
            error: None,
            notice: None,
            metrics_error: None,
            metrics: None,
            history: VecDeque::new(),
            units: Vec::new(),
            docker_kind: Docker::Containers,
            docker: Vec::new(),
            docker_resource: input(window, cx, "Image tag or volume name", ""),
            detail: None,
            listing: None,
            remote_path: input(window, cx, "Remote directory", "."),
            editor: None,
            log_source: input(window, cx, "System journal", ""),
            log_filter,
            log_lines: VecDeque::new(),
            log_scroll: ScrollHandle::new(),
            log_buffer: Vec::new(),
            log_stop: None,
            log_id: 0,
            shells: Vec::new(),
            active_shell: None,
            shell_id: 0,
            terminal_focus: cx.focus_handle(),
            deploy_directory: input(window, cx, "/srv/my-app", ""),
            deploy_build: input(window, cx, "Optional build command", ""),
            deploy_migrate: input(window, cx, "Optional migration command", ""),
            deploy_restart: input(window, cx, "Optional restart command", ""),
            deploy_output: VecDeque::new(),
            deploying: false,
        };
        workspace.load_recipe(window, cx);
        workspace
    }

    pub fn profile(&self) -> Option<&Profile> {
        let selected = self.selected.as_ref()?;
        self.profiles.iter().find(|profile| &profile.id == selected)
    }

    pub fn locked(&self) -> bool {
        self.busy || self.deploying
    }

    pub fn select_profile(&mut self, id: String, window: &mut Window, cx: &mut Context<Self>) {
        if self.locked() || self.selected.as_ref() == Some(&id) {
            return;
        }
        self.disconnect();
        self.form = None;
        self.confirmation = None;
        self.selected = Some(id);
        self.page = Page::Overview;
        self.previous_pages.clear();
        self.notice = None;
        self.error = None;
        self.load_recipe(window, cx);
        set(&self.remote_path, ".", window, cx);
        set(&self.docker_resource, "", window, cx);
        set(&self.log_source, "", window, cx);
        set(&self.log_filter, "", window, cx);
        cx.notify();
    }

    pub fn open_profile(&mut self, edit: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self.locked() || self.connecting || self.confirmation.is_some() {
            return;
        }
        let profile = edit.then(|| self.profile().cloned()).flatten();
        let field = |get: fn(&Profile) -> &str| profile.as_ref().map(get).unwrap_or("");
        let secret = cx.new(|cx| InputState::new(window, cx).masked(true));
        self.form = Some(ProfileForm {
            id: profile.as_ref().map(|p| p.id.clone()),
            address: input(
                window,
                cx,
                "user@server.example.com",
                &profile.as_ref().map_or_else(String::new, Profile::address),
            ),
            name: input(
                window,
                cx,
                "Uses the hostname by default",
                field(|p| &p.name),
            ),
            group: input(window, cx, "Production", field(|p| &p.group)),
            key_path: input(window, cx, "~/.ssh/id_ed25519", field(|p| &p.key_path)),
            secret,
            use_key: profile.as_ref().is_some_and(|p| !p.key_path.is_empty()),
            show_options: false,
        });
        self.notice = None;
        self.error = None;
        cx.notify();
    }

    pub fn select_auth(&mut self, use_key: bool, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(form) = &mut self.form
            && form.use_key != use_key
        {
            form.use_key = use_key;
            set(&form.secret, "", window, cx);
            cx.notify();
        }
    }

    pub fn choose_key(&self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(form) = &self.form else {
            return;
        };
        let field = form.key_path.clone();
        let picked = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("Choose an SSH private key".into()),
        });
        cx.spawn_in(window, async move |view, cx| {
            let result = picked
                .await
                .map_err(anyhow::Error::from)
                .and_then(|result| result);
            let _ = view.update_in(cx, |this, window, cx| {
                if !this
                    .form
                    .as_ref()
                    .is_some_and(|form| form.key_path == field && form.use_key)
                {
                    return;
                }
                match result {
                    Ok(Some(paths)) => {
                        if let Some(path) = paths.first() {
                            if let Some(path) = path.to_str() {
                                set(&field, path.to_owned(), window, cx);
                            } else {
                                this.fail(anyhow::anyhow!("The SSH key path must be UTF-8"), cx);
                            }
                        }
                    }
                    Ok(None) => {}
                    Err(error) => this.fail(error.context("Could not select a private key"), cx),
                }
            });
        })
        .detach();
    }

    pub fn save_profile(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(form) = &self.form else {
            return;
        };
        let result = (|| -> Result<_> {
            let value = |field| text(field, cx).trim().to_owned();
            let old = form
                .id
                .as_ref()
                .and_then(|id| self.profiles.iter().find(|p| &p.id == id));
            let adding = form.id.is_none();
            let default_user = std::env::var("USER")
                .or_else(|_| std::env::var("LOGNAME"))
                .unwrap_or_default();
            let (host, port, user) = parse_address(&value(&form.address), &default_user)?;
            let name = value(&form.name);
            let name = if name.is_empty() { host.clone() } else { name };
            let key_path = if form.use_key {
                let path = value(&form.key_path);
                ensure!(!path.is_empty(), "Choose an SSH private key");
                local_path(&path)?;
                path
            } else {
                String::new()
            };
            let credential_id = old
                .filter(|p| {
                    p.key_path == key_path && p.host == host && p.port == port && p.user == user
                })
                .and_then(|p| p.credential_id.clone());
            let secret = Zeroizing::new(text(&form.secret, cx));
            ensure!(
                !key_path.is_empty() || credential_id.is_some() || !secret.is_empty(),
                "Enter a password or select a private key"
            );
            let profile = Profile {
                id: form
                    .id
                    .clone()
                    .unwrap_or_else(|| Uuid::new_v4().to_string()),
                name,
                group: value(&form.group),
                host,
                port,
                user,
                fingerprint: String::new(),
                key_path,
                credential_id,
            };
            Ok((profile, secret, adding))
        })();
        let (profile, secret, adding) = match result {
            Ok(values) => values,
            Err(error) => {
                self.fail(error, cx);
                return;
            }
        };
        if let Some(form) = &self.form {
            set(&form.secret, "", window, cx);
        }
        let store = self.store.clone();
        self.run(
            async move {
                tokio::task::spawn_blocking(move || {
                    let mut store = store
                        .lock()
                        .map_err(|_| anyhow::anyhow!("Local database is unavailable"))?;
                    store.save(&profile, secret)?;
                    Ok((profile.id, store.profiles()?))
                })
                .await?
            },
            window,
            cx,
            move |this, (id, profiles), window, cx| {
                this.form = None;
                this.profiles = profiles;
                this.disconnect();
                this.selected = None;
                this.select_profile(id, window, cx);
                if adding {
                    this.connect(window, cx);
                } else {
                    this.notice = Some("Server profile saved".into());
                }
            },
        );
    }

    pub fn confirm(
        &mut self,
        title: impl Into<String>,
        detail: impl Into<String>,
        action: Action,
        cx: &mut Context<Self>,
    ) {
        self.confirmation = Some(Confirmation {
            title: title.into(),
            detail: detail.into(),
            action,
        });
        cx.notify();
    }

    pub fn commit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(confirmation) = self.confirmation.take() else {
            return;
        };
        match confirmation.action {
            Action::Command(command) => self.command(command, true, window, cx),
            Action::Deploy(recipe) => self.deploy(recipe, window, cx),
            Action::TrustHost(profile, fingerprint) => {
                self.update_trust(profile, fingerprint, window, cx)
            }
            Action::ForgetHost(profile) => self.update_trust(profile, String::new(), window, cx),
            Action::Remove(profile) => {
                let store = self.store.clone();
                self.run(
                    async move {
                        tokio::task::spawn_blocking(move || {
                            let mut store = store
                                .lock()
                                .map_err(|_| anyhow::anyhow!("Local database is unavailable"))?;
                            store.remove(&profile)?;
                            store.profiles()
                        })
                        .await?
                    },
                    window,
                    cx,
                    |this, profiles, window, cx| {
                        this.disconnect();
                        this.form = None;
                        this.profiles = profiles;
                        this.selected = None;
                        if let Some(profile) = this.profiles.first() {
                            this.select_profile(profile.id.clone(), window, cx);
                        }
                        this.notice = Some("Server profile removed".into());
                    },
                );
            }
        }
        cx.notify();
    }

    fn update_trust(
        &mut self,
        profile: Profile,
        fingerprint: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let accepted = !fingerprint.is_empty();
        let store = self.store.clone();
        self.run(
            async move {
                tokio::task::spawn_blocking(move || {
                    store
                        .lock()
                        .map_err(|_| anyhow::anyhow!("Local database is unavailable"))?
                        .update_host_key(&profile, &fingerprint)
                })
                .await?
            },
            window,
            cx,
            move |this, profiles, window, cx| {
                this.profiles = profiles;
                if accepted {
                    this.connect(window, cx);
                } else {
                    this.disconnect();
                    this.notice =
                        Some("Host key forgotten. Reconnect to review the server’s key.".into());
                }
            },
        );
    }

    pub fn connect(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.connecting
            || self.session.is_some()
            || self.locked()
            || self.form.is_some()
            || self.confirmation.is_some()
        {
            return;
        }
        let Some(profile) = self.profile().cloned() else {
            return;
        };
        self.connecting = true;
        self.error = None;
        self.notice = None;
        let id = self.connection_id;
        let job = self.runtime.spawn(Session::connect(profile.clone()));
        self.connecting_job = Some(job.abort_handle());
        cx.spawn_in(window, async move |view, cx| {
            let result = job
                .await
                .context("SSH worker exited")
                .and_then(|result| result);
            let _ = view.update_in(cx, |this, window, cx| {
                if this.connection_id != id {
                    return;
                }
                this.connecting = false;
                this.connecting_job = None;
                match result {
                    Ok(session) => {
                        this.session = Some(session.clone());
                        this.monitor(session, id, cx);
                        this.refresh(window, cx);
                    }
                    Err(error) => match error.downcast_ref::<ConnectionError>() {
                        Some(ConnectionError::UnknownHost(fingerprint)) => this.confirm(
                            format!("Trust {}?", profile.address()),
                            "Confirm this fingerprint with your server administrator or server console before trusting it.",
                            Action::TrustHost(profile, fingerprint.clone()),
                            cx,
                        ),
                        _ => this.fail(error, cx),
                    },
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    pub fn disconnect(&mut self) {
        self.connection_id += 1;
        if let Some(job) = self.connecting_job.take() {
            job.abort();
        }
        if let Some(session) = self.session.take() {
            self.runtime.spawn(async move {
                session.disconnect().await;
            });
        }
        self.connecting = false;
        self.metrics = None;
        self.metrics_error = None;
        self.history.clear();
        self.units.clear();
        self.docker.clear();
        self.detail = None;
        self.listing = None;
        self.editor = None;
        self.stop_logs();
        self.log_lines.clear();
        self.log_buffer.clear();
        self.shells.clear();
        self.active_shell = None;
        self.deploy_output.clear();
    }

    fn monitor(&self, session: Session, id: u64, cx: &Context<Self>) {
        let runtime = self.runtime.clone();
        let timer = cx.background_executor().clone();
        cx.spawn(async move |view, cx| {
            loop {
                let should_poll = view
                    .update(cx, |this, cx| {
                        if this.connection_id != id {
                            return None;
                        }
                        if session.is_closed() {
                            if !this.locked() {
                                this.disconnect();
                                this.error = Some("The SSH connection closed".into());
                                cx.notify();
                                return None;
                            }
                            return Some(false);
                        }
                        Some(this.page == Page::Overview && this.form.is_none())
                    })
                    .ok()
                    .flatten();
                match should_poll {
                    Some(true) => {
                        let remote = session.clone();
                        let result = runtime
                            .spawn(async move {
                                let output = remote.exec(monitor::COMMAND).await?;
                                Snapshot::parse(&output).map_err(anyhow::Error::msg)
                            })
                            .await
                            .context("Monitoring worker exited")
                            .and_then(|result: Result<_>| result);
                        let _ = view.update(cx, |this, cx| {
                            if this.connection_id != id {
                                return;
                            }
                            match result {
                                Ok(snapshot) => {
                                    let metrics = Metrics::new(
                                        snapshot,
                                        Instant::now(),
                                        this.metrics.as_ref(),
                                    );
                                    if let Some(cpu) = metrics.cpu {
                                        if this.history.len() == 36 {
                                            this.history.pop_front();
                                        }
                                        this.history.push_back(cpu);
                                    }
                                    this.metrics = Some(metrics);
                                    this.metrics_error = None;
                                }
                                Err(error) => {
                                    this.metrics_error = Some(format!("{error:#}"));
                                    this.metrics = None;
                                    this.history.clear();
                                }
                            }
                            cx.notify();
                        });
                    }
                    Some(false) => {}
                    None => break,
                }
                timer.timer(Duration::from_secs(3)).await;
            }
        })
        .detach();
    }

    pub fn can_go_back(&self) -> bool {
        self.form.is_some() || self.confirmation.is_some() || !self.previous_pages.is_empty()
    }

    pub fn go_back(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.locked() {
            return;
        }
        if self.confirmation.take().is_some() || self.form.take().is_some() {
            self.error = None;
            self.notice = None;
            cx.notify();
        } else if let Some(page) = self.previous_pages.pop() {
            self.show_page(page, window, cx);
        }
    }

    pub fn navigate(&mut self, page: Page, window: &mut Window, cx: &mut Context<Self>) {
        if self.locked() || self.form.is_some() || self.confirmation.is_some() || self.page == page
        {
            return;
        }
        if self.previous_pages.len() == 24 {
            self.previous_pages.remove(0);
        }
        self.previous_pages.push(self.page);
        self.show_page(page, window, cx);
    }

    fn show_page(&mut self, page: Page, window: &mut Window, cx: &mut Context<Self>) {
        self.page = page;
        self.detail = None;
        self.error = None;
        self.notice = None;
        self.refresh(window, cx);
        cx.notify();
    }

    pub fn refresh(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(session) = self.session.clone() else {
            return;
        };
        match self.page {
            Page::Services => self.run(
                async move { operations::services(&session).await },
                window,
                cx,
                |this, units, _, _| this.units = units,
            ),
            Page::Docker => {
                let kind = self.docker_kind;
                self.run(
                    async move { operations::docker(&session, kind).await },
                    window,
                    cx,
                    |this, items, _, _| this.docker = items,
                );
            }
            Page::Files => self.browse(text(&self.remote_path, cx), window, cx),
            _ => {}
        }
    }

    pub fn create_docker_resource(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let value = text(&self.docker_resource, cx);
        let name = value.trim();
        if name.is_empty() || name.chars().any(char::is_whitespace) {
            self.fail(
                anyhow::anyhow!("Enter an image reference or volume name"),
                cx,
            );
            return;
        }
        let base = match self.docker_kind {
            Docker::Images => "docker image pull",
            Docker::Volumes => "docker volume create",
            _ => return,
        };
        self.command(format!("{base} -- {}", quote(name)), true, window, cx);
    }

    pub fn command(
        &mut self,
        command: String,
        refresh: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(session) = self.session.clone() else {
            return;
        };
        self.run(
            async move { session.exec_action(&command).await },
            window,
            cx,
            move |this, output, window, cx| {
                if refresh {
                    this.refresh(window, cx);
                    this.notice = Some("Command completed".into());
                } else {
                    this.detail = Some(if output.trim().is_empty() {
                        "No output".into()
                    } else {
                        output
                    });
                }
            },
        );
    }

    pub fn browse(&mut self, path: String, window: &mut Window, cx: &mut Context<Self>) {
        let Some(session) = self.session.clone() else {
            return;
        };
        let path = if path.trim().is_empty() {
            ".".into()
        } else {
            path
        };
        self.run(
            async move {
                let sftp = session.sftp().await?;
                let result = operations::list(&sftp, path).await;
                let _ = sftp.close().await;
                result
            },
            window,
            cx,
            |this, listing, window, cx| {
                set(&this.remote_path, listing.path.clone(), window, cx);
                this.listing = Some(listing);
            },
        );
    }

    pub fn open_file(&mut self, path: String, window: &mut Window, cx: &mut Context<Self>) {
        let Some(session) = self.session.clone() else {
            return;
        };
        self.run(
            async move {
                let sftp = session.sftp().await?;
                let result = operations::read_text(&sftp, path).await;
                let _ = sftp.close().await;
                result
            },
            window,
            cx,
            |this, file, window, cx| {
                let field = multi_input(window, cx, "", &file.text);
                this.editor = Some((file, field));
            },
        );
    }

    pub fn configure_unit(&mut self, name: String, window: &mut Window, cx: &mut Context<Self>) {
        let Some(session) = self.session.clone() else {
            return;
        };
        self.run(
            async move {
                let command = format!(
                    "systemctl show --property=FragmentPath --value -- {}",
                    quote(&name)
                );
                let path = session
                    .exec(&command)
                    .await?
                    .trim_end_matches('\n')
                    .to_owned();
                ensure!(
                    path.starts_with('/'),
                    "Systemd did not return a unit file path"
                );
                let sftp = session.sftp().await?;
                let result = operations::read_text(&sftp, path).await;
                let _ = sftp.close().await;
                result
            },
            window,
            cx,
            |this, file, window, cx| {
                let field = multi_input(window, cx, "", &file.text);
                this.editor = Some((file, field));
                this.detail = None;
            },
        );
    }

    pub fn save_file(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(session) = self.session.clone() else {
            return;
        };
        let Some((file, field)) = &self.editor else {
            return;
        };
        let file = file.clone();
        let updated = text(field, cx);
        self.run(
            async move {
                let sftp = session.sftp().await?;
                let result = operations::save_text(&sftp, file, updated).await;
                let _ = sftp.close().await;
                result
            },
            window,
            cx,
            |this, file, _, _| {
                if let Some((original, _)) = &mut this.editor {
                    *original = file;
                }
                this.notice = Some("Remote file saved".into());
            },
        );
    }

    pub fn choose_transfer(
        &mut self,
        remote: String,
        upload: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.locked() {
            return;
        }
        let id = self.connection_id;
        let directory = std::env::var_os("HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("/"));
        let name = Path::new(&remote)
            .file_name()
            .and_then(|name| name.to_str());
        let open = upload.then(|| {
            cx.prompt_for_paths(PathPromptOptions {
                files: true,
                directories: false,
                multiple: false,
                prompt: Some("Choose a file to upload".into()),
            })
        });
        let save = (!upload).then(|| cx.prompt_for_new_path(&directory, name));
        cx.spawn_in(window, async move |view, cx| {
            let result = async {
                if let Some(open) = open {
                    Ok::<_, anyhow::Error>(open.await??.and_then(|paths| paths.into_iter().next()))
                } else if let Some(save) = save {
                    Ok(save.await??)
                } else {
                    Ok(None)
                }
            }
            .await;
            let _ = view.update_in(cx, |this, window, cx| {
                if this.connection_id != id || this.page != Page::Files {
                    return;
                }
                match result {
                    Ok(Some(path)) => this.transfer(remote, path, upload, window, cx),
                    Ok(None) => {}
                    Err(error) => this.fail(error.context("Could not select a local file"), cx),
                }
            });
        })
        .detach();
    }

    fn transfer(
        &mut self,
        remote: String,
        local: PathBuf,
        upload: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(session) = self.session.clone() else {
            return;
        };
        self.run(
            async move {
                let sftp = session.sftp().await?;
                let result = if upload {
                    operations::upload(&sftp, local, remote).await
                } else {
                    operations::download(&sftp, remote, local).await
                };
                let _ = sftp.close().await;
                result
            },
            window,
            cx,
            move |this, (), window, cx| {
                if upload {
                    this.refresh(window, cx);
                }
                this.notice = Some(
                    if upload {
                        "Upload completed"
                    } else {
                        "Download completed"
                    }
                    .into(),
                );
            },
        );
    }

    pub fn start_logs(&mut self, cx: &mut Context<Self>) {
        let Some(session) = self.session.clone() else {
            return;
        };
        let path = text(&self.log_source, cx);
        if !path.is_empty() && !path.starts_with('/') {
            self.fail(
                anyhow::anyhow!("Enter an absolute application log path"),
                cx,
            );
            return;
        }
        self.stop_logs();
        self.log_lines.clear();
        self.log_buffer.clear();
        self.error = None;
        let command = if path.is_empty() {
            "journalctl --follow --lines=100 --no-pager --output=short-iso".to_owned()
        } else {
            format!("tail -n 100 -F -- {}", quote(&path))
        };
        let (stop, stopped) = oneshot::channel();
        let (data, mut receiver) = mpsc::channel(32);
        self.log_stop = Some(stop);
        let id = self.log_id;
        let job = self
            .runtime
            .spawn(async move { session.follow(command, data, stopped).await });
        cx.spawn(async move |view, cx| {
            while let Some(bytes) = receiver.recv().await {
                let applied = view.update(cx, |this, cx| {
                    if this.log_id != id {
                        return false;
                    }
                    this.push_log(&bytes);
                    for _ in 0..15 {
                        let Ok(bytes) = receiver.try_recv() else {
                            break;
                        };
                        this.push_log(&bytes);
                    }
                    if this.page == Page::Logs && this.form.is_none() {
                        this.log_scroll.scroll_to_bottom();
                        cx.notify();
                    }
                    true
                });
                if !matches!(applied, Ok(true)) {
                    break;
                }
            }
            let result = job
                .await
                .context("Log worker exited")
                .and_then(|result| result);
            let _ = view.update(cx, |this, cx| {
                if this.log_id == id {
                    let pending = std::mem::take(&mut this.log_buffer);
                    if !pending.is_empty() {
                        this.log_lines
                            .push_back(String::from_utf8_lossy(&pending).into_owned());
                    }
                    this.log_stop = None;
                    if let Err(error) = result {
                        this.fail(error, cx);
                    }
                    cx.notify();
                }
            });
        })
        .detach();
        cx.notify();
    }

    pub fn stop_logs(&mut self) {
        self.log_id += 1;
        self.log_stop = None;
    }

    fn push_log(&mut self, bytes: &[u8]) {
        for line in bytes.split_inclusive(|b| *b == b'\n') {
            let room = 8192usize.saturating_sub(self.log_buffer.len());
            self.log_buffer
                .extend_from_slice(&line[..line.len().min(room)]);
            if line.ends_with(b"\n") {
                if self.log_lines.len() == 1000 {
                    self.log_lines.pop_front();
                }
                self.log_lines.push_back(
                    String::from_utf8_lossy(&self.log_buffer)
                        .trim_end_matches(['\r', '\n'])
                        .to_owned(),
                );
                self.log_buffer.clear();
            }
        }
    }

    pub fn open_shell(&mut self, viewport: Viewport, window: &mut Window, cx: &mut Context<Self>) {
        let Some(session) = self.session.clone() else {
            return;
        };
        if self.shells.len() >= 12 {
            return;
        }
        self.shell_id += 1;
        let id = self.shell_id;
        let (stop, stopped) = oneshot::channel();
        let (input, keys) = mpsc::channel(64);
        let (output, mut data) = mpsc::channel(32);
        self.shells.push(Shell::new(id, viewport, input, stop));
        self.active_shell = Some(id);
        self.terminal_focus.focus(window);
        let job = self.runtime.spawn(async move {
            session
                .terminal(
                    viewport.cols as u32,
                    viewport.rows as u32,
                    keys,
                    output,
                    stopped,
                )
                .await
        });
        cx.spawn(async move |view, cx| {
            while let Some(bytes) = data.recv().await {
                let applied = view.update(cx, |this, cx| {
                    let Some(shell) = this.shells.iter_mut().find(|shell| shell.id == id) else {
                        return false;
                    };
                    shell.feed(&bytes);
                    for _ in 0..15 {
                        let Ok(bytes) = data.try_recv() else {
                            break;
                        };
                        shell.feed(&bytes);
                    }
                    if this.page == Page::Terminal && this.active_shell == Some(id) {
                        cx.notify();
                    }
                    true
                });
                if !matches!(applied, Ok(true)) {
                    break;
                }
            }
            let result = job
                .await
                .context("Shell worker exited")
                .and_then(|result| result);
            let _ = view.update(cx, |this, cx| {
                if let Some(shell) = this.shells.iter_mut().find(|shell| shell.id == id) {
                    shell.exit = Some(
                        result
                            .err()
                            .map_or_else(|| "Shell closed".into(), |error| format!("{error:#}")),
                    );
                    cx.notify();
                }
            });
        })
        .detach();
        cx.notify();
    }

    pub fn close_shell(&mut self, id: u64, cx: &mut Context<Self>) {
        self.shells.retain(|shell| shell.id != id);
        if self.active_shell == Some(id) {
            self.active_shell = self.shells.last().map(|shell| shell.id);
        }
        cx.notify();
    }

    pub fn shell(&mut self) -> Option<&mut Shell> {
        let id = self.active_shell?;
        self.shells.iter_mut().find(|shell| shell.id == id)
    }

    fn load_recipe(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let result = self
            .profile()
            .map(|profile| {
                self.store
                    .lock()
                    .map_err(|_| anyhow::anyhow!("Local database is unavailable"))?
                    .recipe(&profile.id)
            })
            .transpose();
        let recipe = match result {
            Ok(recipe) => recipe.unwrap_or_default(),
            Err(error) => {
                self.fail(error, cx);
                Recipe::default()
            }
        };
        set(&self.deploy_directory, recipe.directory, window, cx);
        set(&self.deploy_build, recipe.build, window, cx);
        set(&self.deploy_migrate, recipe.migrate, window, cx);
        set(&self.deploy_restart, recipe.restart, window, cx);
    }

    pub fn recipe(&self, cx: &App) -> Recipe {
        Recipe {
            directory: text(&self.deploy_directory, cx).trim().into(),
            build: text(&self.deploy_build, cx),
            migrate: text(&self.deploy_migrate, cx),
            restart: text(&self.deploy_restart, cx),
        }
    }

    pub fn save_recipe(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(profile) = self.profile() else {
            return;
        };
        let id = profile.id.clone();
        let recipe = self.recipe(cx);
        let store = self.store.clone();
        self.run(
            async move {
                tokio::task::spawn_blocking(move || {
                    store
                        .lock()
                        .map_err(|_| anyhow::anyhow!("Local database is unavailable"))?
                        .save_recipe(&id, &recipe)
                })
                .await?
            },
            window,
            cx,
            |this, (), _, _| this.notice = Some("Deployment saved".into()),
        );
    }

    fn deploy(&mut self, recipe: Recipe, _window: &mut Window, cx: &mut Context<Self>) {
        let Some(session) = self.session.clone() else {
            return;
        };
        if self.locked() {
            return;
        }
        self.deploying = true;
        self.deploy_output.clear();
        self.error = None;
        self.notice = None;
        let (progress, mut receiver) = mpsc::channel(8);
        let job = self
            .runtime
            .spawn(async move { session.deploy(recipe, progress).await });
        cx.spawn(async move |view, cx| {
            while let Some(output) = receiver.recv().await {
                let _ = view.update(cx, |this, cx| {
                    for line in output.lines() {
                        if this.deploy_output.len() == 500 {
                            this.deploy_output.pop_front();
                        }
                        this.deploy_output
                            .push_back(line.chars().take(4000).collect());
                    }
                    cx.notify();
                });
            }
            let result = job
                .await
                .context("Deployment worker exited")
                .and_then(|result| result);
            let _ = view.update(cx, |this, cx| {
                this.deploying = false;
                match result {
                    Ok(()) => this.notice = Some("Deployment completed".into()),
                    Err(error) => this.fail(error, cx),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn run<T: Send + 'static>(
        &mut self,
        job: impl Future<Output = Result<T>> + Send + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
        apply: impl FnOnce(&mut Self, T, &mut Window, &mut Context<Self>) + 'static,
    ) {
        if self.locked() {
            return;
        }
        self.busy = true;
        self.error = None;
        self.notice = None;
        let worker = self.runtime.spawn(job);
        cx.spawn_in(window, async move |view, cx| {
            let result = worker
                .await
                .context("Background worker exited")
                .and_then(|result| result);
            let _ = view.update_in(cx, |this, window, cx| {
                this.busy = false;
                match result {
                    Ok(output) => apply(this, output, window, cx),
                    Err(error) => this.fail(error, cx),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn fail(&mut self, error: anyhow::Error, cx: &mut Context<Self>) {
        self.error = Some(format!("{error:#}"));
        cx.notify();
    }
}
