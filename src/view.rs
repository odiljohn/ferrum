mod overview;

use std::sync::{Arc, LazyLock};

use gpui::prelude::FluentBuilder;
use gpui::*;

use gpui_component::{
    Disableable, TITLE_BAR_HEIGHT, TitleBar,
    button::{Button, ButtonVariants},
    input::{Input, InputState},
};

use crate::{
    operations::{self, Docker},
    ssh::quote,
    terminal::Viewport,
    workspace::{Action, Page, ProfileForm, ServerStatus, Workspace, set, text},
};

const BACK: u32 = 0x101319;
const SIDEBAR: u32 = 0x141821;
const SURFACE: u32 = 0x191e28;
const RAISED: u32 = 0x222b3a;
const BORDER: u32 = 0x293241;
const TEXT: u32 = 0xe6ecf6;
const MUTED: u32 = 0xaab7cb;
const FAINT: u32 = 0x8391a7;
const GREEN: u32 = 0x79d6a7;
const BLUE: u32 = 0x8fb5ff;
const ACTIVE: u32 = 0x20334e;
const DEEP_GREEN: u32 = 0x183829;
const YELLOW: u32 = 0xe6bc72;
const RED: u32 = 0xf29299;
#[cfg(target_os = "macos")]
const MONO: &str = "Menlo";
#[cfg(not(target_os = "macos"))]
const MONO: &str = "DejaVu Sans Mono";
const GLASS_EDGE: u32 = 0xbcd3eb24;
const GLASS_TEXT: u32 = 0xbdc9d9;
/// Space reserved so the centered title clears the window buttons: the macOS
/// traffic lights on the left, or gpui-component's three 34px client-side
/// controls on the right on Linux (which the title bar places itself).
#[cfg(target_os = "macos")]
const TITLE_INSET: (Pixels, Pixels) = (px(80.0), px(80.0));
#[cfg(not(target_os = "macos"))]
const TITLE_INSET: (Pixels, Pixels) = (px(102.0), px(0.0));

fn header_material() -> Background {
    linear_gradient(
        110.0,
        linear_color_stop(rgba(0x354b5e73), 0.0),
        linear_color_stop(rgba(0x1723318f), 1.0),
    )
}

static FERRUM_MARK: LazyLock<Arc<Image>> = LazyLock::new(|| {
    Arc::new(Image::from_bytes(
        ImageFormat::Png,
        include_bytes!("../assets/brand/ferrum-mark.png").to_vec(),
    ))
});

