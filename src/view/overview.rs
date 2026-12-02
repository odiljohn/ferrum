use std::time::Duration;

use super::*;
use crate::{operations::JournalEntry, store::unix_now};

const CYAN: u32 = 0x77d7e9;

impl Workspace {
    pub(super) fn overview(&self, cx: &mut Context<Self>) -> Div {
        let activity = self.activity();
        let live = self.session.is_some()
            && self.metrics_error.is_none()
            && self
                .metrics
                .as_ref()
                .is_some_and(|m| m.time.elapsed() < Duration::from_secs(12));
        let mut body = col()
            .w_full()
            .px_5()
            .py_4()
            .gap_3()
            .child(
                row()
                    .items_center()
                    .justify_between()
                    .gap_3()
                    .child(
                        row()
                            .items_center()
                            .gap_2()
                            .child(subtitle("Overview"))
                            .when(self.metrics.is_some(), |el| {
                                el.child(if live {
                                    pill("Live", GREEN)
                                } else {
                                    pill("Last sample", YELLOW)
                                })
                            }),
                    )
                    .child(
                        row()
                            .gap_3()
                            .items_center()
                            .when(self.history.recent().nth(1).is_some(), |el| {
                                el.child(small("60s trends"))
                            })
                            .child(small(format!("Last checked {}", ago(self.last_checked())))),
                    ),
            )
            .when_some(
                self.profile()
                    .map(|p| &p.description)
                    .filter(|description| !description.is_empty()),
                |el, description| {
                    el.child(
                        div()
                            .text_size(px(12.0))
                            .text_color(rgb(MUTED))
                            .child(description.clone()),
                    )
                },
            )
            .child(
                row()
                    .items_center()
                    .flex_wrap()
                    .gap_3()
                    .child(small(format!(
                        "Last successful SSH  {}",
                        ago(activity.and_then(|a| a.last_ssh))
                    )))
                    .when_some(
                        activity.and_then(|a| a.last_deployment),
                        |el, (time, success)| {
                            el.child(pill(
                                format!(
                                    "Deploy {} {}",
                                    if success { "succeeded" } else { "failed" },
                                    ago(Some(time))
                                ),
                                if success { GREEN } else { RED },
                            ))
                        },
                    ),
            );
        if self.session.is_none() && self.metrics.is_none() && self.overview_details.is_none() {
            return body.child(
                card()
                    .p_4()
                    .gap_1()
                    .child(subtitle(if self.connecting {
                        "Connecting over SSH…"
                    } else {
                        "No samples yet"
                    }))
                    .child(small(
                        "Connect to collect metrics, service status, and recent logs.",
                    )),
            );
        }

        let details = self.overview_details.as_ref();
        let services = details.and_then(|detail| detail.services.as_ref().ok());
        let docker = details.and_then(|detail| detail.docker.as_ref().ok());
        let metrics = self.metrics.as_ref();
        let snapshot = metrics.map(|metrics| &metrics.current);
        let service_hint = match services {
            Some(services) if services.failed.is_empty() => "No failed units".into(),
            Some(services) => format!("{} failed", services.failed.len()),
            None if details.is_some() => "Systemd unavailable".into(),
            None => "Awaiting systemd".into(),
        };
        let secondary = row()
            .gap_2()
            .child(load_card(snapshot.and_then(|s| s.load)))
            .child(stat(
                "Uptime",
                snapshot.map_or_else(|| "—".into(), |s| uptime(s.uptime)),
                snapshot.map_or_else(|| "Since last boot".into(), |s| s.kernel.clone()),
                BLUE,
            ))
            .child(stat(
                "Running services",
                service_number(services.map(|s| s.running)),
                service_hint,
                if services.is_some_and(|s| !s.failed.is_empty()) {
                    RED
                } else if services.is_some() {
                    GREEN
                } else {
                    FAINT
                },
            ))
            .child(stat(
                "Running containers",
                service_number(docker.copied()),
                if docker.is_none() && details.is_some() {
                    "Docker unavailable".into()
                } else {
                    "Docker".into()
                },
                if docker.is_some() { BLUE } else { FAINT },
            ));

        body = body.child(self.metric_cards()).child(secondary).child(
            row()
                .gap_2()
                .items_start()
                .child(self.alerts_card(cx))
                .child(self.recent_logs(cx)),
        );
        if let Some(snapshot) = snapshot {
            let header = [
                ("PID", 0.6),
                ("Process", 2.4),
                ("CPU %", 0.75),
                ("RAM %", 0.75),
            ];
            body = body.child(
                card()
                    .child(
                        row()
                            .px_4()
                            .py_2()
                            .items_center()
                            .justify_between()
                            .child(subtitle("Top processes"))
                            .child(small("Sorted by CPU")),
                    )
                    .child(table_row(true, header))
                    .children(snapshot.processes.iter().map(|p| {
                        table_row(
                            false,
                            [
                                (p.pid.clone(), 0.6),
                                (p.name.clone(), 2.4),
                                (p.cpu.clone(), 0.75),
                                (p.memory.clone(), 0.75),
                            ],
                        )
                    }))
                    .when(snapshot.processes.is_empty(), |el| {
                        el.child(empty("Process data unavailable"))
                    }),
            );
        }
        body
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
        let download = metrics
            .and_then(|m| m.receive)
            .map_or_else(|| "—".into(), speed);
        let upload = metrics
            .and_then(|m| m.transmit)
            .map_or_else(|| "—".into(), speed);
        row()
            .gap_2()
            .child(metric(
                "CPU",
                percent(cpu),
                "Total utilization".into(),
                usage_color(cpu),
                sparkline(
                    self.history.recent().map(|point| point.cpu),
                    usage_color(cpu),
                ),
            ))
            .child(metric(
                "Memory",
                snapshot.map_or_else(
                    || "—".into(),
                    |s| {
                        usage(
                            s.memory_total.saturating_sub(s.memory_available),
                            s.memory_total,
                        )
                    },
                ),
                percent(memory),
                usage_color(memory),
                sparkline(
                    self.history.recent().map(|point| Some(point.memory)),
                    usage_color(memory),
                ),
            ))
            .child(metric(
                "Root disk",
                snapshot.map_or_else(|| "—".into(), |s| usage(s.disk_used, s.disk_total)),
                percent(disk),
                usage_color(disk),
                sparkline(
                    self.history.recent().map(|point| Some(point.disk)),
                    usage_color(disk),
                ),
            ))
            .child(metric(
                "Network",
                format!("↓ {download}"),
                format!("↑ {upload}"),
                BLUE,
                trend_chart(
                    [
                        (
                            self.history.recent().map(|point| point.receive).collect(),
                            BLUE,
                        ),
                        (
                            self.history.recent().map(|point| point.transmit).collect(),
                            CYAN,
                        ),
                    ],
                    1.0,
                ),
            ))
    }

