use gpui::prelude::FluentBuilder;
use gpui::*;

use gpui_component::{
    Disableable,
    button::{Button, ButtonVariants},
    input::{Input, InputState},
};

use crate::{
    operations::{self, Docker},
    ssh::quote,
    terminal::Viewport,
    workspace::{Action, Page, ProfileForm, Workspace, set, text},
};

const BACK: u32 = 0x101714;
const SIDEBAR: u32 = 0x131c17;
const SURFACE: u32 = 0x17211b;
const RAISED: u32 = 0x1c2a22;
const BORDER: u32 = 0x2a3b31;
const TEXT: u32 = 0xe7f0e9;
const MUTED: u32 = 0x9eafa3;
const FAINT: u32 = 0x84998a;
const GREEN: u32 = 0xa3eab7;
const DEEP_GREEN: u32 = 0x183829;
const YELLOW: u32 = 0xe8c97c;
const RED: u32 = 0xf7a7a2;
const MONO: &str = "Menlo";

impl Render for Workspace {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let body = if let Some(confirmation) = &self.confirmation {
            self.confirmation_view(confirmation, cx)
        } else if let Some(form) = &self.form {
            self.profile_form(form, cx)
        } else if self.profile().is_none() {
            self.welcome(cx)
        } else if self.page == Page::Deployments {
            self.deployments(cx)
        } else if self.session.is_none() {
            self.offline(cx)
        } else {
            match self.page {
                Page::Overview => self.overview(),
                Page::Services => self.services(cx),
                Page::Docker => self.docker_view(cx),
                Page::Files => self.files(cx),
                Page::Logs => self.logs(cx),
                Page::Terminal => self.terminal_view(window, cx),
                Page::Deployments => self.deployments(cx),
            }
        };
        let mut pane = col().flex_1().min_w_0().min_h_0().child(self.header(cx));
        if let Some(error) = &self.error {
            pane = pane.child(self.banner(error, true, cx));
        } else if let Some(notice) = &self.notice {
            pane = pane.child(self.banner(notice, false, cx));
        }
        let viewport = if self.page == Page::Terminal
            && self.session.is_some()
            && self.form.is_none()
            && self.confirmation.is_none()
        {
            div().id("viewport").flex_1().min_h_0().overflow_hidden()
        } else {
            div().id("viewport").flex_1().min_h_0().overflow_y_scroll()
        };

        row()
            .size_full()
            .bg(rgb(BACK))
            .text_color(rgb(TEXT))
            .text_size(px(13.0))
            .child(self.sidebar(cx))
            .child(pane.child(viewport.child(body)))
    }
}

