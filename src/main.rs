mod monitor;
mod operations;
mod secrets;
mod ssh;
mod store;
mod terminal;
mod view;
mod workspace;

use anyhow::{Context, Result};
use gpui::{
    App, AppContext, Application, Bounds, KeyBinding, Menu, MenuItem, TitlebarOptions,
    WindowBackgroundAppearance, WindowBounds, WindowOptions, actions, px, rgb, rgba, size,
};
use gpui_component::{Root, Theme, ThemeMode, TitleBar};
use tokio::runtime::Builder;

use crate::{store::Store, workspace::Workspace};

actions!(ferrum, [Quit]);

fn main() -> Result<()> {
    tracing_subscriber::fmt().with_target(false).try_init().ok();
    let store = Store::open().context("Opening Ferrum’s local database")?;
    let profiles = store.profiles().context("Loading server profiles")?;
    let runtime = Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()?;
    let handle = runtime.handle().clone();
    runtime.spawn_blocking(|| {
        if let Ok(store) = Store::open() {
            store.reap_credentials();
        }
    });

    Application::new().run(move |cx: &mut App| {
        gpui_component::init(cx);
        Theme::change(ThemeMode::Dark, None, cx);
        let theme = Theme::global_mut(cx);
        theme.font_family = ".SystemUIFont".into();
        theme.primary = rgb(0x9abaff).into();
        theme.primary_foreground = rgb(0x111722).into();
        theme.primary_hover = rgb(0xb2cbff).into();
        theme.primary_active = rgb(0x82a9fa).into();
        // Linux compositors rarely honor blur, so a translucent window would
        // show the desktop through it unblurred.
        theme.background = if cfg!(target_os = "macos") {
            rgba(0x111722bf).into()
        } else {
            rgb(0x111722).into()
        };
        cx.on_action(|_: &Quit, cx| cx.quit());
        // Without a global menu bar, closing the only window should end the app.
        #[cfg(not(target_os = "macos"))]
        cx.on_window_closed(|cx| {
            if cx.windows().is_empty() {
                cx.quit();
            }
        })
        .detach();
        cx.bind_keys([KeyBinding::new("secondary-q", Quit, None)]);
        cx.set_menus(vec![Menu {
            name: "Ferrum".into(),
            items: vec![MenuItem::action("Quit Ferrum", Quit)],
        }]);

        let bounds = Bounds::centered(None, size(px(1200.0), px(810.0)), cx);
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            app_id: Some("app.ferrum".into()),
            window_min_size: Some(size(px(840.0), px(560.0))),
            window_background: if cfg!(target_os = "macos") {
                WindowBackgroundAppearance::Blurred
            } else {
                WindowBackgroundAppearance::Opaque
            },
            titlebar: Some(TitlebarOptions {
                title: Some("Ferrum".into()),
                ..TitleBar::title_bar_options()
            }),
            ..Default::default()
        };
        if let Err(error) = cx.open_window(options, move |window, cx| {
            let view = cx.new(|cx| Workspace::new(store, profiles, handle, window, cx));
            cx.new(|cx| Root::new(view, window, cx))
        }) {
            tracing::error!(%error, "Could not open the Ferrum window");
            cx.quit();
        } else {
            cx.activate(true);
        }
    });

    runtime.shutdown_timeout(std::time::Duration::from_secs(2));
    Ok(())
}