    fn alerts_card(&self, cx: &mut Context<Self>) -> Div {
        let mut alerts = Vec::new();
        let services = self
            .overview_details
            .as_ref()
            .and_then(|detail| detail.services.as_ref().ok());
        if let Some(error) = &self.metrics_error {
            alerts.push((YELLOW, "Metrics check failed".into(), error.clone()));
        }
        if let Some(services) = services.filter(|summary| !summary.failed.is_empty()) {
            alerts.push((
                RED,
                format!(
                    "{} failed {}",
                    services.failed.len(),
                    if services.failed.len() == 1 {
                        "service"
                    } else {
                        "services"
                    }
                ),
                services
                    .failed
                    .iter()
                    .take(3)
                    .map(String::as_str)
                    .collect::<Vec<_>>()
                    .join(", "),
            ));
        }
        if let Some(metrics) = &self.metrics {
            let disk = fraction(metrics.current.disk_used, metrics.current.disk_total);
            if disk >= 0.85 {
                alerts.push((
                    usage_color(Some(disk)),
                    format!("Root filesystem {} full", percent(Some(disk))),
                    format!(
                        "{} remaining",
                        bytes(metrics.current.disk_available.unwrap_or_else(|| {
                            metrics
                                .current
                                .disk_total
                                .saturating_sub(metrics.current.disk_used)
                        }) as f64)
                    ),
                ));
            }
            if self.session.is_some()
                && self.metrics_error.is_none()
                && let Some(estimate) = self.history.disk_fill_estimate(metrics)
            {
                alerts.push((
                    YELLOW,
                    format!("Disk may fill in ~{}", duration_short(estimate)),
                    "Estimate from recent growth".into(),
                ));
            }
        }
        let status = if self.session.is_none() {
            "Last observed"
        } else if self.metrics_error.is_some() {
            "Sampling issue"
        } else if services.is_none() {
            "Partial data"
        } else {
            "Current"
        };
        let mut detail = card().p_4().gap_2().child(
            row()
                .items_center()
                .justify_between()
                .gap_2()
                .child(subtitle("Alerts"))
                .child(small(status)),
        );
        if alerts.is_empty() {
            let message = if self.metrics.is_some() && services.is_some() {
                "No disk or service alerts"
            } else {
                "Awaiting disk and service data"
            };
            detail = detail.child(small(message));
        } else {
            detail = detail.children(alerts.into_iter().map(|(color, title, detail)| {
                row()
                    .gap_2()
                    .items_start()
                    .border_t_1()
                    .border_color(rgb(BORDER))
                    .pt_2()
                    .child(div().pt_1().child(dot(color)))
                    .child(
                        col()
                            .gap_1()
                            .min_w_0()
                            .child(
                                div()
                                    .text_size(px(11.0))
                                    .text_color(rgb(color))
                                    .font_weight(FontWeight::MEDIUM)
                                    .child(title),
                            )
                            .child(small(detail)),
                    )
            }));
        }
        detail
            .flex_1()
            .min_w_0()
            .when(services.is_some() && self.session.is_some(), |el| {
                el.child(row().child(control(
                    "overview-services",
                    "Open services",
                    Kind::Ghost,
                    self.locked(),
                    cx.listener(|this, _, window, cx| this.navigate(Page::Services, window, cx)),
                )))
            })
    }

