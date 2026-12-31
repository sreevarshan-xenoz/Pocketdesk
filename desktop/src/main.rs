//! Pocketdesk desktop app: pair phones, see and end sessions, read the log.
//!
//! It manages the server through the files they share (`core::local`), so it
//! works whether or not the server is running and opens no port of its own.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod activity_view;
mod app;
mod approve_view;
mod apps_view;
mod arrange_view;
mod browser_link_view;
mod cast_view;
mod clipboard_view;
mod computer_view;
mod computers_view;
mod deck_steps_view;
mod diagnostics_view;
mod direct_link_view;
mod fonts;
mod frame_pacing;
mod icons;
mod input_options;
mod kdeconnect_view;
mod keymap_view;
mod keys;
mod logs_view;
mod messages_view;
mod nav;
mod nearby_view;
mod network_profile;
mod notes_view;
mod notice;
mod nv12;
mod pair_view;
mod phone_files_view;
mod phone_hotspot;
mod phone_open;
mod phone_windows;
mod photos_view;
mod pick_file;
mod quick_share_view;
mod restart;
mod reveal;
mod screen_reader;
mod search_box;
mod settings_view;
mod single_instance;
#[cfg(target_os = "linux")]
mod system_theme;
mod theme;
mod type_view;
#[cfg(test)]
mod ui_tests;
mod video;
mod view_cursor;
mod view_fit;
mod view_follow;
#[cfg(windows)]
mod view_grab;
mod view_input;
#[cfg(test)]
mod view_latency_live;
#[cfg(test)]
mod view_latency_stages;
#[cfg(test)]
mod view_live;
mod view_mic;
mod view_pointer;
// Opens a window under Wayland: a Linux test.
#[cfg(all(test, target_os = "linux"))]
mod view_present_live;
mod view_present_trace;
// Moves windows about in a Wayland compositor of its own: a Linux test.
#[cfg(all(test, target_os = "linux"))]
mod view_stall_live;
mod widgets;

use eframe::egui;
// What the window shares with the tray program (E2).
use pocketdesk_core::local::phone_pins;
use pocketdesk_desktop::{icon, model, tray, tray_instance, tray_menu, words};

const TITLE: &str = "Pocketdesk";

