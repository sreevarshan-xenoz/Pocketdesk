//! The desktop's light or dark style on Linux, for a window that follows it.
//!
//! winit knows it on Windows only: on Linux egui heard of none and drew the
//! app dark on every desktop. The settings portal says it (GNOME, KDE, and
//! any other with a portal backend), and tells when it changes. Where there
//! is no portal the app stays dark, as before.

use std::time::Duration;

use eframe::egui;
use futures_lite::StreamExt;
use zbus::zvariant::OwnedVariant;
use zbus::{Connection, Proxy};

const DESTINATION: &str = "org.freedesktop.portal.Desktop";
const PATH: &str = "/org/freedesktop/portal/desktop";
const INTERFACE: &str = "org.freedesktop.portal.Settings";
const NAMESPACE: &str = "org.freedesktop.appearance";
const KEY: &str = "color-scheme";

/// How long the window waits for the first answer, to open in it rather than
/// change a moment later. A portal that is not running yet may take longer:
/// its answer is taken when it comes.
const FIRST: Duration = Duration::from_millis(500);

/// Draw `ctx`'s windows, and their title bars where the app draws them, in
/// the desktop's style from now on.
pub fn follow(ctx: &egui::Context) {
    // Not one kept from the last time, should no portal answer now.
    ctx.set_theme(egui::ThemePreference::System);
    let (heard, first) = std::sync::mpsc::channel();
    let ctx = ctx.clone();
    let _ = std::thread::Builder::new()
        .name("system-theme".into())
        .spawn(move || {
            let Ok(runtime) = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
            else {
                return;
            };
            // Ends with an error where there is no portal, or as the bus goes.
            let _ = runtime.block_on(listen(|scheme| {
                ctx.set_theme(preference(scheme));
                ctx.request_repaint();
                let _ = heard.send(());
            }));
        });
    // An error at once where no portal answers: `heard` went with its thread.
    let _ = first.recv_timeout(FIRST);
}

/// The style for the portal's `color-scheme`: 1 asks for dark, 2 for light,
/// and none of the two is a desktop left as it comes, which is light.
fn preference(scheme: u32) -> egui::ThemePreference {
    if scheme == 1 {
        egui::ThemePreference::Dark
    } else {
        egui::ThemePreference::Light
    }
}

/// Tell `set` the scheme now and at each change.
async fn listen(set: impl Fn(u32)) -> zbus::Result<()> {
    let conn = Connection::session().await?;
    let portal: Proxy<'_> = Proxy::new(&conn, DESTINATION, PATH, INTERFACE).await?;
    // Before the read, so a change between the two is not missed.
    let mut changes = portal
        .receive_signal_with_args("SettingChanged", &[(0, NAMESPACE), (1, KEY)])
        .await?;
    // `Read`, as every version has it; it wraps the value once more than
    // `ReadOne` does.
    let now: OwnedVariant = portal.call("Read", &(NAMESPACE, KEY)).await?;
    if let Some(scheme) = number(&now) {
        set(scheme);
    }
    while let Some(change) = changes.next().await {
        let body = change.body();
        if let Ok((_, _, value)) = body.deserialize::<(String, String, OwnedVariant)>()
            && let Some(scheme) = number(&value)
        {
            set(scheme);
        }
    }
    Ok(())
}

/// The number in `value`, however many variants it is wrapped in.
fn number(value: &zbus::zvariant::Variant<'_>) -> Option<u32> {
    match value {
        zbus::zvariant::Variant::Variant(inner) => number(inner),
        zbus::zvariant::Variant::U32(n) => Some(*n),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use zbus::zvariant::Variant;

    /// A portal whose desktop is light.
    struct Settings;

    #[zbus::interface(name = "org.freedesktop.portal.Settings")]
    impl Settings {
        fn read(&self, namespace: &str, key: &str) -> OwnedVariant {
            assert_eq!((namespace, key), (NAMESPACE, KEY));
            let scheme = Variant::Variant(Box::new(Variant::U32(2)));
            OwnedVariant::try_from(scheme).unwrap()
        }
    }

    fn theme(ctx: &egui::Context) -> egui::ThemePreference {
        ctx.options(|o| o.theme_preference)
    }

    #[test]
    fn the_window_opens_in_the_desktops_style_and_follows_it() {
        use pocketdesk_core::test_bus::{on_private_bus, runtime, until};
        on_private_bus(
            "system_theme::tests::the_window_opens_in_the_desktops_style_and_follows_it",
            || {
                let ctx = egui::Context::default();
                ctx.set_theme(egui::ThemePreference::Light);
                follow(&ctx);
                assert_eq!(
                    theme(&ctx),
                    egui::ThemePreference::System,
                    "no portal: nothing kept from before"
                );
                let runtime = runtime();
                let desktop = runtime.block_on(async {
                    let conn = Connection::session().await.unwrap();
                    conn.object_server().at(PATH, Settings).await.unwrap();
                    conn.request_name(DESTINATION).await.unwrap();
                    conn
                });
                follow(&ctx);
                assert_eq!(theme(&ctx), egui::ThemePreference::Light);
                let say = |key: &str, value: u32| {
                    runtime
                        .block_on(desktop.emit_signal(
                            None::<&str>,
                            PATH,
                            INTERFACE,
                            "SettingChanged",
                            &(NAMESPACE, key, Variant::U32(value)),
                        ))
                        .unwrap();
                };
                say("contrast", 1);
                say(KEY, 1);
                until("dark", || theme(&ctx) == egui::ThemePreference::Dark);
                say(KEY, 0);
                until("light", || theme(&ctx) == egui::ThemePreference::Light);
            },
        );
    }
}
