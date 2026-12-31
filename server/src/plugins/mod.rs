pub mod allowed;
pub mod audio_control;
pub mod battery;
pub mod clipboard;
pub mod computer_media;
pub mod deck;
pub mod exec;
pub mod file_browse;
pub mod find_file;
pub mod in_use;
pub mod input;
pub mod link_role;
pub mod links;
pub mod monitors;
pub mod note;
pub mod notification;
pub mod notification_reply;
pub mod pair;
pub mod peek;
pub mod phone_apps;
pub mod phone_battery;
pub mod phone_contacts;
pub mod phone_files;
pub mod phone_media;
pub mod phone_photos;
pub mod phone_screen;
pub mod phone_switches;
pub mod power;
pub mod privacy;
mod recent_files;
pub mod share;
pub mod siren;
pub mod sms;
pub mod tasks;
pub mod type_text;
pub mod typing;
pub mod wake_relay;
pub mod windows;

use pocketdesk_core::protocol::kdeconnect::{DeviceSender, NetworkPacket, PluginRegistry};

/// Answer a request the phone's permissions refused, for the requests a
/// phone waits on a reply for (a folder download, an audio request), so it
/// is told why instead of timing out. Others go unanswered.
pub async fn answer_denied(packet: &NetworkPacket, sender: &dyn DeviceSender) {
    share::answer_denied(packet, sender).await;
    find_file::answer_denied(packet, sender).await;
    audio_control::answer_denied(packet, sender).await;
    privacy::answer_denied(packet, sender).await;
    crate::virtual_screen::answer_denied(packet, sender).await;
    notification::answer_denied(packet, sender).await;
    tasks::answer_denied(packet, sender).await;
    peek::answer_denied(packet, sender).await;
    note::answer_denied(packet, sender).await;
    power::answer_denied(packet, sender).await;
    crate::power_later::answer_denied(packet, sender).await;
    crate::programs::answer_denied(packet, sender).await;
    crate::brightness::answer_denied(packet, sender).await;
    crate::open_programs::answer_denied(packet, sender).await;
    crate::open_windows::answer_denied(packet, sender).await;
    crate::phone_clips::answer_denied(packet, sender).await;
    type_text::answer_denied(packet, sender).await;
    crate::printing::answer_denied(packet, sender).await;
    exec::answer_denied(packet, sender).await;
    crate::terminal::answer_denied(packet, sender).await;
    crate::slides::answer_denied(packet, sender).await;
}

/// Packets the computer sends from outside its plugins: pushes and what a
/// connection is seeded with (ecosystem 1g). Announced with the plugins'
/// own in the identity, so a client learns of them too.
pub const SERVER_PUSHES: &[&str] = &[
    crate::driving::CONTROL,
    crate::hypr_events::EVENT_PACKET,
    crate::hypr_events::STATE_PACKET,
    crate::iroh_endpoint::ENDPOINT_PACKET,
    crate::wake_info::WAKE_INFO,
    // A spare phone as the wake helper: the computer tells the helper its
    // duty and each owner phone where the helper is.
    crate::wake_helper::DUTY,
    crate::wake_helper::INFO,
    // The Bluetooth fallback: where to dial this computer, and the ask for a
    // transfer link.
    pocketdesk_core::protocol::bluetooth::PACKET,
    pocketdesk_core::protocol::bluetooth::LINK_PACKET,
    // N1: the computer rings a phone with the packet a phone rings it with.
    crate::ring_phone::FIND,
];

/// What the computer's identity announces: the packet types its plugins
/// take, and those they and the server send ([`SERVER_PUSHES`]), sorted.
pub fn announced(registry: &PluginRegistry) -> (Vec<String>, Vec<String>) {
    let (incoming, mut outgoing) = registry.capability_sets();
    outgoing.extend(SERVER_PUSHES.iter().map(|t| (*t).to_string()));
    outgoing.sort();
    outgoing.dedup();
    (incoming, outgoing)
}

/// Shorthand for the full plugin registry type with every plugin registered.
pub type PluginSet = PluginRegistry;

/// Register every plugin and return the registry.
pub fn register_all() -> PluginSet {
    let mut registry = PluginRegistry::new();
    registry.register(battery::BatteryPlugin::new());
    registry.register(phone_battery::PhoneBatteryPlugin);
    registry.register(link_role::LinkRolePlugin);
    registry.register(allowed::AllowedPlugin);
    registry.register(typing::TypingPlugin);
    registry.register(phone_switches::PhoneSwitchesPlugin);
    registry.register(phone_apps::PhoneAppsPlugin);
    registry.register(phone_contacts::PhoneContactsPlugin);
    registry.register(phone_media::PhoneMediaPlugin);
    registry.register(computer_media::ComputerMediaPlugin);
    registry.register(in_use::InUsePlugin);
    registry.register(phone_files::PhoneFilesPlugin);
    registry.register(phone_photos::PhonePhotosPlugin);
    registry.register(crate::phone_location::PhoneLocationPlugin);
    registry.register(phone_screen::PhoneScreenPlugin);
    registry.register(crate::quiet_phone::PhoneQuietPlugin);
    registry.register(crate::virtual_screen::VirtualScreenPlugin);
    registry.register(crate::system_state::SystemPlugin);
    registry.register(crate::slides::SlidesPlugin);
    registry.register(clipboard::ClipboardPlugin::new());
    registry.register(notification::NotificationPlugin::new());
    registry.register(share::SharePlugin::new());
    registry.register(input::InputPlugin::new());
    registry.register(file_browse::FileBrowsePlugin::new());
    registry.register(find_file::FindFilePlugin);
    registry.register(power::PowerPlugin::new());
    registry.register(crate::power_later::PowerLaterPlugin);
    registry.register(crate::programs::ProgramsPlugin);
    registry.register(crate::brightness::BrightnessPlugin);
    registry.register(crate::open_programs::OpenProgramPlugin);
    registry.register(crate::open_windows::OpenWindowsPlugin);
    registry.register(crate::phone_clips::ClipHistoryPlugin);
    registry.register(crate::printing::PrintingPlugin);
    registry.register(exec::ExecPlugin::new());
    registry.register(crate::terminal::TerminalPlugin);
    registry.register(monitors::MonitorsPlugin);
    registry.register(windows::WindowsPlugin);
    registry.register(siren::SirenPlugin::new());
    registry.register(notification_reply::NotificationReplyPlugin);
    registry.register(wake_relay::WakeRelayPlugin);
    registry.register(privacy::PrivacyPlugin);
    registry.register(audio_control::AudioControlPlugin);
    registry.register(pair::PairPlugin);
    registry.register(sms::SmsPlugin);
    registry.register(links::LinksPlugin::default());
    registry.register(tasks::TasksPlugin);
    registry.register(deck::DeckPlugin);
    registry.register(type_text::TypeTextPlugin);
    registry.register(peek::PeekPlugin);
    registry.register(crate::asks::AskPlugin);
    registry.register(note::NotePlugin);
    registry.register(crate::remote_devices::RemoteDevicesPlugin);
    registry.register(crate::introductions::IntroductionsPlugin);
    registry.register(crate::wake_helper::WakeHelperPlugin);
    registry
}