fn main() -> eframe::Result {
    // M8: a tel: link from Windows, handed to the server program with no
    // console (this program has none to flash).
    let args: Vec<std::ffi::OsString> = std::env::args_os().collect();
    if args.get(1).is_some_and(|a| a == "--tel") {
        if let (Some(uri), Some(exe)) = (args.get(2), restart::server_exe_beside_app()) {
            let _ = restart::quiet(exe).arg("tel").arg(uri).spawn();
        }
        return Ok(());
    }
    // Apps part 2: a pinned phone app's shortcut starts this program with
    // `--open-phone-app <phone-id> <package>`, both checked as the packets'
    // are. The request goes to the running copy, or to this one once it is
    // up; neither brings the main window forward.
    let pinned = phone_pins::parse_args(std::env::args_os());
    let asked_now = pocketdesk_core::local::pin::now_unix;
    let Some(instance) = single_instance::acquire(TITLE, pinned.is_none()) else {
        if let (Some((phone, app)), Ok(dir)) = (&pinned, pocketdesk_core::local::paths::state_dir())
        {
            let _ =
                pocketdesk_core::local::app_open::request_phone_app(&dir, phone, app, asked_now());
            return Ok(());
        }
        // Another copy is running; it has been brought to the front, and
        // a page asked for goes to it (E2).
        if let (Some(page), Ok(dir)) = (
            nav::page_from_args(std::env::args_os()),
            pocketdesk_core::local::paths::state_dir(),
        ) {
            let now = pocketdesk_core::local::pin::now_unix();
            let _ = pocketdesk_core::local::app_open::request(&dir, page.key(), None, now);
        }
        return Ok(());
    };
    // `--page <name>` opens on a page (nav.rs names them).
    let page = nav::page_from_args(std::env::args_os());
    let state_dir = match pocketdesk_core::local::paths::state_dir() {
        Ok(dir) => dir,
        Err(e) => {
            eprintln!("Pocketdesk: {e}");
            std::process::exit(1);
        }
    };

    // The app this launch was asked to open, taken by the first look at the
    // state folder once the window is up.
    if let Some((phone, app)) = &pinned {
        let _ = pocketdesk_core::local::app_open::request_phone_app(
            &state_dir,
            phone,
            app,
            asked_now(),
        );
    }

    // E2: the tray program, when installed beside this window, holds the
    // tray (started now if it is not running), and closing the window
    // quits it. Otherwise the window holds the tray, which must exist on
    // the event-loop thread (Windows) before the window opens; without one
    // (e.g. no StatusNotifier host), closing the window quits too.
    let tray_program = std::env::current_exe()
        .ok()
        .and_then(|exe| tray_instance::program_beside(&exe));
    let tray = match tray_program {
        Some(program) => {
            if !tray_instance::running()
                && let Err(e) = tray_instance::start(&program)
            {
                eprintln!("Pocketdesk: the tray program did not start ({e})");
            }
            None
        }
        None => match tray::Tray::new() {
            Ok(tray) => Some(tray),
            Err(e) => {
                eprintln!("Pocketdesk: no tray icon ({e}); closing the window will quit");
                None
            }
        },
    };

    // The swap waits for the display's refresh (vsync), which never tears,
    // except on Wayland (a window the compositor does not show would stop
    // every window of the app) and where Settings say not to: a picture
    // then comes about a frame sooner, and the windows are paced instead.
    let vsync = frame_pacing::swap_waits_here(
        pocketdesk_core::local::config::Config::load().is_ok_and(|config| config.display_no_vsync),
    );
    let options = eframe::NativeOptions {
        glow_options: eframe::egui_glow::GlowConfiguration {
            vsync,
            ..Default::default()
        },
        viewport: egui::ViewportBuilder::default()
            .with_title(TITLE)
            // Room for the navigation and a page's widest rows (U1 review:
            // at 520x360 the navigation's last group was cut off).
            .with_inner_size([980.0, 680.0])
            .with_min_inner_size([640.0, 440.0])
            .with_icon(egui::IconData {
                rgba: icon::icon_rgba(64),
                width: 64,
                height: 64,
            }),
        // A throwaway instance (`POCKETDESK_CONFIG_DIR`, as R6a's second
        // server) keeps its window and page beside its config, never the
        // installed app's.
        persistence_path: std::env::var_os(pocketdesk_core::local::paths::CONFIG_DIR_VAR)
            .map(std::path::PathBuf::from)
            .filter(|dir| dir.is_absolute())
            .map(|dir| dir.join("app-window.ron")),
        ..Default::default()
    };
    // A later launch brings this window forward.
    instance.listen_for_launches();
    eframe::run_native(
        TITLE,
        options,
        Box::new(move |cc| {
            // PC5: a computer's screen is drawn as NV12 by a shader where
            // the app draws with glow.
            nv12::set_glow(cc.gl.is_some());
            // No swap that waits: no window draws more than twice a refresh.
            if !vsync {
                frame_pacing::install(&cc.egui_ctx);
            }
            // Glyphs for scripts egui's own fonts lack (U1).
            fonts::install(&cc.egui_ctx);
            // Lesser text readable in both themes (U1 review).
            theme::install(&cc.egui_ctx);
            screen_reader::install(&cc.egui_ctx);
            #[cfg(target_os = "linux")]
            system_theme::follow(&cc.egui_ctx);
            if tray.is_some() {
                let ctx = cc.egui_ctx.clone();
                tray::Tray::wake_on_click(move || ctx.request_repaint());
            }
            single_instance::wake_with(cc.egui_ctx.clone());
            // `--page`, else the page shown when the app last closed.
            let page = page.or_else(|| {
                cc.storage
                    .and_then(|s| s.get_string(app::PAGE_KEY))
                    .and_then(|key| app::Tab::from_key(&key))
                    .map(app::kept_page)
            });
            Ok(Box::new(app::PocketdeskApp::new(state_dir, tray, page)))
        }),
    )
}