impl Workspace {
    fn sidebar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let locked = self.locked();
        let brand = row()
            .gap_3()
            .items_center()
            .px_4()
            .h(px(67.0))
            .child(
                div()
                    .size(px(30.0))
                    .rounded_md()
                    .bg(rgb(GREEN))
                    .flex()
                    .items_center()
                    .justify_center()
                    .font_weight(FontWeight::BOLD)
                    .text_color(rgb(BACK))
                    .text_size(px(18.0))
                    .child("F"),
            )
            .child(
                div()
                    .text_size(px(19.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child("Ferrum"),
            );

        let mut profiles = col().gap_1();
        let mut group = None;
        for profile in &self.profiles {
            if group != Some(profile.group.as_str()) {
                group = Some(profile.group.as_str());
                if !profile.group.is_empty() {
                    profiles = profiles.child(
                        div()
                            .mt_2()
                            .px_2()
                            .text_size(px(11.0))
                            .text_color(rgb(FAINT))
                            .child(profile.group.clone()),
                    );
                }
            }
            let selected = self.selected.as_ref() == Some(&profile.id);
            let id = profile.id.clone();
            let connected = selected && self.session.is_some();
            profiles = profiles.child(
                row()
                    .id(SharedString::from(format!("server-{}", profile.id)))
                    .w_full()
                    .rounded_md()
                    .px_2()
                    .py_2()
                    .gap_2()
                    .items_center()
                    .bg(rgb(if selected { RAISED } else { SIDEBAR }))
                    .hover(|s| s.bg(rgb(RAISED)))
                    .cursor_pointer()
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.select_profile(id.clone(), window, cx)
                    }))
                    .child(dot(if connected { GREEN } else { FAINT }))
                    .child(
                        col()
                            .min_w_0()
                            .gap_1()
                            .child(
                                div()
                                    .font_weight(FontWeight::MEDIUM)
                                    .overflow_hidden()
                                    .text_ellipsis()
                                    .child(profile.name.clone()),
                            )
                            .child(
                                div()
                                    .text_size(px(10.0))
                                    .text_color(rgb(MUTED))
                                    .overflow_hidden()
                                    .text_ellipsis()
                                    .child(profile.host.clone()),
                            ),
                    ),
            );
        }

        let mut navigation = col().gap_1();
        for page in Page::ALL {
            let current = self.page == page;
            let enabled = self.profile().is_some()
                && !locked
                && self.form.is_none()
                && self.confirmation.is_none();
            navigation = navigation.child(
                row()
                    .id(page.label())
                    .w_full()
                    .h(px(35.0))
                    .px_2()
                    .gap_2()
                    .items_center()
                    .rounded_md()
                    .bg(rgb(if current { DEEP_GREEN } else { SIDEBAR }))
                    .text_color(rgb(if current {
                        GREEN
                    } else if enabled {
                        TEXT
                    } else {
                        FAINT
                    }))
                    .when(enabled, |el| {
                        el.cursor_pointer().hover(|s| s.bg(rgb(RAISED)))
                    })
                    .on_click(cx.listener(move |this, _, window, cx| {
                        if enabled {
                            this.navigate(page, window, cx);
                        }
                    }))
                    .child(
                        div()
                            .w(px(23.0))
                            .text_size(px(14.0))
                            .font_family(MONO)
                            .text_color(rgb(if current { GREEN } else { FAINT }))
                            .child(page.icon()),
                    )
                    .child(page.label())
                    .when(current, |el| el.child(div().ml_auto().child(dot(GREEN)))),
            );
        }

        col()
            .w(px(218.0))
            .flex_shrink_0()
            .h_full()
            .border_r_1()
            .border_color(rgb(BORDER))
            .bg(rgb(SIDEBAR))
            .child(brand)
            .child(
                col()
                    .id("side-scroll")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .px_3()
                    .pb_4()
                    .gap_4()
                    .child(
                        col()
                            .gap_2()
                            .child(
                                row()
                                    .px_2()
                                    .items_center()
                                    .justify_between()
                                    .child(kicker("SERVERS"))
                                    .child(control(
                                        "add-server",
                                        "+",
                                        Kind::Ghost,
                                        locked || self.connecting || self.confirmation.is_some(),
                                        cx.listener(|this, _, w, cx| {
                                            this.open_profile(false, w, cx)
                                        }),
                                    )),
                            )
                            .when(self.profiles.is_empty(), |el| {
                                el.child(
                                    div()
                                        .px_2()
                                        .text_color(rgb(FAINT))
                                        .text_size(px(12.0))
                                        .child("No saved servers"),
                                )
                            })
                            .child(profiles),
                    )
                    .child(div().h(px(1.0)).bg(rgb(BORDER)))
                    .child(
                        col()
                            .gap_2()
                            .child(div().px_2().child(kicker("WORKSPACE")))
                            .child(navigation),
                    ),
            )
            .child(
                row()
                    .gap_2()
                    .items_center()
                    .p_4()
                    .border_t_1()
                    .border_color(rgb(BORDER))
                    .child(dot(if self.session.is_some() { GREEN } else { FAINT }))
                    .child(div().text_color(rgb(MUTED)).text_size(px(11.0)).child(
                        if self.session.is_some() {
                            "SSH connected"
                        } else {
                            "Local workspace"
                        },
                    )),
            )
    }

    fn header(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let profile = self.profile();
        let selected = profile
            .map(|p| p.name.clone())
            .unwrap_or_else(|| "Servers".into());
        let status = if self.connecting {
            "Connecting"
        } else if self.session.is_some() {
            "Connected"
        } else {
            "Offline"
        };
        let status_color = if self.connecting {
            YELLOW
        } else if self.session.is_some() {
            GREEN
        } else {
            FAINT
        };
        let mut right = row().items_center().gap_2();
        if profile.is_some() && self.form.is_none() && self.confirmation.is_none() {
            right = right
                .child(
                    row()
                        .items_center()
                        .gap_2()
                        .mr_2()
                        .child(dot(status_color))
                        .child(
                            div()
                                .text_size(px(11.0))
                                .text_color(rgb(MUTED))
                                .child(status),
                        ),
                )
                .child(control(
                    "profile-settings",
                    "Edit server",
                    Kind::Ghost,
                    self.locked() || self.connecting,
                    cx.listener(|this, _, w, cx| this.open_profile(true, w, cx)),
                ));
            if self.session.is_some() || self.connecting {
                right = right.child(control(
                    "disconnect",
                    if self.connecting {
                        "Cancel"
                    } else {
                        "Disconnect"
                    },
                    Kind::Secondary,
                    self.locked(),
                    cx.listener(|this, _, _, cx| {
                        this.disconnect();
                        this.notice = None;
                        this.error = None;
                        cx.notify();
                    }),
                ));
            } else {
                right = right.child(control(
                    "connect",
                    "Connect",
                    Kind::Primary,
                    self.locked(),
                    cx.listener(|this, _, w, cx| this.connect(w, cx)),
                ));
            }
        }
        row()
            .h(px(67.0))
            .flex_shrink_0()
            .border_b_1()
            .border_color(rgb(BORDER))
            .px_7()
            .items_center()
            .justify_between()
            .child(
                row()
                    .gap_3()
                    .items_center()
                    .min_w_0()
                    .when(self.can_go_back(), |el| {
                        el.child(
                            control(
                                "back",
                                "←",
                                Kind::Ghost,
                                self.locked(),
                                cx.listener(|this, _, window, cx| this.go_back(window, cx)),
                            )
                            .tooltip("Go back"),
                        )
                    })
                    .child(
                        div()
                            .text_color(rgb(MUTED))
                            .text_size(px(12.0))
                            .overflow_hidden()
                            .text_ellipsis()
                            .child(selected),
                    )
                    .child(div().text_color(rgb(FAINT)).child("/"))
                    .child(div().font_weight(FontWeight::MEDIUM).child(
                        if matches!(
                            self.confirmation.as_ref().map(|c| &c.action),
                            Some(Action::TrustHost(..) | Action::ForgetHost(_))
                        ) {
                            "SSH host key"
                        } else if self.form.is_some() {
                            "Server profile"
                        } else {
                            self.page.label()
                        },
                    )),
            )
            .child(right.flex_shrink_0())
    }

    fn banner(&self, message: &str, error: bool, cx: &mut Context<Self>) -> impl IntoElement {
        row()
            .items_center()
            .gap_3()
            .mx_7()
            .mt_4()
            .px_3()
            .py_2()
            .rounded_md()
            .bg(rgb(if error { 0x332222 } else { DEEP_GREEN }))
            .text_color(rgb(if error { RED } else { GREEN }))
            .child(div().flex_1().min_w_0().child(message.to_owned()))
            .when(error, |el| {
                let message = message.to_owned();
                el.child(control(
                    "copy-error",
                    "Copy",
                    Kind::Ghost,
                    false,
                    move |_, _, cx| {
                        cx.write_to_clipboard(ClipboardItem::new_string(message.clone()));
                    },
                ))
            })
            .child(control(
                "dismiss-banner",
                "Dismiss",
                Kind::Ghost,
                false,
                cx.listener(|this, _, _, cx| {
                    this.error = None;
                    this.notice = None;
                    cx.notify();
                }),
            ))
    }

    fn welcome(&self, cx: &mut Context<Self>) -> Div {
        section("Overview", "Connect a Linux server to get started.")
            .child(
                card()
                    .min_h(px(260.0))
                    .p_7()
                    .justify_center()
                    .items_center()
                    .gap_4()
                    .child(server_mark())
                    .child(
                        div()
                            .text_size(px(23.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child("Add your first server"),
                    )
                    .child(
                        div()
                            .text_color(rgb(MUTED))
                            .child("Connect directly using SSH. Keep server profiles on this Mac."),
                    )
                    .child(control(
                        "welcome-add",
                        "+  Add server",
                        Kind::Primary,
                        self.locked(),
                        cx.listener(|this, _, window, cx| this.open_profile(false, window, cx)),
                    )),
            )
            .child(self.metric_cards())
    }

    fn offline(&self, cx: &mut Context<Self>) -> Div {
        let Some(profile) = self.profile() else {
            return self.welcome(cx);
        };
        section(self.page.label(), self.page.description())
            .child(
                card()
                    .p_7()
                    .min_h(px(245.0))
                    .justify_center()
                    .items_center()
                    .gap_4()
                    .child(server_mark())
                    .child(
                        div()
                            .text_size(px(22.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(if self.connecting {
                                "Opening SSH session".to_owned()
                            } else {
                                format!("Connect to {}", profile.name)
                            }),
                    )
                    .child(mono().child(format!(
                        "{}@{}  ·  port {}",
                        profile.user, profile.host, profile.port
                    )))
                    .child(control(
                        "offline-connect",
                        if self.connecting {
                            "Connecting…"
                        } else {
                            "Connect to server"
                        },
                        Kind::Primary,
                        self.connecting || self.locked(),
                        cx.listener(|this, _, w, cx| this.connect(w, cx)),
                    )),
            )
            .when(self.page == Page::Overview, |el| {
                el.child(self.metric_cards())
            })
    }

    fn profile_form(&self, form: &ProfileForm, cx: &mut Context<Self>) -> Div {
        let locked = self.locked();
        let editing = form.id.is_some();
        let connection = card().p_5().gap_3()
            .child(field("Host or IP address", &form.address, locked))
            .child(div().text_size(px(12.0)).text_color(rgb(MUTED))
                .child("Use user@host for a different SSH username, or host:port for a custom port. A bare host uses your Mac username."));

        let mut authentication = card()
            .p_5()
            .gap_3()
            .child(subtitle("Authentication"))
            .child(
                row()
                    .gap_2()
                    .child(control(
                        "auth-password",
                        "Password",
                        if form.use_key {
                            Kind::Secondary
                        } else {
                            Kind::Selected
                        },
                        locked,
                        cx.listener(|this, _, window, cx| this.select_auth(false, window, cx)),
                    ))
                    .child(control(
                        "auth-key",
                        "SSH key",
                        if form.use_key {
                            Kind::Selected
                        } else {
                            Kind::Secondary
                        },
                        locked,
                        cx.listener(|this, _, window, cx| this.select_auth(true, window, cx)),
                    )),
            );
        if form.use_key {
            authentication = authentication
                .child(
                    row()
                        .items_end()
                        .gap_2()
                        .child(field("Private key file", &form.key_path, locked))
                        .child(control(
                            "choose-key",
                            "Choose file…",
                            Kind::Secondary,
                            locked,
                            cx.listener(|this, _, window, cx| this.choose_key(window, cx)),
                        )),
                )
                .child(field("Passphrase (optional)", &form.secret, locked));
        } else {
            authentication = authentication.child(field(
                if editing {
                    "New password (optional if already saved)"
                } else {
                    "Password"
                },
                &form.secret,
                locked,
            ));
        }

        let profile = editing.then(|| self.profile().cloned()).flatten();
        let options = col().gap_3()
            .child(row().child(control("profile-options", if form.show_options { "Hide options" } else { "More options" },
                Kind::Ghost, locked, cx.listener(|this, _, _, cx| {
                    if let Some(form) = &mut this.form {
                        form.show_options = !form.show_options;
                    }
                    cx.notify();
                }))))
            .when(form.show_options, |el| {
                el.child(card().p_5().gap_3()
                    .child(row().gap_3()
                        .child(field("Server name (optional)", &form.name, locked))
                        .child(field("Group (optional)", &form.group, locked)))
                    .when_some(profile.clone().filter(|profile| !profile.fingerprint.is_empty()), |el, profile| {
                        el.child(row().child(control("forget-host-key", "Forget trusted host key", Kind::Ghost,
                            locked, cx.listener(move |this, _, _, cx| this.confirm(
                                "Forget the trusted host key?",
                                "Ferrum will disconnect and ask you to verify the server’s key the next time you connect.",
                                Action::ForgetHost(profile.clone()), cx,
                            )))))
                    }))
            });
        let mut footer = row().items_center().gap_2();
        if let Some(profile) = profile {
            footer = footer.child(control("remove-profile", "Remove server", Kind::Danger, locked, cx.listener(move |this, _, _, cx| {
                this.confirm(
                    format!("Remove {}?", profile.name),
                    "This deletes the profile, saved credentials and deployment recipe from this Mac.",
                    Action::Remove(profile.clone()), cx,
                );
            })));
        }
        section(
            if editing { "Edit server" } else { "Add server" },
            if editing {
                "Update this server’s SSH connection."
            } else {
                "Connect to a Linux server over SSH."
            },
        )
        .child(
            col()
                .gap_4()
                .max_w(px(720.0))
                .child(connection)
                .child(authentication)
                .child(options)
                .child(footer.child(div().flex_1()).child(control(
                    "save-profile",
                    if locked {
                        "Saving…"
                    } else if editing {
                        "Save server"
                    } else {
                        "Save and connect"
                    },
                    Kind::Primary,
                    locked,
                    cx.listener(|this, _, w, cx| this.save_profile(w, cx)),
                ))),
        )
    }

    fn confirmation_view(
        &self,
        confirm: &crate::workspace::Confirmation,
        cx: &mut Context<Self>,
    ) -> Div {
        let (heading, description, confirm_label, kind) = match &confirm.action {
            Action::TrustHost(..) => (
                "SSH host key",
                "First connection to this server",
                "Trust and connect",
                Kind::Primary,
            ),
            Action::ForgetHost(_) => (
                "SSH host key",
                "Manage the saved server identity",
                "Forget key",
                Kind::Danger,
            ),
            Action::Remove(_) => (
                "Server profile",
                "Remove a saved server",
                "Remove server",
                Kind::Danger,
            ),
            _ => (
                self.page.label(),
                self.page.description(),
                "Confirm",
                Kind::Primary,
            ),
        };
        section(heading, description).child(
            card()
                .p_6()
                .gap_4()
                .max_w(px(600.0))
                .child(subtitle(confirm.title.clone()))
                .child(div().text_color(rgb(MUTED)).child(confirm.detail.clone()))
                .when_some(
                    match &confirm.action {
                        Action::TrustHost(_, fingerprint) => Some(fingerprint.clone()),
                        _ => None,
                    },
                    |el, fingerprint| {
                        el.child(
                            row()
                                .p_3()
                                .gap_3()
                                .items_center()
                                .rounded_md()
                                .bg(rgb(BACK))
                                .child(
                                    mono()
                                        .flex_1()
                                        .min_w_0()
                                        .text_color(rgb(TEXT))
                                        .child(fingerprint.clone()),
                                )
                                .child(control(
                                    "copy-host-key",
                                    "Copy",
                                    Kind::Ghost,
                                    false,
                                    move |_, _, cx| {
                                        cx.write_to_clipboard(ClipboardItem::new_string(
                                            fingerprint.clone(),
                                        ));
                                    },
                                )),
                        )
                    },
                )
                .child(
                    row()
                        .gap_2()
                        .justify_end()
                        .child(control(
                            "cancel-confirmation",
                            "Cancel",
                            Kind::Secondary,
                            false,
                            cx.listener(|this, _, window, cx| this.go_back(window, cx)),
                        ))
                        .child(control(
                            "confirm-action",
                            confirm_label,
                            kind,
                            false,
                            cx.listener(|this, _, w, cx| this.commit(w, cx)),
                        )),
                ),
        )
    }

    fn overview(&self) -> Div {
        let snapshot = self.metrics.as_ref().map(|m| &m.current);
        let overview = section("Overview", self.page.description()).child(self.metric_cards());
        let points = self.history.len();
        let activity = card()
            .p_5()
            .gap_4()
            .flex_1()
            .min_w_0()
            .child(
                row()
                    .items_center()
                    .justify_between()
                    .child(subtitle("CPU history"))
                    .child(
                        div()
                            .text_color(rgb(MUTED))
                            .text_size(px(11.0))
                            .child("Every 3 sec"),
                    ),
            )
            .child(
                row()
                    .h(px(100.0))
                    .items_end()
                    .gap_1()
                    .border_b_1()
                    .border_color(rgb(BORDER))
                    .children(
                        std::iter::repeat_n(None, 36 - points)
                            .chain(self.history.iter().copied().map(Some))
                            .map(|value| {
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .rounded_sm()
                                    .h(px(value.map_or(2.0, |v| (v * 98.0).max(2.0)) as f32))
                                    .bg(rgb(if value.is_some() { GREEN } else { BORDER }))
                            }),
                    ),
            )
            .child(
                div()
                    .text_color(rgb(FAINT))
                    .text_size(px(11.0))
                    .child(if points == 0 {
                        "Waiting for a second sample"
                    } else {
                        "Most recent sample at right"
                    }),
            );
        let system = card()
            .p_5()
            .gap_4()
            .min_w(px(205.0))
            .child(subtitle("System"))
            .child(kv(
                "Kernel",
                snapshot
                    .map(|s| s.kernel.as_str())
                    .unwrap_or("—")
                    .to_owned(),
            ))
            .child(kv(
                "Uptime",
                snapshot.map_or_else(|| "—".into(), |s| uptime(s.uptime)),
            ))
            .child(kv("Root filesystem", "/".into()));
        let processes = card()
            .gap_0()
            .child(div().px_5().py_4().child(subtitle("Top processes")))
            .child(table_row(
                true,
                [
                    ("PID", 0.6),
                    ("Process", 2.5),
                    ("CPU %", 0.8),
                    ("RAM %", 0.8),
                ],
            ))
            .when_some(snapshot, |el, s| {
                el.children(s.processes.iter().map(|p| {
                    table_row(
                        false,
                        [
                            (p.pid.clone(), 0.6),
                            (p.name.clone(), 2.5),
                            (p.cpu.clone(), 0.8),
                            (p.memory.clone(), 0.8),
                        ],
                    )
                }))
            })
            .when(snapshot.is_none_or(|s| s.processes.is_empty()), |el| {
                el.child(empty("No process data yet"))
            });
        overview
            .when_some(self.metrics_error.clone(), |el, error| {
                el.child(div().text_color(rgb(RED)).child(error))
            })
            .child(row().gap_3().child(activity).child(system))
            .child(processes)
    }

    fn metric_cards(&self) -> Div {
        let metrics = self.metrics.as_ref();
        let snapshot = metrics.map(|m| &m.current);
        let cpu = metrics.and_then(|m| m.cpu);
        let memory = snapshot.map(|s| {
            fraction(
                s.memory_total.saturating_sub(s.memory_available),
                s.memory_total,
            )
        });
        let disk = snapshot.map(|s| fraction(s.disk_used, s.disk_total));
        let receive = metrics
            .and_then(|m| m.receive)
            .map_or_else(|| "—".into(), speed);
        let transmit = metrics
            .and_then(|m| m.transmit)
            .map_or_else(|| "—".into(), speed);
        row()
            .gap_3()
            .child(metric(
                "CPU",
                percent(cpu),
                "Total utilization".into(),
                cpu,
                GREEN,
            ))
            .child(metric(
                "Memory",
                percent(memory),
                snapshot.map_or_else(
                    || "RAM".into(),
                    |s| {
                        format!(
                            "{} / {}",
                            bytes(s.memory_total.saturating_sub(s.memory_available) as f64),
                            bytes(s.memory_total as f64)
                        )
                    },
                ),
                memory,
                0x84d5c5,
            ))
            .child(metric(
                "Disk",
                percent(disk),
                snapshot.map_or_else(
                    || "Root filesystem".into(),
                    |s| {
                        format!(
                            "{} / {}",
                            bytes(s.disk_used as f64),
                            bytes(s.disk_total as f64)
                        )
                    },
                ),
                disk,
                YELLOW,
            ))
            .child(metric(
                "Network",
                format!("↓ {receive}"),
                format!("↑ {transmit}"),
                None,
                GREEN,
            ))
    }

    fn services(&self, cx: &mut Context<Self>) -> Div {
        let locked = self.locked();
        let mut list = card().child(table_row(
            true,
            [("Service", 1.8), ("State", 0.7), ("Description", 2.0)],
        ));
        if self.units.is_empty() {
            list = list.child(empty(if locked {
                "Loading units…"
            } else {
                "No units returned"
            }));
        }
        list = list.children(self.units.iter().enumerate().map(|(index, unit)| {
            let target = quote(&unit.name);
            let service = unit.name.clone();
            let inspect = format!("systemctl --no-pager cat -- {target}");
            let mut actions = row()
                .gap_1()
                .flex_wrap()
                .child(control(
                    ("inspect-unit", index),
                    "View config",
                    Kind::Ghost,
                    locked,
                    cx.listener(move |this, _, w, cx| this.command(inspect.clone(), false, w, cx)),
                ))
                .child(control(
                    ("edit-unit", index),
                    "Edit unit",
                    Kind::Ghost,
                    locked,
                    cx.listener(move |this, _, w, cx| this.configure_unit(service.clone(), w, cx)),
                ));
            for (verb, label) in [
                ("start", "Start"),
                ("stop", "Stop"),
                ("restart", "Restart"),
                ("enable", "Enable"),
                ("disable", "Disable"),
            ] {
                let command = format!("systemctl --no-ask-password {verb} -- {target}");
                actions = actions.child(control(
                    (SharedString::from(format!("service-{verb}")), index),
                    label,
                    Kind::Ghost,
                    locked,
                    cx.listener(move |this, _, w, cx| this.command(command.clone(), true, w, cx)),
                ));
            }
            col()
                .border_t_1()
                .border_color(rgb(BORDER))
                .child(
                    row()
                        .px_4()
                        .pt_3()
                        .gap_3()
                        .items_center()
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .text_ellipsis()
                                .child(unit.name.clone()),
                        )
                        .child(
                            div()
                                .w(px(92.0))
                                .text_color(rgb(if unit.state == "running" {
                                    GREEN
                                } else {
                                    MUTED
                                }))
                                .child(unit.state.clone()),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .text_color(rgb(MUTED))
                                .text_ellipsis()
                                .child(unit.description.clone()),
                        ),
                )
                .child(actions.px_3().pb_2())
        }));
        section("Services", self.page.description())
            .child(row().gap_2().child(self.refresh_button(cx)).child(control(
                "reload-systemd",
                "Reload systemd",
                Kind::Secondary,
                locked,
                cx.listener(|this, _, w, cx| {
                    this.command(
                        "systemctl --no-ask-password daemon-reload".into(),
                        true,
                        w,
                        cx,
                    )
                }),
            )))
            .when(self.editor.is_some(), |el| el.child(self.editor_view(cx)))
            .when_some(self.detail.as_ref(), |el, detail| {
                el.child(self.details(detail, cx))
            })
            .child(list)
    }

    fn docker_view(&self, cx: &mut Context<Self>) -> Div {
        let locked = self.locked();
        let selector = row()
            .gap_2()
            .flex_wrap()
            .children(Docker::ALL.into_iter().map(|kind| {
                control(
                    kind.label(),
                    kind.label(),
                    if self.docker_kind == kind {
                        Kind::Primary
                    } else {
                        Kind::Secondary
                    },
                    locked,
                    cx.listener(move |this, _, w, cx| {
                        if this.docker_kind != kind {
                            this.docker_kind = kind;
                            this.docker.clear();
                            set(&this.docker_resource, "", w, cx);
                            this.detail = None;
                            this.refresh(w, cx);
                        }
                    }),
                )
            }))
            .child(div().flex_1())
            .child(self.refresh_button(cx));
        let mut list = card().child(table_row(
            true,
            [("Name", 1.6), ("Status / size", 1.0), ("Actions", 1.4)],
        ));
        if self.docker.is_empty() {
            list = list.child(empty(if locked {
                "Loading…"
            } else {
                "No resources returned"
            }));
        }
        for (index, item) in self.docker.iter().enumerate() {
            let id = quote(&item.id);
            let mut actions = row().gap_1().flex_wrap().flex_1().min_w_0();
            match self.docker_kind {
                Docker::Containers => {
                    for (verb, label) in
                        [("start", "Start"), ("stop", "Stop"), ("restart", "Restart")]
                    {
                        let command = format!("docker container {verb} -- {id}");
                        actions = actions.child(control(
                            (SharedString::from(verb), index),
                            label,
                            Kind::Ghost,
                            locked,
                            cx.listener(move |this, _, w, cx| {
                                this.command(command.clone(), true, w, cx)
                            }),
                        ));
                    }
                }
                Docker::Compose => {
                    for (verb, label) in [("up -d", "Up"), ("stop", "Stop"), ("restart", "Restart")]
                    {
                        if let Some(command) = operations::compose_command(item, verb) {
                            actions = actions.child(control(
                                (SharedString::from(verb), index),
                                label,
                                Kind::Ghost,
                                locked,
                                cx.listener(move |this, _, w, cx| {
                                    this.command(command.clone(), true, w, cx)
                                }),
                            ));
                        }
                    }
                    if item.config.is_empty() {
                        actions =
                            actions.child(div().text_color(rgb(MUTED)).child("No Compose file"));
                    }
                }
                Docker::Images | Docker::Volumes => {
                    let resource = if self.docker_kind == Docker::Images {
                        "image"
                    } else {
                        "volume"
                    };
                    let inspect = format!("docker {resource} inspect -- {id}");
                    let remove = format!("docker {resource} rm -- {id}");
                    let name = item.name.clone();
                    actions = actions.child(control(("inspect", index), "Inspect", Kind::Ghost, locked,
                        cx.listener(move |this, _, w, cx| this.command(inspect.clone(), false, w, cx))))
                        .child(control(("remove", index), "Remove", Kind::Danger, locked,
                            cx.listener(move |this, _, _, cx| this.confirm(
                                format!("Remove {name}?"), format!("Docker will remove this {resource} from the connected server."),
                                Action::Command(remove.clone()), cx,
                            ))));
                }
            }
            list = list.child(
                row()
                    .px_4()
                    .py_2()
                    .gap_3()
                    .items_center()
                    .border_t_1()
                    .border_color(rgb(BORDER))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_ellipsis()
                            .child(item.name.clone()),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_color(rgb(MUTED))
                            .text_ellipsis()
                            .child(item.detail.clone()),
                    )
                    .child(actions),
            );
        }
        section("Docker", self.page.description())
            .child(selector)
            .when(
                matches!(self.docker_kind, Docker::Images | Docker::Volumes),
                |el| {
                    let image = self.docker_kind == Docker::Images;
                    el.child(
                        row()
                            .gap_2()
                            .items_end()
                            .child(field(
                                if image {
                                    "Image reference"
                                } else {
                                    "Volume name"
                                },
                                &self.docker_resource,
                                locked,
                            ))
                            .child(control(
                                "docker-create-resource",
                                if image { "Pull image" } else { "Create volume" },
                                Kind::Secondary,
                                locked,
                                cx.listener(|this, _, w, cx| this.create_docker_resource(w, cx)),
                            )),
                    )
                },
            )
            .when_some(self.detail.as_ref(), |el, detail| {
                el.child(self.details(detail, cx))
            })
            .child(list)
    }

    fn files(&self, cx: &mut Context<Self>) -> Div {
        let locked = self.locked();
        let directory = self.listing.as_ref().map(|listing| listing.path.clone());
        let upload_directory = directory.clone();
        let mut list = card().child(table_row(
            true,
            [("Name", 2.0), ("Size", 0.7), ("Actions", 1.5)],
        ));
        if let Some(listing) = &self.listing {
            if listing.entries.is_empty() {
                list = list.child(empty("This directory is empty"));
            }
            for (index, entry) in listing.entries.iter().enumerate() {
                let path = format!("{}/{}", listing.path.trim_end_matches('/'), entry.name);
                let for_edit = path.clone();
                let for_download = path.clone();
                let mut actions = row().gap_1().w(px(170.0));
                if entry.directory {
                    actions = actions.child(control(
                        ("open-folder", index),
                        "Open",
                        Kind::Ghost,
                        locked,
                        cx.listener(move |this, _, w, cx| this.browse(path.clone(), w, cx)),
                    ));
                } else if entry.regular {
                    actions = actions
                        .child(control(
                            ("edit-file", index),
                            "Edit",
                            Kind::Ghost,
                            locked,
                            cx.listener(move |this, _, w, cx| {
                                this.open_file(for_edit.clone(), w, cx)
                            }),
                        ))
                        .child(control(
                            ("download-file", index),
                            "Download…",
                            Kind::Ghost,
                            locked,
                            cx.listener(move |this, _, w, cx| {
                                this.choose_transfer(for_download.clone(), false, w, cx)
                            }),
                        ));
                }
                list = list.child(
                    row()
                        .border_t_1()
                        .border_color(rgb(BORDER))
                        .px_4()
                        .py_2()
                        .gap_3()
                        .items_center()
                        .child(div().flex_1().min_w_0().text_ellipsis().child(format!(
                            "{}  {}",
                            if entry.directory { "▱" } else { "·" },
                            entry.name
                        )))
                        .child(div().w(px(100.0)).text_color(rgb(MUTED)).child(
                            if entry.directory {
                                "—".into()
                            } else {
                                bytes(entry.size as f64)
                            },
                        ))
                        .child(actions),
                );
            }
        } else {
            list = list.child(empty(if locked {
                "Opening directory…"
            } else {
                "Open a remote directory"
            }));
        }

        section("Files", self.page.description())
            .child(
                row()
                    .gap_2()
                    .items_end()
                    .child(field("Remote directory", &self.remote_path, locked))
                    .child(control(
                        "browse",
                        "Go",
                        Kind::Primary,
                        locked,
                        cx.listener(|this, _, w, cx| {
                            this.browse(text(&this.remote_path, cx), w, cx);
                        }),
                    ))
                    .child(control(
                        "parent-directory",
                        "Up one level",
                        Kind::Secondary,
                        locked || directory.as_deref().is_none_or(|path| path == "/"),
                        cx.listener(move |this, _, w, cx| {
                            if let Some(dir) = &directory {
                                this.browse(operations::parent(dir), w, cx);
                            }
                        }),
                    ))
                    .child(control(
                        "upload",
                        "Upload…",
                        Kind::Secondary,
                        locked || upload_directory.is_none(),
                        cx.listener(move |this, _, w, cx| {
                            if let Some(dir) = &upload_directory {
                                this.choose_transfer(dir.clone(), true, w, cx);
                            }
                        }),
                    )),
            )
            .when(self.editor.is_some(), |el| el.child(self.editor_view(cx)))
            .child(list)
    }

    fn editor_view(&self, cx: &mut Context<Self>) -> Div {
        let Some((file, editor)) = &self.editor else {
            return div();
        };
        let locked = self.locked();
        card()
            .p_4()
            .gap_3()
            .child(
                row()
                    .items_center()
                    .gap_2()
                    .child(
                        mono()
                            .flex_1()
                            .min_w_0()
                            .text_ellipsis()
                            .child(file.path.clone()),
                    )
                    .child(control(
                        "close-editor",
                        "Close",
                        Kind::Ghost,
                        locked,
                        cx.listener(|this, _, _, cx| {
                            this.editor = None;
                            cx.notify();
                        }),
                    ))
                    .child(control(
                        "save-editor",
                        "Save remote file",
                        Kind::Primary,
                        locked,
                        cx.listener(|this, _, w, cx| this.save_file(w, cx)),
                    )),
            )
            .child(Input::new(editor).disabled(locked).h(px(260.0)))
    }

    fn logs(&self, cx: &mut Context<Self>) -> Div {
        let filter = text(&self.log_filter, cx).to_lowercase();
        let matching = self
            .log_lines
            .iter()
            .filter(|line| filter.is_empty() || line.to_lowercase().contains(&filter))
            .map(String::as_str)
            .collect::<Vec<_>>();
        let running = self.log_stop.is_some();
        let output = if matching.is_empty() {
            if self.log_lines.is_empty() {
                if running {
                    "Waiting for log entries…"
                } else {
                    "Start a log stream to see entries."
                }
            } else {
                "No lines match the filter."
            }
            .to_owned()
        } else {
            matching.join("\n")
        };
        section("Logs", self.page.description())
            .child(
                row()
                    .gap_2()
                    .items_end()
                    .child(field(
                        "Application log path (optional)",
                        &self.log_source,
                        running,
                    ))
                    .child(control(
                        "follow-logs",
                        if running { "Stop" } else { "Follow" },
                        if running {
                            Kind::Secondary
                        } else {
                            Kind::Primary
                        },
                        false,
                        cx.listener(move |this, _, _, cx| {
                            if running {
                                this.stop_logs();
                                cx.notify();
                            } else {
                                this.start_logs(cx);
                            }
                        }),
                    )),
            )
            .child(field("Filter", &self.log_filter, false))
            .child(
                card()
                    .child(
                        row()
                            .px_4()
                            .py_3()
                            .justify_between()
                            .items_center()
                            .child(
                                row()
                                    .gap_2()
                                    .items_center()
                                    .child(dot(if running { GREEN } else { FAINT }))
                                    .child(if running { "Following" } else { "Stopped" }),
                            )
                            .child(div().text_color(rgb(MUTED)).child(format!(
                                "{} of {} lines",
                                matching.len(),
                                self.log_lines.len()
                            ))),
                    )
                    .child(
                        div()
                            .id("log-scroll")
                            .track_scroll(&self.log_scroll)
                            .h(px(400.0))
                            .overflow_y_scroll()
                            .border_t_1()
                            .border_color(rgb(BORDER))
                            .bg(rgb(0x0c120f))
                            .p_4()
                            .child(mono().child(output)),
                    ),
            )
    }

    fn terminal_view(&mut self, window: &Window, cx: &mut Context<Self>) -> Div {
        let bounds = window.viewport_size();
        let banner = if self.error.is_some() || self.notice.is_some() {
            78.0
        } else {
            0.0
        };
        let viewport = Viewport::fit(
            f32::from(bounds.width) - 310.0,
            f32::from(bounds.height) - 210.0 - banner,
        );
        let mut tabs = row().gap_2().flex_wrap();
        for shell in &self.shells {
            let id = shell.id;
            let active = self.active_shell == Some(id);
            tabs = tabs.child(
                row()
                    .items_center()
                    .gap_1()
                    .rounded_md()
                    .bg(rgb(if active { DEEP_GREEN } else { SURFACE }))
                    .child(control(
                        ("shell-tab", id),
                        shell.label.clone(),
                        if active { Kind::Selected } else { Kind::Ghost },
                        false,
                        cx.listener(move |this, _, window, cx| {
                            this.active_shell = Some(id);
                            this.terminal_focus.focus(window);
                            cx.notify();
                        }),
                    ))
                    .child(control(
                        ("close-shell", id),
                        "×",
                        Kind::Ghost,
                        false,
                        cx.listener(move |this, _, _, cx| this.close_shell(id, cx)),
                    )),
            );
        }
        tabs = tabs.child(control(
            "new-shell",
            "+  New shell",
            Kind::Secondary,
            self.shells.len() >= 12,
            cx.listener(move |this, _, window, cx| this.open_shell(viewport, window, cx)),
        ));
        let mut body = section("Terminal", self.page.description())
            .h_full()
            .child(tabs);
        let terminal_focus = self.terminal_focus.clone();
        if let Some(shell) = self.shell() {
            shell.resize(viewport);
            let terminal = col()
                .id("terminal-grid")
                .track_focus(&terminal_focus)
                .flex_1()
                .min_h_0()
                .overflow_hidden()
                .cursor_text()
                .rounded_md()
                .border_1()
                .border_color(rgb(BORDER))
                .bg(rgb(0x0c120f))
                .p_3()
                .font_family(MONO)
                .text_size(px(13.0))
                .text_color(rgb(0xdce8df))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, _, window, _| this.terminal_focus.focus(window)),
                )
                .on_key_down(cx.listener(|this, event: &KeyDownEvent, _, cx| {
                    let key = &event.keystroke;
                    let paste = if key.modifiers.platform && key.key == "v" {
                        cx.read_from_clipboard().and_then(|item| item.text())
                    } else {
                        None
                    };
                    if let Some(shell) = this.shell() {
                        let consumed = paste.as_ref().map_or_else(|| shell.key(key), |_| false)
                            || paste.as_ref().is_some_and(|text| shell.paste(text));
                        if consumed {
                            cx.stop_propagation();
                            cx.notify();
                        }
                    }
                }))
                .on_scroll_wheel(cx.listener(|this, event: &ScrollWheelEvent, _, cx| {
                    let y = f32::from(event.delta.pixel_delta(px(19.0)).y);
                    if let Some(shell) = this.shell() {
                        shell.scroll((y / 19.0).round() as i32);
                        cx.notify();
                    }
                }))
                .children(shell.lines().map(|line| {
                    div()
                        .h(px(19.0))
                        .flex_shrink_0()
                        .line_height(px(19.0))
                        .whitespace_nowrap()
                        .child(line)
                }));
            let closed = shell.exit.clone();
            body = body.child(terminal).when_some(closed, |el, exit| {
                el.child(div().text_color(rgb(MUTED)).child(exit))
            });
        } else {
            body = body
                .child(card().child(empty("Open a shell to start an interactive SSH session.")));
        }
        body
    }

    fn deployments(&self, cx: &mut Context<Self>) -> Div {
        let locked = self.locked();
        let actions = row()
            .gap_2()
            .justify_end()
            .child(control(
                "save-deployment",
                "Save recipe",
                Kind::Secondary,
                locked,
                cx.listener(|this, _, w, cx| this.save_recipe(w, cx)),
            ))
            .child(control(
                "run-deployment",
                if self.deploying {
                    "Deploying…"
                } else {
                    "Run deployment"
                },
                Kind::Primary,
                locked || self.session.is_none(),
                cx.listener(|this, _, _, cx| {
                    let recipe = this.recipe(cx);
                    this.confirm(
                        "Run deployment?",
                        format!(
                            "Run git pull and the configured steps in {}.",
                            recipe.directory
                        ),
                        Action::Deploy(recipe),
                        cx,
                    );
                }),
            ));
        section("Deployments", self.page.description())
            .child(
                card()
                    .p_5()
                    .gap_4()
                    .child(field(
                        "Git checkout directory",
                        &self.deploy_directory,
                        locked,
                    ))
                    .child(div().text_color(rgb(MUTED)).child(
                        "Git pull runs first with --ff-only. A failed step stops the deployment.",
                    ))
                    .child(field("Build command", &self.deploy_build, locked))
                    .child(field("Migration command", &self.deploy_migrate, locked))
                    .child(field("Restart command", &self.deploy_restart, locked))
                    .child(actions),
            )
            .when(!self.deploy_output.is_empty(), |el| {
                el.child(
                    card()
                        .p_4()
                        .gap_3()
                        .child(subtitle("Deployment output"))
                        .child(
                            div()
                                .id("deploy-output")
                                .max_h(px(320.0))
                                .overflow_y_scroll()
                                .child(
                                    mono().child(
                                        self.deploy_output
                                            .iter()
                                            .map(String::as_str)
                                            .collect::<Vec<_>>()
                                            .join("\n"),
                                    ),
                                ),
                        ),
                )
            })
    }

    fn details(&self, detail: &str, cx: &mut Context<Self>) -> impl IntoElement {
        card()
            .p_4()
            .gap_2()
            .child(
                row()
                    .items_center()
                    .justify_between()
                    .child(subtitle("Command output"))
                    .child(control(
                        "close-details",
                        "Close",
                        Kind::Ghost,
                        false,
                        cx.listener(|this, _, _, cx| {
                            this.detail = None;
                            cx.notify();
                        }),
                    )),
            )
            .child(
                div()
                    .id("command-output")
                    .max_h(px(240.0))
                    .overflow_y_scroll()
                    .child(mono().child(detail.to_owned())),
            )
    }

    fn refresh_button(&self, cx: &mut Context<Self>) -> impl IntoElement {
        control(
            "refresh",
            if self.busy { "Working…" } else { "Refresh" },
            Kind::Secondary,
            self.locked(),
            cx.listener(|this, _, w, cx| this.refresh(w, cx)),
        )
    }
}