    fn recent_logs(&self, cx: &mut Context<Self>) -> Div {
        let state = self
            .overview_details
            .as_ref()
            .map(|details| &details.journal);
        let mut journal = card().min_w_0().flex_1().child(
            row()
                .items_center()
                .justify_between()
                .gap_2()
                .px_4()
                .py_2()
                .child(subtitle("Recent journal"))
                .when(self.session.is_some(), |el| {
                    el.child(control(
                        "overview-logs",
                        "Open logs",
                        Kind::Ghost,
                        self.locked(),
                        cx.listener(|this, _, window, cx| this.navigate(Page::Logs, window, cx)),
                    ))
                }),
        );
        match state {
            Some(Ok(entries)) if !entries.is_empty() => {
                journal = journal.children(entries.iter().map(journal_row))
            }
            Some(Ok(_)) => journal = journal.child(empty("No journal entries visible")),
            Some(Err(error)) => {
                let message: String = format!("{error:#}").chars().take(140).collect();
                journal = journal.child(
                    col()
                        .p_4()
                        .gap_1()
                        .child(small("Journal unavailable"))
                        .child(small(message)),
                );
            }
            None => journal = journal.child(empty("Awaiting journal data")),
        }
        journal
    }
}

fn journal_row(entry: &JournalEntry) -> Div {
    let color = match entry.priority {
        Some(0..=3) => RED,
        Some(4) => YELLOW,
        _ => BLUE,
    };
    row()
        .items_start()
        .gap_2()
        .px_4()
        .py_2()
        .border_t_1()
        .border_color(rgb(BORDER))
        .child(div().pt_1().child(dot(color)))
        .child(
            col()
                .flex_1()
                .min_w_0()
                .gap_1()
                .child(
                    row()
                        .items_center()
                        .justify_between()
                        .gap_2()
                        .child(
                            div()
                                .min_w_0()
                                .text_size(px(10.0))
                                .text_ellipsis()
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(rgb(MUTED))
                                .child(entry.source.clone()),
                        )
                        .child(small(ago(entry.time)).flex_shrink_0()),
                )
                .child(
                    div()
                        .min_w_0()
                        .text_ellipsis()
                        .text_size(px(11.0))
                        .child(entry.text.clone()),
                ),
        )
}

fn metric(
    label: &'static str,
    value: String,
    detail: String,
    color: u32,
    chart: impl IntoElement,
) -> Div {
    card()
        .flex_1()
        .min_w_0()
        .p_3()
        .gap_1()
        .child(small(label))
        .child(
            div()
                .text_size(px(16.0))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(rgb(color))
                .text_ellipsis()
                .child(value),
        )
        .child(small(detail).text_ellipsis())
        .child(chart)
}

