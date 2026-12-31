//! Pocketdesk Server Library
//!
//! Re-exports for integration testing. The `main.rs` binary uses these same modules.

pub mod alerts;
pub mod approvals;
pub mod asks;
pub mod audio_control;
pub(crate) mod away_lock;
pub mod bench;
pub(crate) mod bluetooth;
pub mod borrow_window;
pub mod brightness;
pub mod browser_host;
pub mod browser_link;
pub mod cast_relay;
pub mod cli;
pub(crate) mod clip_history;
pub(crate) mod clipboard_push;
pub mod computer_view;
pub mod computer_wake;
pub mod config;
pub mod conn_budget;
pub mod crash_report;
pub mod deck_steps;
pub mod direct_link;
pub mod done;
pub mod drawing;
#[cfg(windows)]
mod drawing_windows;
pub(crate) mod drive;
pub mod driving;
pub mod events;
pub mod fit_screen;
pub(crate) mod front_program;
// The fuzz targets' entry points (`fuzz/`), only under `cargo fuzz`.
#[cfg(target_os = "linux")]
pub mod attestation;
#[cfg(fuzzing)]
pub mod fuzzing;
pub mod gamepad_pad;
pub mod home_assistant;
pub mod hypr_events;
pub mod hyprland;
mod idle_cost;
pub mod inbox;
pub mod input_injector;
#[cfg(windows)]
mod input_pen_windows;
mod input_queue;
#[cfg(windows)]
mod input_sendinput;
#[cfg(windows)]
pub mod install_windows;
pub mod introductions;
pub mod iroh_endpoint;
pub mod kde;
pub mod kdeconnect_compat;
mod kept_both;
pub mod kept_folders;
pub mod laser;
#[cfg(target_os = "linux")]
mod laser_linux;
#[cfg(windows)]
mod laser_windows;
pub mod lend_window;
pub mod live_sessions;
pub mod local_api;
pub mod media;
#[cfg(not(windows))]
pub mod mic_relay;
#[cfg(windows)]
#[path = "mic_relay_windows.rs"]
pub mod mic_relay;
pub(crate) mod nearby;
pub mod nmea;
pub mod nmea_announce;
#[cfg(windows)]
mod notification_listener_windows;
pub mod notification_monitor;
pub mod offers;
pub mod open_programs;
pub mod open_windows;
pub mod overlay;
pub mod own_alerts;
pub mod packets;
#[cfg(target_os = "linux")]
pub mod pam_ask;
pub mod paused;
pub mod peer_computers;
pub mod pen;
pub mod phone_approves;
pub mod phone_camera;
pub mod phone_clips;
pub mod phone_location;
pub mod phone_sound;
pub mod platform;
pub mod plugins;
#[cfg(target_os = "linux")]
pub mod pointer_space;
pub mod power_later;
pub mod printing;
pub mod privacy;
pub mod programs;
#[cfg(not(windows))]
mod pw_out;
pub mod quick_share;
pub mod quiet_hours;
pub mod quiet_phone;
pub mod relay;
pub mod remote_devices;
pub mod remote_sound;
pub mod ring_phone;
pub mod scan_text;
pub mod screen_text;
pub mod service;
pub mod session_telemetry;
pub mod shared_input;
pub mod slides;
pub mod state;
pub(crate) mod stream_session;
pub mod sway_tree;
pub mod system_state;
pub mod tel_handler;
pub mod terminal;
pub mod toast_answers;
pub mod transfers;
pub mod v2_multiplexer;
pub mod virtual_screen;
pub mod wake_helper;
pub mod wake_info;
#[cfg(windows)]
pub mod windows_desktop;