impl Render for Workspace {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let body = if let Some(confirmation) = &self.confirmation {
            self.confirmation_view(confirmation, cx)
        } else if let Some(form) = &self.form {
            self.profile_form(form, cx)
        } else if self.profile().is_none() {
            self.welcome(cx)
        } else if self.page == Page::Overview {
            self.overview(cx)
        } else if self.page == Page::Deployments {
            self.deployments(cx)
        } else if self.session.is_none() {
            self.offline(cx)
        } else {
            match self.page {
                Page::Overview => self.overview(cx),
                Page::Services => self.services(cx),
                Page::Docker => self.docker_view(cx),
                Page::Files => self.files(cx),
                Page::Logs => self.logs(cx),
                Page::Terminal => self.terminal_view(window, cx),
                Page::Deployments => self.deployments(cx),
            }
        };
        let mut content = col().flex_1().min_h_0().bg(rgb(BACK));
        if let Some(error) = &self.error {
            content = content.child(self.banner(error, true, cx));
        } else if let Some(notice) = &self.notice {
            content = content.child(self.banner(notice, false, cx));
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

        col()
            .size_full()
            .text_color(rgb(TEXT))
            .text_size(px(13.0))
            .child(
                TitleBar::new()
                    .bg(header_material())
                    .border_color(rgba(GLASS_EDGE))
                    .pl(TITLE_INSET.0)
                    .pr(TITLE_INSET.1)
                    .child(
                        row()
                            .size_full()
                            .items_center()
                            .justify_center()
                            .text_size(px(12.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(rgb(GLASS_TEXT))
                            .child("Ferrum"),
                    ),
            )
            .child(
                row().flex_1().min_h_0().child(self.sidebar(cx)).child(
                    col()
                        .flex_1()
                        .min_w_0()
                        .min_h_0()
                        .child(self.header(cx))
                        .child(content.child(viewport.child(body))),
                ),
            )
    }
}

impl Workspace {
    fn sidebar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let locked = self.locked();
        let brand = row()
            .gap_2()
            .items_center()
            .px_3()
            .h(px(52.0))
            .child(img(Arc::clone(&FERRUM_MARK)).size(px(24.0)).flex_shrink_0())
            .child(
                div()
                    .text_size(px(15.0))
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
                            .px_2()
                            .mt_1()
                            .text_size(px(10.0))
                            .text_color(rgb(FAINT))
                            .overflow_hidden()
                            .text_ellipsis()
                            .child(profile.group.clone()),
                    );
                }
            }
            let selected = self.selected.as_ref() == Some(&profile.id);
            let id = profile.id.clone();
            let (label, color) = status_style(self.server_status(profile));
            profiles = profiles.child(
                row()
                    .id(SharedString::from(format!("server-{}", profile.id)))
                    .w_full()
                    .min_w_0()
                    .h(px(31.0))
                    .rounded_md()
                    .px_2()
                    .gap_2()
                    .items_center()
                    .bg(rgb(if selected { ACTIVE } else { SIDEBAR }))
                    .hover(|el| el.bg(rgb(if selected { ACTIVE } else { RAISED })))
                    .cursor_pointer()
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.select_profile(id.clone(), window, cx)
                    }))
                    .child(dot(color))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_ellipsis()
                            .font_weight(FontWeight::MEDIUM)
                            .text_size(px(11.0))
                            .child(profile.name.clone()),
                    )
                    .child(
                        div()
                            .flex_shrink_0()
                            .text_size(px(9.0))
                            .text_color(rgb(color))
                            .child(label),
                    ),
            );
        }

        let enabled = self.profile().is_some()
            && !locked
            && self.form.is_none()
            && self.confirmation.is_none();
        let navigation = col().gap_1().children(Page::ALL.into_iter().map(|page| {
            let active = self.profile().is_some()
                && self.page == page
                && self.form.is_none()
                && self.confirmation.is_none();
            row()
                .id(page.label())
                .w_full()
                .h(px(29.0))
                .px_2()
                .gap_2()
                .items_center()
                .rounded_md()
                .bg(rgb(if active { ACTIVE } else { SIDEBAR }))
                .text_color(rgb(if active {
                    BLUE
                } else if enabled {
                    MUTED
                } else {
                    FAINT
                }))
                .when(enabled, |el| {
                    el.cursor_pointer()
                        .hover(move |style| style.bg(rgb(if active { ACTIVE } else { RAISED })))
                })
                .on_click(cx.listener(move |this, _, window, cx| {
                    if enabled {
                        this.navigate(page, window, cx);
                    }
                }))
                .child(
                    div()
                        .w(px(18.0))
                        .font_family(MONO)
                        .text_size(px(12.0))
                        .child(page.icon()),
                )
                .child(
                    div()
                        .text_size(px(11.0))
                        .font_weight(FontWeight::MEDIUM)
                        .child(page.label()),
                )
        }));
        col()
            .w(px(180.0))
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
                    .px_2()
                    .pb_3()
                    .gap_3()
                    .child(
                        col()
                            .gap_1()
                            .child(
                                row()
                                    .pl_2()
                                    .items_center()
                                    .justify_between()
                                    .child(kicker("SERVERS"))
                                    .child(
                                        control(
                                            "add-server",
                                            "+",
                                            Kind::Ghost,
                                            locked
                                                || self.connecting
                                                || self.confirmation.is_some(),
                                            cx.listener(|this, _, w, cx| {
                                                this.open_profile(false, w, cx)
                                            }),
                                        )
                                        .tooltip("Add server"),
                                    ),
                            )
                            .when(self.profiles.is_empty(), |el| {
                                el.child(
                                    div()
                                        .px_2()
                                        .text_size(px(11.0))
                                        .text_color(rgb(FAINT))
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
                    .items_center()
                    .gap_2()
                    .px_3()
                    .py_2()
                    .border_t_1()
                    .border_color(rgb(BORDER))
                    .child(dot(if self.session.is_some() { GREEN } else { FAINT }))
                    .child(div().text_color(rgb(MUTED)).text_size(px(10.0)).child(
                        if self.session.is_some() {
                            "1 active SSH session"
                        } else {
                            "No active sessions"
                        },
                    )),
            )
    }

    fn header(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let profile = self.profile();
        let panel_open = self.form.is_some() || self.confirmation.is_some();
        let mut identity = col().gap_1().flex_1().min_w_0().overflow_hidden();
        let mut actions = row().items_center().gap_2().flex_shrink_0();
        if let Some(profile) = profile.filter(|_| !panel_open) {
            let status = self.server_status(profile);
            let (label, color) = status_style(status);
            let color = if status == ServerStatus::Offline {
                GLASS_TEXT
            } else {
                color
            };
            identity = identity.child(
                row()
                    .w_full()
                    .gap_2()
                    .items_center()
                    .min_w_0()
                    .child(
                        div()
                            .text_size(px(19.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .min_w_0()
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .child(profile.name.clone()),
                    )
                    .child(pill(label, color))
                    .when(!profile.group.is_empty(), |el| {
                        el.child(
                            pill(profile.group.clone(), BLUE)
                                .max_w(px(116.0))
                                .overflow_hidden(),
                        )
                    }),
            );
            let auth = if profile.key_path.is_empty() {
                "Password"
            } else {
                "SSH key"
            };
            let verified = if self.session.is_some() {
                "Host key verified"
            } else if profile.fingerprint.is_empty() {
                "Host key pending"
            } else {
                "Trusted host key saved"
            };
            identity = identity.child(
                row()
                    .w_full()
                    .min_w_0()
                    .items_center()
                    .gap_2()
                    .text_size(px(11.0))
                    .text_color(rgb(GLASS_TEXT))
                    .child(
                        div()
                            .min_w_0()
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .child(format!("{}@{}", profile.user, profile.host)),
                    )
                    .children(
                        [
                            format!("Port {}", profile.port),
                            auth.into(),
                            verified.into(),
                        ]
                        .into_iter()
                        .map(|detail| {
                            row()
                                .items_center()
                                .gap_2()
                                .flex_shrink_0()
                                .whitespace_nowrap()
                                .child(div().text_color(rgb(GLASS_TEXT)).child("·"))
                                .child(detail)
                        }),
                    ),
            );
            actions = actions
                .child(
                    control(
                        "profile-settings",
                        "Edit",
                        Kind::Ghost,
                        self.locked() || self.connecting,
                        cx.listener(|this, _, w, cx| this.open_profile(true, w, cx)),
                    )
                    .tooltip("Edit server"),
                )
                .when(self.session.is_some(), |el| {
                    el.child(control(
                        "quick-terminal",
                        "Terminal",
                        Kind::Secondary,
                        self.locked(),
                        cx.listener(|this, _, window, cx| {
                            this.navigate(Page::Terminal, window, cx);
                            if this.shells.is_empty() {
                                this.open_shell(this.terminal_viewport(window), window, cx);
                            } else {
                                this.terminal_focus.focus(window);
                            }
                        }),
                    ))
                });
            if self.session.is_some() || self.connecting {
                actions = actions.child(control(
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
                let reconnect = status == ServerStatus::Failed
                    || self.activity().is_some_and(|a| a.last_ssh.is_some());
                actions = actions.child(control(
                    "connect",
                    if reconnect { "Reconnect" } else { "Connect" },
                    Kind::Primary,
                    self.locked(),
                    cx.listener(|this, _, w, cx| this.connect(w, cx)),
                ));
            }
        } else {
            let label = if matches!(
                self.confirmation.as_ref().map(|c| &c.action),
                Some(Action::TrustHost(..) | Action::ForgetHost(_))
            ) {
                "SSH host key"
            } else if panel_open {
                "Server profile"
            } else {
                "Servers"
            };
            identity = identity.child(
                div()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_size(px(15.0))
                    .child(label),
            );
        }
        row()
            .w_full()
            .h(px(64.0))
            .flex_shrink_0()
            .bg(header_material())
            .border_b_1()
            .border_color(rgba(GLASS_EDGE))
            .px_5()
            .gap_2()
            .items_center()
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
            .child(identity)
            .child(actions)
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
        section("Servers", "Connect a Linux server over SSH.").child(
            card()
                .p_4()
                .gap_2()
                .child(subtitle("Add your first server"))
                .child(row().child(control(
                    "welcome-add",
                    "+ Add server",
                    Kind::Primary,
                    self.locked(),
                    cx.listener(|this, _, window, cx| this.open_profile(false, window, cx)),
                ))),
        )
    }

    fn offline(&self, cx: &mut Context<Self>) -> Div {
        let Some(profile) = self.profile() else {
            return self.welcome(cx);
        };
        section(self.page.label(), self.page.description()).child(
            card()
                .p_4()
                .gap_1()
                .child(subtitle(if self.connecting {
                    "Opening SSH session".to_owned()
                } else {
                    format!("Connect to {}", profile.name)
                }))
                .child(
                    div()
                        .text_color(rgb(MUTED))
                        .child("Use the connection controls above to access this workspace."),
                ),
        )
    }

    fn profile_form(&self, form: &ProfileForm, cx: &mut Context<Self>) -> Div {
        let locked = self.locked();
        let editing = form.id.is_some();
        let connection = card().p_5().gap_3()
            .child(row().gap_3()
                .child(field("Server name (optional)", &form.name, locked))
                .child(field("Host or IP address", &form.address, locked)))
            .child(div().text_size(px(12.0)).text_color(rgb(MUTED))
                .child("Use user@host for a different SSH username, or host:port for a custom port. A bare host uses your local username."))
            .child(field("Description (optional)", &form.description, locked));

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
                    .child(field("Group (optional)", &form.group, locked))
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
                    "This deletes the profile, saved credentials and deployment recipe from this computer.",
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

    fn terminal_viewport(&self, window: &Window) -> Viewport {
        let bounds = window.viewport_size();
        let banner = if self.error.is_some() || self.notice.is_some() {
            70.0
        } else {
            0.0
        };
        Viewport::fit(
            f32::from(bounds.width) - 248.0,
            f32::from(bounds.height - TITLE_BAR_HEIGHT) - 188.0 - banner,
        )
    }

    fn terminal_view(&mut self, window: &Window, cx: &mut Context<Self>) -> Div {
        let viewport = self.terminal_viewport(window);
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
                    .text_size(px(20.0))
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

fn status_style(status: ServerStatus) -> (&'static str, u32) {
    match status {
        ServerStatus::Online => ("Online", GREEN),
        ServerStatus::Offline => ("Offline", FAINT),
        ServerStatus::Connecting => ("Connecting", YELLOW),
        ServerStatus::Failed => ("SSH error", RED),
    }
}

fn pill(label: impl Into<SharedString>, color: u32) -> Div {
    div()
        .px_2()
        .py_0p5()
        .rounded_full()
        .bg(rgba((color << 8) | 0x1f))
        .text_color(rgb(color))
        .text_size(px(10.0))
        .font_weight(FontWeight::MEDIUM)
        .flex_shrink_0()
        .whitespace_nowrap()
        .child(label.into())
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
