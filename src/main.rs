mod monitor;
mod operations;
mod ssh;
mod store;
mod terminal;
mod view;
mod workspace;

use std::borrow::Cow;

use anyhow::{Context, Result};
use gpui::{
    App, AppContext, Application, Bounds, KeyBinding, Menu, MenuItem, TitlebarOptions,
    WindowBounds, WindowOptions, actions, px, rgb, size,
};
use gpui_component::{Root, Theme, ThemeMode};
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
        let fonts: [&[u8]; 4] = [
            include_bytes!("../assets/fonts/Montserrat-Regular.ttf"),
            include_bytes!("../assets/fonts/Montserrat-Medium.ttf"),
            include_bytes!("../assets/fonts/Montserrat-SemiBold.ttf"),
            include_bytes!("../assets/fonts/Montserrat-Bold.ttf"),
        ];
        let font_result = cx
            .text_system()
            .add_fonts(fonts.into_iter().map(Cow::Borrowed).collect());
        let theme = Theme::global_mut(cx);
        match font_result {
            Ok(()) => theme.font_family = "Montserrat".into(),
            Err(error) => tracing::warn!(%error, "Could not load Montserrat"),
        }
        theme.primary = rgb(0xa3eab7).into();
        theme.primary_foreground = rgb(0x101714).into();
        cx.on_action(|_: &Quit, cx| cx.quit());
        cx.bind_keys([KeyBinding::new("cmd-q", Quit, None)]);
        cx.set_menus(vec![Menu {
            name: "Ferrum".into(),
            items: vec![MenuItem::action("Quit Ferrum", Quit)],
        }]);

        let bounds = Bounds::centered(None, size(px(1200.0), px(810.0)), cx);
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            window_min_size: Some(size(px(840.0), px(560.0))),
            titlebar: Some(TitlebarOptions {
                title: Some("Ferrum".into()),
                ..Default::default()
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
