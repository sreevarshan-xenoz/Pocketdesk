//! The program in front on this computer (BF5): its file name on Windows,
//! its window's class on Hyprland. Read only when asked for.

/// The program in front, or `None` where it cannot be read.
#[cfg(windows)]
pub async fn name() -> Option<String> {
    tokio::task::spawn_blocking(|| crate::shared_input::game_lock::program_in_front().0)
        .await
        .ok()
        .filter(|name| !name.is_empty())
}

/// The program in front, or `None` where it cannot be read.
#[cfg(not(windows))]
pub async fn name() -> Option<String> {
    let ipc = crate::hyprland::HyprlandIpc::from_env().ok()?;
    let ask = tokio::time::timeout(std::time::Duration::from_secs(1), ipc.active_window());
    let window = ask.await.ok()?.ok()??;
    Some(window.class).filter(|class| !class.is_empty())
}