#[derive(Clone, Copy)]
enum Kind {
    Primary,
    Secondary,
    Selected,
    Ghost,
    Danger,
}

fn control(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    kind: Kind,
    disabled: bool,
    callback: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Button {
    let button = Button::new(id)
        .label(label)
        .tab_stop(true)
        .disabled(disabled)
        .on_click(callback);
    match kind {
        Kind::Primary | Kind::Selected => button.primary(),
        Kind::Secondary => button,
        Kind::Ghost => button.ghost(),
        Kind::Danger => button.danger(),
    }
}

fn row() -> Div {
    div().flex().flex_row()
}
fn col() -> Div {
    div().flex().flex_col()
}
fn card() -> Div {
    col()
        .rounded_lg()
        .border_1()
        .border_color(rgb(BORDER))
        .bg(rgb(SURFACE))
        .overflow_hidden()
}

fn section(title: &'static str, description: &'static str) -> Div {
    col().px_7().py_6().gap_4().w_full().child(
        col()
            .gap_1()
            .pb_1()
            .child(
                div()
                    .text_size(px(31.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(title),
            )
            .child(div().text_color(rgb(MUTED)).child(description)),
    )
}

fn field(title: &'static str, state: &Entity<InputState>, disabled: bool) -> Div {
    col()
        .gap_2()
        .flex_1()
        .min_w_0()
        .child(
            div()
                .text_size(px(12.0))
                .text_color(rgb(MUTED))
                .child(title),
        )
        .child(Input::new(state).disabled(disabled))
}

fn mono() -> Div {
    div()
        .font_family(MONO)
        .text_size(px(11.0))
        .text_color(rgb(MUTED))
}
fn subtitle(value: impl Into<SharedString>) -> Div {
    div()
        .text_size(px(15.0))
        .font_weight(FontWeight::SEMIBOLD)
        .child(value.into())
}
fn kicker(value: &'static str) -> Div {
    div()
        .text_size(px(10.0))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(rgb(FAINT))
        .child(value)
}
fn dot(color: u32) -> Div {
    div()
        .size(px(6.0))
        .rounded_full()
        .bg(rgb(color))
        .flex_shrink_0()
}
fn empty(message: &'static str) -> Div {
    div().p_5().text_color(rgb(MUTED)).child(message)
}

fn server_mark() -> Div {
    col()
        .p_2()
        .gap_1()
        .rounded_lg()
        .border_1()
        .border_color(rgb(BORDER))
        .bg(rgb(DEEP_GREEN))
        .children([GREEN, 0x5c8e70, 0x5c8e70].into_iter().map(|status| {
            row()
                .gap_1()
                .items_center()
                .h(px(11.0))
                .w(px(37.0))
                .px_1()
                .rounded_sm()
                .border_1()
                .border_color(rgb(0x395746))
                .bg(rgb(SURFACE))
                .child(dot(status))
                .child(div().ml_auto().w(px(9.0)).h(px(2.0)).bg(rgb(BORDER)))
        }))
}

fn kv(label: &'static str, value: String) -> Div {
    col()
        .gap_1()
        .child(
            div()
                .text_size(px(11.0))
                .text_color(rgb(MUTED))
                .child(label),
        )
        .child(div().font_weight(FontWeight::MEDIUM).child(value))
}

fn table_row<T: Into<SharedString>, const N: usize>(header: bool, values: [(T, f32); N]) -> Div {
    let total: f32 = values.iter().map(|(_, weight)| weight).sum();
    row()
        .px_4()
        .py_2()
        .gap_3()
        .border_t_1()
        .border_color(rgb(BORDER))
        .bg(rgb(if header { RAISED } else { SURFACE }))
        .text_size(px(if header { 11.0 } else { 12.0 }))
        .text_color(rgb(if header { MUTED } else { TEXT }))
        .children(values.into_iter().map(|(text, weight)| {
            div()
                .w(relative(weight / total))
                .min_w_0()
                .text_ellipsis()
                .child(text.into())
        }))
}

fn metric(label: &'static str, value: String, detail: String, rate: Option<f64>, tint: u32) -> Div {
    card()
        .flex_1()
        .min_w_0()
        .p_4()
        .gap_2()
        .child(
            row()
                .items_center()
                .justify_between()
                .child(
                    div()
                        .text_color(rgb(MUTED))
                        .text_size(px(11.0))
                        .font_weight(FontWeight::MEDIUM)
                        .child(label),
                )
                .child(dot(
                    if rate.is_some() || (label == "Network" && value != "↓ —") {
                        tint
                    } else {
                        BORDER
                    },
                )),
        )
        .child(
            div()
                .text_size(px(if label == "Network" { 21.0 } else { 26.0 }))
                .font_weight(FontWeight::SEMIBOLD)
                .overflow_hidden()
                .text_ellipsis()
                .child(value),
        )
        .child(
            div()
                .text_color(rgb(FAINT))
                .text_size(px(11.0))
                .overflow_hidden()
                .text_ellipsis()
                .child(detail),
        )
        .child(
            div()
                .h(px(3.0))
                .bg(rgb(BORDER))
                .rounded_full()
                .overflow_hidden()
                .child(
                    div()
                        .h_full()
                        .rounded_full()
                        .w(relative(rate.unwrap_or_default() as f32))
                        .bg(rgb(tint)),
                ),
        )
}

fn fraction(used: u64, total: u64) -> f64 {
    (used as f64 / total as f64).clamp(0.0, 1.0)
}
fn percent(value: Option<f64>) -> String {
    value.map_or_else(|| "—".into(), |v| format!("{:.0}%", v * 100.0))
}
fn bytes(value: f64) -> String {
    for (limit, unit) in [
        (1024_f64.powi(4), "TiB"),
        (1024_f64.powi(3), "GiB"),
        (1024_f64.powi(2), "MiB"),
        (1024.0, "KiB"),
    ] {
        if value >= limit {
            return format!("{:.1} {unit}", value / limit);
        }
    }
    format!("{value:.0} B")
}
fn speed(value: f64) -> String {
    format!("{}/s", bytes(value))
}
fn uptime(value: u64) -> String {
    let days = value / 86_400;
    let hours = value % 86_400 / 3600;
    let minutes = value % 3600 / 60;
    if days > 0 {
        format!("{days}d {hours}h {minutes}m")
    } else {
        format!("{hours}h {minutes}m")
    }
}