fn stat(label: &'static str, value: String, detail: String, color: u32) -> Div {
    card()
        .flex_1()
        .min_w_0()
        .p_3()
        .gap_1()
        .child(small(label))
        .child(
            div()
                .text_size(px(15.0))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(rgb(color))
                .text_ellipsis()
                .child(value),
        )
        .child(small(detail).text_ellipsis())
}

fn load_card(load: Option<[f64; 3]>) -> Div {
    card()
        .flex_1()
        .min_w_0()
        .p_3()
        .gap_1()
        .child(small("Load average"))
        .child(
            row()
                .gap_1()
                .children(
                    ["1m", "5m", "15m"]
                        .into_iter()
                        .enumerate()
                        .map(|(index, label)| {
                            col()
                                .flex_1()
                                .min_w_0()
                                .child(
                                    div()
                                        .text_size(px(12.0))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_ellipsis()
                                        .text_color(rgb(BLUE))
                                        .child(load.map_or_else(
                                            || "—".into(),
                                            |values| format!("{:.2}", values[index]),
                                        )),
                                )
                                .child(small(label))
                        }),
                ),
        )
}

fn sparkline(values: impl Iterator<Item = Option<f64>>, color: u32) -> impl IntoElement {
    trend_chart([(values.collect(), color)], 1.0)
}

fn trend_chart<const N: usize>(
    series: [(Vec<Option<f64>>, u32); N],
    minimum_scale: f64,
) -> impl IntoElement {
    let scale = series
        .iter()
        .flat_map(|(values, _)| values.iter().flatten().copied())
        .fold(minimum_scale, f64::max);
    canvas(
        |_, _, _| (),
        move |bounds, _, window, _| {
            for (values, color) in &series {
                let mut path = PathBuilder::stroke(px(1.4));
                let mut previous = false;
                let mut segment = false;
                let spacing = bounds.size.width / (values.len().saturating_sub(1).max(1) as f32);
                for (index, value) in values.iter().enumerate() {
                    let Some(value) = value else {
                        previous = false;
                        continue;
                    };
                    let point = bounds.origin
                        + point(
                            spacing * index as f32,
                            px(2.0)
                                + (bounds.size.height - px(4.0))
                                    * (1.0 - (*value / scale).clamp(0.0, 1.0) as f32),
                        );
                    if previous {
                        path.line_to(point);
                        segment = true;
                    } else {
                        path.move_to(point);
                    }
                    previous = true;
                }
                if segment && let Ok(path) = path.build() {
                    window.paint_path(path, rgb(*color));
                }
            }
        },
    )
    .h(px(20.0))
    .w_full()
}

fn small(value: impl Into<SharedString>) -> Div {
    div()
        .text_size(px(10.0))
        .text_color(rgb(MUTED))
        .child(value.into())
}

fn fraction(value: u64, total: u64) -> f64 {
    (value as f64 / total.max(1) as f64).clamp(0.0, 1.0)
}

fn percent(value: Option<f64>) -> String {
    value.map_or_else(|| "—".into(), |value| format!("{:.0}%", value * 100.0))
}

fn usage(value: u64, total: u64) -> String {
    format!("{} / {}", bytes(value as f64), bytes(total as f64))
}

fn usage_color(usage: Option<f64>) -> u32 {
    match usage {
        Some(usage) if usage >= 0.95 => RED,
        Some(usage) if usage >= 0.85 => YELLOW,
        Some(_) => BLUE,
        None => FAINT,
    }
}

fn service_number(count: Option<usize>) -> String {
    count.map_or_else(|| "—".into(), |count| count.to_string())
}

fn ago(time: Option<i64>) -> String {
    let Some(time) = time else {
        return "never".into();
    };
    let elapsed = unix_now().saturating_sub(time).max(0) as u64;
    if elapsed < 10 {
        return "just now".into();
    }
    format!("{} ago", duration_short(Duration::from_secs(elapsed)))
}

fn duration_short(duration: Duration) -> String {
    let seconds = duration.as_secs();
    match seconds {
        0..60 => format!("{seconds}s"),
        60..3600 => format!("{}m", seconds / 60),
        3600..86400 => format!("{}h {}m", seconds / 3600, seconds % 3600 / 60),
        _ => format!("{}d {}h", seconds / 86400, seconds % 86400 / 3600),
    }
}
