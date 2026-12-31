//! JNI entry points for the Pocketdesk Android client.
//!
//! Kotlin side: `dev.pocketdesk.android.bridge.RustCore`. Every async API call
//! is bridged with `block_on` on a shared Tokio runtime and returns a JSON
//! envelope string: `{"ok": <value>}` or `{"error": "<message>"}`. Kotlin
//! polls; there is no callback channel yet.

mod api;
mod asks;
mod bluetooth;
mod cancel;
mod cast;
mod clipboard_push;
mod commands;
mod computer_media;
mod deck;
mod dial_race;
mod dials;
mod download;
mod extra_links;
mod in_use;
mod introductions;
mod link;
mod link_quiet;
mod links;
mod location_requests;
mod logcat;
mod media_presses;
mod notes;
mod notification_answers;
mod peer_names;
mod phone_actions;
mod phone_file_requests;
mod phone_screen;
mod photo_requests;
pub mod print;
mod quiet_requests;
mod rates;
mod record;
mod remote_devices;
mod session;
mod tasks;
mod terminal;
mod terminal_codes;
mod typing;
mod unpaired;
mod wake_helper;

pub(crate) use session::*;

use jni::JNIEnv;
use jni::objects::{JClass, JIntArray, JObject, JString, ReleaseMode};
use jni::sys::{jboolean, jbyteArray, jfloat, jint, jlong, jstring};
use std::sync::LazyLock;

/// Shared Tokio runtime used to `block_on` the async client API.
static RUNTIME: LazyLock<tokio::runtime::Runtime> = LazyLock::new(|| {
    // Every bridge call goes through this runtime, so this is the first
    // moment a log line can exist; install the logcat subscriber here.
    logcat::init();
    tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .expect("failed to build Tokio runtime")
});

/// Wrap a Rust result as the JSON envelope Kotlin expects.
fn envelope<T: serde::Serialize>(result: Result<T, String>) -> String {
    match result {
        Ok(v) => serde_json::json!({ "ok": v }).to_string(),
        Err(msg) => serde_json::json!({ "error": msg }).to_string(),
    }
}

/// Envelope for `Result<(), String>`.
fn envelope_unit(result: Result<(), String>) -> String {
    envelope(result.map(|()| serde_json::Value::Null))
}

fn to_jstring(env: &mut JNIEnv<'_>, json: String) -> jstring {
    match env.new_string(json) {
        Ok(s) => s.into_raw(),
        Err(_) => std::ptr::null_mut(),
    }
}

fn jstring_to_string(env: &mut JNIEnv<'_>, s: &JString) -> String {
    env.get_string(s)
        .map(|guard| guard.into())
        .unwrap_or_default()
}

/// Proves the Rust -> JNI -> Kotlin wiring works end to end.
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_pocketdesk_android_bridge_RustCore_nativeVersion(
    mut env: JNIEnv<'_>,
    _class: JClass<'_>,
) -> jstring {
    to_jstring(&mut env, api::version())
}

/// Initialize logging and backend state, and hand iroh the application
/// context. Idempotent.
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_pocketdesk_android_bridge_RustCore_nativeInit(
    env: JNIEnv<'_>,
    _class: JClass<'_>,
    context: JObject<'_>,
) {
    api::init_app();
    install_android_context(&env, &context);
}

/// Give iroh's resolver the JVM and the application context, once per
/// process. Through them it reads the network's DNS servers
/// (`LinkProperties.getDnsServers`); without them it has no system
/// configuration, and with the fallback off on Android (2a) every relay
/// lookup then fails, so the internet road is lost. The global reference is
/// kept for the process's
/// life, as the context must stay valid until it exits.
#[cfg(target_os = "android")]
fn install_android_context(env: &JNIEnv<'_>, context: &JObject<'_>) {
    static INSTALLED: std::sync::Once = std::sync::Once::new();
    INSTALLED.call_once(|| {
        let vm = match env.get_java_vm() {
            Ok(vm) => vm,
            Err(e) => {
                tracing::warn!("No JVM for the DNS resolver: {e}");
                return;
            }
        };
        let context = match env.new_global_ref(context) {
            Ok(global) => global,
            Err(e) => {
                tracing::warn!("No application context for the DNS resolver: {e}");
                return;
            }
        };
        let raw = context.as_obj().as_raw();
        std::mem::forget(context);
        // SAFETY: the JVM outlives the process's native code, and the
        // context's global reference is never deleted (forgotten above).
        unsafe {
            pocketdesk_core::streaming::iroh_connection::install_android_jni_context(
                vm.get_java_vm_pointer().cast(),
                raw.cast(),
            );
        }
    });
}

#[cfg(not(target_os = "android"))]
fn install_android_context(_env: &JNIEnv<'_>, _context: &JObject<'_>) {}

/// Set the persistent data directory (certs, trust store).
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_pocketdesk_android_bridge_RustCore_nativeSetDataDir(
    mut env: JNIEnv<'_>,
    _class: JClass<'_>,
    path: JString<'_>,
) {
    let path = jstring_to_string(&mut env, &path);
    if !path.is_empty() {
        api::set_data_dir(path);
    }
}

/// The name this phone gives itself to computers (U3).
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_pocketdesk_android_bridge_RustCore_nativeSetDeviceName(
    mut env: JNIEnv<'_>,
    _class: JClass<'_>,
    name: JString<'_>,
) {
    let name = jstring_to_string(&mut env, &name);
    if api::set_device_name(name) {
        RUNTIME.block_on(api::close_control_link());
    }
}

/// Close the live control link if it goes to the computer at `address`
/// (AX1, a card removed); whether it did.
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_pocketdesk_android_bridge_RustCore_nativeCloseControlLinkTo(
    mut env: JNIEnv<'_>,
    _class: JClass<'_>,
    address: JString<'_>,
) -> jboolean {
    let address = jstring_to_string(&mut env, &address);
    RUNTIME.block_on(api::close_control_link_to(&address)) as jboolean
}

/// Pin a desktop's certificate for `address` from a scanned pairing code.
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_pocketdesk_android_bridge_RustCore_nativePinPeerCertificate(
    mut env: JNIEnv<'_>,
    _class: JClass<'_>,
    address: JString<'_>,
    fingerprint: JString<'_>,
) -> jstring {
    let address = jstring_to_string(&mut env, &address);
    let fingerprint = jstring_to_string(&mut env, &fingerprint);
    let json = envelope(api::pin_peer_certificate(address, fingerprint));
    to_jstring(&mut env, json)
}

/// Forget the certificate trusted for `address` (the computer was removed).
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_pocketdesk_android_bridge_RustCore_nativeForgetPeerCertificate(
    mut env: JNIEnv<'_>,
    _class: JClass<'_>,
    address: JString<'_>,
) -> jstring {
    let address = jstring_to_string(&mut env, &address);
    let json = envelope_unit(api::forget_peer_certificate(address).map(|_| ()));
    to_jstring(&mut env, json)
}

/// Whether LAN (mDNS) discovery is currently active.
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_pocketdesk_android_bridge_RustCore_nativeIsDiscoveryActive(
    _env: JNIEnv<'_>,
    _class: JClass<'_>,
) -> jboolean {
    api::is_discovery_active() as jboolean
}

/// Open the KDE Connect control TCP connection. Returns the new connection
/// state (Debug formatting) in the envelope.
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_pocketdesk_android_bridge_RustCore_nativeConnectToPeer(
    mut env: JNIEnv<'_>,
    _class: JClass<'_>,
    address: JString<'_>,
    port: jint,
    wan_identity: JString<'_>,
) -> jstring {
    let address = jstring_to_string(&mut env, &address);
    // Empty: no internet road for this computer (T10a).
    let wan_identity = Some(jstring_to_string(&mut env, &wan_identity)).filter(|s| !s.is_empty());
    let json = envelope(
        RUNTIME
            .block_on(api::connect_to_peer(address, port as u16, wan_identity))
            .map(|state| format!("{state:?}")),
    );
    to_jstring(&mut env, json)
}

/// Run the control link to the computer at `address` (its control `port`)
/// on `fd`, one end of a socket pair the app pumps to and from an RFCOMM
/// socket it dialed (the Bluetooth fallback). Takes `fd` in every case,
/// closing it whenever the link does not come up on it. The envelope of
/// [`Java_dev_pocketdesk_android_bridge_RustCore_nativeConnectToPeer`].
#[cfg(unix)]
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_pocketdesk_android_bridge_RustCore_nativeConnectOverBluetooth(
    mut env: JNIEnv<'_>,
    _class: JClass<'_>,
    address: JString<'_>,
    port: jint,
    fd: jint,
) -> jstring {
    // Owned before anything can fail, so every way out closes it.
    let fd = owned_fd(fd);
    let address = jstring_to_string(&mut env, &address);
    let result = match fd {
        Some(fd) => RUNTIME
            .block_on(api::connect_over_bluetooth(address, port as u16, fd))
            .map(|state| format!("{state:?}")),
        None => Err("no Bluetooth stream".to_string()),
    };
    to_jstring(&mut env, envelope(result))
}

/// `fd` as this call's own, closed when dropped; `None` for no descriptor.
#[cfg(unix)]
fn owned_fd(fd: jint) -> Option<std::os::fd::OwnedFd> {
    use std::os::fd::FromRawFd;
    // SAFETY: the app gives up `fd` (ParcelFileDescriptor.detachFd), so this
    // is its only owner from here on.
    (fd >= 0).then(|| unsafe { std::os::fd::OwnedFd::from_raw_fd(fd) })
}

/// What the computer at `address` last said of its Bluetooth road, as JSON
/// `{address, service, link}`: its radio's address, the control service's
/// UUID, and the transfer service's UUID a link request is answered on;
/// `""` when it has said nothing.
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_pocketdesk_android_bridge_RustCore_nativeBluetoothInfo(
    mut env: JNIEnv<'_>,
    _class: JClass<'_>,
    address: JString<'_>,
) -> jstring {
    let address = jstring_to_string(&mut env, &address);
    let info = api::bluetooth_info(&address);
    to_jstring(&mut env, info)
}

/// The oldest transfer link the computer asked for over a Bluetooth control
/// link, `""` when none waits. The id is a u64 written as the decimal of the
/// signed 64-bit number with the same bits, so `String.toLong()` gives the
/// `Long` that [`Java_dev_pocketdesk_android_bridge_RustCore_nativeOfferBluetoothLink`]
/// takes back (an empty string, not a number, says none: every number is a
/// possible id).
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_pocketdesk_android_bridge_RustCore_nativeTakeBluetoothLinkRequest(
    mut env: JNIEnv<'_>,
    _class: JClass<'_>,
) -> jstring {
    let id = RUNTIME
        .block_on(api::take_bluetooth_link_request())
        .map(|id| link_id_to_java(id).to_string())
        .unwrap_or_default();
    to_jstring(&mut env, id)
}

/// A link id as the `Long` with the same bits.
fn link_id_to_java(id: u64) -> jlong {
    id as jlong
}

/// The link id a `Long` from [`link_id_to_java`] carries.
fn link_id_from_java(id: jlong) -> u64 {
    id as u64
}

/// Answer the computer's request for transfer link `id` on `fd`, one end of
/// a socket pair the app pumps to and from a new RFCOMM connection to the
/// computer's transfer service: the link hello, the transfer's TLS as at
/// home, then the transfer its key names takes the stream. Takes `fd` in
/// every case. Whether a transfer took it.
#[cfg(unix)]
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_pocketdesk_android_bridge_RustCore_nativeOfferBluetoothLink(
    _env: JNIEnv<'_>,
    _class: JClass<'_>,
    id: jlong,
    fd: jint,
) -> jboolean {
    let Some(fd) = owned_fd(fd) else {
        return 0;
    };
    RUNTIME.block_on(api::offer_bluetooth_link(link_id_from_java(id), fd)) as jboolean
}

/// The road the live control link came by: 0 home (or no link), 1 the
/// internet, 2 Bluetooth.
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_pocketdesk_android_bridge_RustCore_nativeControlRoad(
    _env: JNIEnv<'_>,
    _class: JClass<'_>,
) -> jint {
    jint::from(api::control_road())
}

/// Push clipboard content to the remote device.
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_pocketdesk_android_bridge_RustCore_nativeSendClipboard(
    mut env: JNIEnv<'_>,
    _class: JClass<'_>,
    address: JString<'_>,
    port: jint,
    content: JString<'_>,
) -> jstring {
    let address = jstring_to_string(&mut env, &address);
    let content = jstring_to_string(&mut env, &content);
    let json = envelope_unit(RUNTIME.block_on(api::send_clipboard(address, port as u16, content)));
    to_jstring(&mut env, json)
}

/// Pull clipboard content from the remote device.
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_pocketdesk_android_bridge_RustCore_nativeGetClipboard(
    mut env: JNIEnv<'_>,
    _class: JClass<'_>,
    address: JString<'_>,
    port: jint,
) -> jstring {
    let address = jstring_to_string(&mut env, &address);
    let json = envelope(RUNTIME.block_on(api::get_clipboard(address, port as u16)));
    to_jstring(&mut env, json)
}

/// The desktop's clipboard as JSON: `{content}` or `{image: {id, size}}` (N4).
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_pocketdesk_android_bridge_RustCore_nativeGetClipboardState(
    mut env: JNIEnv<'_>,
    _class: JClass<'_>,
    address: JString<'_>,
    port: jint,
) -> jstring {
    let address = jstring_to_string(&mut env, &address);
    let json = envelope(RUNTIME.block_on(api::get_clipboard_state(address, port as u16)));
    to_jstring(&mut env, json)
}

/// Put the PNG at `path` on the desktop's clipboard (N4).
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_pocketdesk_android_bridge_RustCore_nativeSendClipboardImage(
    mut env: JNIEnv<'_>,
    _class: JClass<'_>,
    address: JString<'_>,
    port: jint,
    path: JString<'_>,
) -> jstring {
    let address = jstring_to_string(&mut env, &address);
    let path = jstring_to_string(&mut env, &path);
    let json =
        envelope_unit(RUNTIME.block_on(api::send_clipboard_image(address, port as u16, path)));
    to_jstring(&mut env, json)
}

/// Download the desktop's clipboard image `id` into `path` (N4).
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_pocketdesk_android_bridge_RustCore_nativeFetchClipboardImage(
    mut env: JNIEnv<'_>,
    _class: JClass<'_>,
    address: JString<'_>,
    port: jint,
    id: JString<'_>,
    path: JString<'_>,
) -> jstring {
    let address = jstring_to_string(&mut env, &address);
    let id = jstring_to_string(&mut env, &id);
    let path = jstring_to_string(&mut env, &path);
    let json = envelope(RUNTIME.block_on(download::fetch_clipboard_image(
        address,
        port as u16,
        id,
        path,
    )));
    to_jstring(&mut env, json)
}

/// One still of the computer's screen into `path`, a JPEG (BF2); a refusal
/// is its reason alone.
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_pocketdesk_android_bridge_RustCore_nativeFetchPeek(
    mut env: JNIEnv<'_>,
    _class: JClass<'_>,
    address: JString<'_>,
    port: jint,
    path: JString<'_>,
) -> jstring {
    let address = jstring_to_string(&mut env, &address);
    let path = jstring_to_string(&mut env, &path);
    let json = envelope(RUNTIME.block_on(download::fetch_peek(address, port as u16, path)));
    to_jstring(&mut env, json)
}

/// The words on the computer's screen into `path`, as UTF-8 text; a refusal
/// is its reason alone.
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_pocketdesk_android_bridge_RustCore_nativeFetchPeekText(
    mut env: JNIEnv<'_>,
    _class: JClass<'_>,
    address: JString<'_>,
    port: jint,
    path: JString<'_>,
) -> jstring {
    let address = jstring_to_string(&mut env, &address);
    let path = jstring_to_string(&mut env, &path);
    let json = envelope(RUNTIME.block_on(download::fetch_peek_text(address, port as u16, path)));
    to_jstring(&mut env, json)
}

/// Show one of this phone's notifications on the desktop, asking it to say
/// it read it (C3): `acked`, `refused`, `unanswered` or `pushed`.
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_pocketdesk_android_bridge_RustCore_nativeSendNotificationAcked(
    mut env: JNIEnv<'_>,
    _class: JClass<'_>,
    address: JString<'_>,
    port: jint,
    body: JString<'_>,
) -> jstring {
    let address = jstring_to_string(&mut env, &address);
    let body = jstring_to_string(&mut env, &body);
    let json = envelope(RUNTIME.block_on(api::send_notification_acked(address, port as u16, body)));
    to_jstring(&mut env, json)
}

/// Drain pending KDE Connect packets as JSON strings.
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_pocketdesk_android_bridge_RustCore_nativePollIncomingPackets(
    mut env: JNIEnv<'_>,
    _class: JClass<'_>,
) -> jstring {
    let packets = RUNTIME.block_on(api::poll_incoming_packets());
    let json = serde_json::to_string(&packets).unwrap_or_else(|_| "[]".to_string());
    to_jstring(&mut env, json)
}

/// Whether the computer at `address` shows a phone's ongoing updates as
/// one card (N4), as it said when last heard.
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_pocketdesk_android_bridge_RustCore_nativeTakesLive(
    mut env: JNIEnv<'_>,
    _class: JClass<'_>,
    address: JString<'_>,
) -> jboolean {
    let address = jstring_to_string(&mut env, &address);
    crate::peer_names::takes_live(&address) as jboolean
}

/// Whether the computer at `address` keeps a phone's folders, as it said when
/// last heard: an older one would take a kept folder's files as folder sends.
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_pocketdesk_android_bridge_RustCore_nativeTakesKept(
    mut env: JNIEnv<'_>,
    _class: JClass<'_>,
    address: JString<'_>,
) -> jboolean {
    let address = jstring_to_string(&mut env, &address);
    crate::peer_names::takes_kept(&address) as jboolean
}

/// Whether a streaming session is currently active.
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_pocketdesk_android_bridge_RustCore_nativeIsStreamingActive(
    _env: JNIEnv<'_>,
    _class: JClass<'_>,
) -> jboolean {
    api::is_streaming_active() as jboolean
}

/// Why the streaming connection closed; empty while it is open.
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_pocketdesk_android_bridge_RustCore_nativeStreamClosedReason(
    mut env: JNIEnv<'_>,
    _class: JClass<'_>,
) -> jstring {
    to_jstring(&mut env, api::stream_closed_reason().unwrap_or_default())
}

/// Last measured streaming RTT in microseconds.
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_pocketdesk_android_bridge_RustCore_nativeGetStreamingRtt(
    _env: JNIEnv<'_>,
    _class: JClass<'_>,
) -> jint {
    let rtt_us = api::get_streaming_rtt();
    i32::try_from(rtt_us).unwrap_or(i32::MAX)
}

/// Streaming stats snapshot (fps, bitrate, ...) as JSON.
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_pocketdesk_android_bridge_RustCore_nativeGetStreamingStats(
    mut env: JNIEnv<'_>,
    _class: JClass<'_>,
) -> jstring {
    let stats = api::get_streaming_stats();
    let json = serde_json::to_string(&stats).unwrap_or_else(|e| format!(r#"{{"error":"{e}"}}"#));
    to_jstring(&mut env, json)
}

/// Stop the active streaming session.
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_pocketdesk_android_bridge_RustCore_nativeStopStreaming(
    mut env: JNIEnv<'_>,
    _class: JClass<'_>,
) -> jstring {
    let json = envelope_unit(RUNTIME.block_on(api::stop_streaming()));
    to_jstring(&mut env, json)
}

/// Start a QUIC streaming session. `monitor_index` < 0 selects the default.
/// `codec_caps` is the client's decodable codec bitmask (R4 C1: bit 0 = HEVC).
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_pocketdesk_android_bridge_RustCore_nativeConnectStreaming(
    mut env: JNIEnv<'_>,
    _class: JClass<'_>,
    address: JString<'_>,
    port: jint,
    monitor_index: jint,
    codec_caps: jint,
) -> jstring {
    let address = jstring_to_string(&mut env, &address);
    let monitor = if monitor_index < 0 {
        None
    } else {
        Some(monitor_index as u32)
    };
    let json = envelope_unit(RUNTIME.block_on(api::connect_streaming(
        address,
        port as u16,
        monitor,
        codec_caps as u8,
        pocketdesk_core::streaming::SessionMode::Screen,
    )));
    to_jstring(&mut env, json)
}

/// Connect to the computer's screen with the home and internet roads dialed
/// at once (BG6), the first to answer carrying the session: `{"ok": "lan"}`
/// or `{"ok": "wan"}`, or `{"error": reason}`.
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_pocketdesk_android_bridge_RustCore_nativeConnectStreamingRace(
    mut env: JNIEnv<'_>,
    _class: JClass<'_>,
    address: JString<'_>,
    port: jint,
    identity_json: JString<'_>,
    monitor_index: jint,
    codec_caps: jint,
) -> jstring {
    let address = jstring_to_string(&mut env, &address);
    let identity = jstring_to_string(&mut env, &identity_json);
    let monitor = if monitor_index < 0 {
        None
    } else {
        Some(monitor_index as u32)
    };
    let json = envelope(RUNTIME.block_on(api::connect_streaming_race(
        address,
        port as u16,
        identity,
        monitor,
        codec_caps as u8,
        pocketdesk_core::streaming::SessionMode::Screen,
    )));
    to_jstring(&mut env, json)
}

/// Run a screen session with the computer at `address` on `fd`, one end of
/// a socket pair the app pumps to and from an RFCOMM socket it dialed to the
/// computer's transfer service (the Bluetooth fallback, phase 2c). Takes
/// `fd` in every case, closing it whenever the session does not come up on
/// it. The envelope of
/// [`Java_dev_pocketdesk_android_bridge_RustCore_nativeConnectStreamingWan`].
#[cfg(unix)]
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_pocketdesk_android_bridge_RustCore_nativeConnectStreamingBluetooth(
    mut env: JNIEnv<'_>,
    _class: JClass<'_>,
    address: JString<'_>,
    fd: jint,
    monitor_index: jint,
    codec_caps: jint,
) -> jstring {
    // Owned before anything can fail, so every way out closes it.
    let fd = owned_fd(fd);
    let address = jstring_to_string(&mut env, &address);
    let monitor = (monitor_index >= 0).then_some(monitor_index as u32);
    let result = match fd {
        Some(fd) => RUNTIME.block_on(api::connect_streaming_bluetooth(
            address,
            fd,
            monitor,
            codec_caps as u8,
            pocketdesk_core::streaming::SessionMode::Screen,
        )),
        None => Err("no Bluetooth stream".to_string()),
    };
    to_jstring(&mut env, envelope_unit(result))
}

/// Connect the phone as a remote (T10i): an input-only session, no picture
/// or sound, to `address:port` on the LAN.
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_pocketdesk_android_bridge_RustCore_nativeConnectRemote(
    mut env: JNIEnv<'_>,
    _class: JClass<'_>,
    address: JString<'_>,
    port: jint,
) -> jstring {
    let address = jstring_to_string(&mut env, &address);
    let json = envelope_unit(RUNTIME.block_on(api::connect_streaming(
        address,
        port as u16,
        None,
        0,
        pocketdesk_core::streaming::SessionMode::InputOnly,
    )));
    to_jstring(&mut env, json)
}

/// [`Java_dev_pocketdesk_android_bridge_RustCore_nativeConnectRemote`] over
/// the iroh WAN path, with the desktop's cached endpoint identity.
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_pocketdesk_android_bridge_RustCore_nativeConnectRemoteWan(
    mut env: JNIEnv<'_>,
    _class: JClass<'_>,
    address: JString<'_>,
    identity_json: JString<'_>,
) -> jstring {
    let address = jstring_to_string(&mut env, &address);
    let identity = jstring_to_string(&mut env, &identity_json);
    let json = envelope_unit(RUNTIME.block_on(api::connect_streaming_wan(
        address,
        identity,
        None,
        0,
        pocketdesk_core::streaming::SessionMode::InputOnly,
    )));
    to_jstring(&mut env, json)
}

/// The phone as the computer's speaker and mic (N5): a sound session to
/// `address:port` on the LAN, sound both ways and no picture or input. Its
/// state is `nativeRemoteState`'s, as a remote's.
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_pocketdesk_android_bridge_RustCore_nativeConnectSound(
    mut env: JNIEnv<'_>,
    _class: JClass<'_>,
    address: JString<'_>,
    port: jint,
) -> jstring {
    let address = jstring_to_string(&mut env, &address);
    let json = envelope_unit(RUNTIME.block_on(api::connect_streaming(
        address,
        port as u16,
        None,
        0,
        pocketdesk_core::streaming::SessionMode::Sound,
    )));
    to_jstring(&mut env, json)
}

/// [`Java_dev_pocketdesk_android_bridge_RustCore_nativeConnectSound`] over
/// the iroh WAN path, with the desktop's cached endpoint identity.
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_pocketdesk_android_bridge_RustCore_nativeConnectSoundWan(
    mut env: JNIEnv<'_>,
    _class: JClass<'_>,
    address: JString<'_>,
    identity_json: JString<'_>,
) -> jstring {
    let address = jstring_to_string(&mut env, &address);
    let identity = jstring_to_string(&mut env, &identity_json);
    let json = envelope_unit(RUNTIME.block_on(api::connect_streaming_wan(
        address,
        identity,
        None,
        0,
        pocketdesk_core::streaming::SessionMode::Sound,
    )));
    to_jstring(&mut env, json)
}

/// Show this phone's screen on the computer (T10k): a cast session to
/// `address:port` on the LAN; with `sound_alone`, its sound and nothing
/// else (M7). Its config and frames go through
/// `nativeCastConfig` / `nativeCastFrame`; its state is `nativeCastState`'s.
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_pocketdesk_android_bridge_RustCore_nativeConnectCast(
    mut env: JNIEnv<'_>,
    _class: JClass<'_>,
    address: JString<'_>,
    port: jint,
    sound_alone: jboolean,
    webcam: jboolean,
    windows: jboolean,
) -> jstring {
    let address = jstring_to_string(&mut env, &address);
    let json = envelope_unit(RUNTIME.block_on(api::connect_streaming(
        address,
        port as u16,
        None,
        0,
        cast_mode(sound_alone, webcam, windows),
    )));
    to_jstring(&mut env, json)
}

/// [`Java_dev_pocketdesk_android_bridge_RustCore_nativeConnectCast`] over
/// the iroh WAN path, with the desktop's cached endpoint identity.
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_pocketdesk_android_bridge_RustCore_nativeConnectCastWan(
    mut env: JNIEnv<'_>,
    _class: JClass<'_>,
    address: JString<'_>,
    identity_json: JString<'_>,
    sound_alone: jboolean,
    webcam: jboolean,
    windows: jboolean,
) -> jstring {
    let address = jstring_to_string(&mut env, &address);
    let identity = jstring_to_string(&mut env, &identity_json);
    let json = envelope_unit(RUNTIME.block_on(api::connect_streaming_wan(
        address,
        identity,
        None,
        0,
        cast_mode(sound_alone, webcam, windows),
    )));
    to_jstring(&mut env, json)
}

/// A cast's mode: its screen, its sound alone (M7), its camera as the
/// computer's camera (F6 part 2), or app windows with no screen of the
/// phone's (Phone apps tier 2).
fn cast_mode(
    sound_alone: jboolean,
    webcam: jboolean,
    windows: jboolean,
) -> pocketdesk_core::streaming::SessionMode {
    if sound_alone != 0 {
        pocketdesk_core::streaming::SessionMode::PhoneSound
    } else if webcam != 0 {
        pocketdesk_core::streaming::SessionMode::Webcam
    } else if windows != 0 {
        pocketdesk_core::streaming::SessionMode::Windows
    } else {
        pocketdesk_core::streaming::SessionMode::Cast
    }
}

/// The cast's encoder (re)started at `width`×`height` (T10k): 0 queued, 1
/// the link is behind (try again), 2 no cast session.
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_pocketdesk_android_bridge_RustCore_nativeCastConfig(
    _env: JNIEnv<'_>,
    _class: JClass<'_>,
    width: jint,
    height: jint,
) -> jint {
    let (Ok(width), Ok(height)) = (u16::try_from(width), u16::try_from(height)) else {
        return cast::NO_CAST;
    };
    RUNTIME.block_on(cast::config(width, height))
}

/// One Opus packet of the phone's sound with its cast (K5): 0 queued, 1
/// dropped (the link is behind, or a packet out of bounds), 2 no cast.
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_pocketdesk_android_bridge_RustCore_nativeCastAudio(
    env: JNIEnv<'_>,
    _class: JClass<'_>,
    packet: jni::objects::JByteArray<'_>,
) -> jint {
    match env.convert_byte_array(&packet) {
        Ok(opus) => cast::audio(&opus),
        Err(_) => cast::FULL,
    }
}

/// One access unit of the cast (T10k), `size` bytes at `offset` of a direct
/// buffer (MediaCodec's output), copied before this returns: 0 queued, 1
/// dropped as the link is behind (send a keyframe), 2 no cast session.
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_pocketdesk_android_bridge_RustCore_nativeCastFrame(
    env: JNIEnv<'_>,
    _class: JClass<'_>,
    buffer: jni::objects::JByteBuffer<'_>,
    offset: jint,
    size: jint,
    keyframe: jboolean,
    seq: jlong,
) -> jint {
    let (Ok(offset), Ok(size)) = (usize::try_from(offset), usize::try_from(size)) else {
        return cast::NO_CAST;
    };
    let (Ok(address), Ok(capacity)) = (
        env.get_direct_buffer_address(&buffer),
        env.get_direct_buffer_capacity(&buffer),
    ) else {
        return cast::NO_CAST;
    };
    if address.is_null() || offset.checked_add(size).is_none_or(|end| end > capacity) {
        return cast::NO_CAST;
    }
    // SAFETY: the buffer is direct, `offset + size` is within its capacity,
    // and the caller keeps it alive and unchanged until this returns.
    let access_unit = unsafe { std::slice::from_raw_parts(address.add(offset), size) };
    cast::frame(keyframe != 0, seq as u64, access_unit)
}

/// App window `window`'s encoder (re)started at `width`×`height` (Phone
/// apps tier 2); `input`: the phone takes the computer's touch and typing in
/// it. 0 queued, 1 the link is behind (try again), 2 no cast session.
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_pocketdesk_android_bridge_RustCore_nativeCastWindowConfig(
    _env: JNIEnv<'_>,
    _class: JClass<'_>,
    window: jint,
    width: jint,
    height: jint,
    input: jboolean,
) -> jint {
    let (Ok(window), Ok(width), Ok(height)) = (
        u8::try_from(window),
        u16::try_from(width),
        u16::try_from(height),
    ) else {
        return cast::NO_CAST;
    };
    RUNTIME.block_on(cast::window_config(window, width, height, input != 0))
}

/// One access unit of app window `window` (Phone apps tier 2), as
/// `nativeCastFrame` takes one of the screen's.
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_pocketdesk_android_bridge_RustCore_nativeCastWindowFrame(
    env: JNIEnv<'_>,
    _class: JClass<'_>,
    window: jint,
    buffer: jni::objects::JByteBuffer<'_>,
    offset: jint,
    size: jint,
    keyframe: jboolean,
    seq: jlong,
) -> jint {
    let (Ok(window), Ok(offset), Ok(size)) = (
        u8::try_from(window),
        usize::try_from(offset),
        usize::try_from(size),
    ) else {
        return cast::NO_CAST;
    };
    let (Ok(address), Ok(capacity)) = (
        env.get_direct_buffer_address(&buffer),
        env.get_direct_buffer_capacity(&buffer),
    ) else {
        return cast::NO_CAST;
    };
    if address.is_null() || offset.checked_add(size).is_none_or(|end| end > capacity) {
        return cast::NO_CAST;
    }
    // SAFETY: the buffer is direct, `offset + size` is within its capacity,
    // and the caller keeps it alive and unchanged until this returns.
    let access_unit = unsafe { std::slice::from_raw_parts(address.add(offset), size) };
    cast::window_frame(window, keyframe != 0, seq as u64, access_unit)
}

/// App window `window` ended on the phone (Phone apps tier 2).
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_pocketdesk_android_bridge_RustCore_nativeCastWindowClosed(
    _env: JNIEnv<'_>,
    _class: JClass<'_>,
    window: jint,
) -> jint {
    let Ok(window) = u8::try_from(window) else {
        return cast::NO_CAST;
    };
    RUNTIME.block_on(cast::window_closed(window))
}

/// Whether the computer asked for a keyframe of app window `window` since the
/// last look (Phone apps tier 2).
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_pocketdesk_android_bridge_RustCore_nativeCastWindowKeyframeWanted(
    _env: JNIEnv<'_>,
    _class: JClass<'_>,
    window: jint,
) -> jboolean {
    let Ok(window) = u8::try_from(window) else {
        return 0;
    };
    jboolean::from(cast::window_keyframe_wanted(window))
}

/// The cast session's state (T10k), as `nativeRemoteState`'s, but `none`
/// while the phone's session is not a cast.
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_pocketdesk_android_bridge_RustCore_nativeCastState(
    mut env: JNIEnv<'_>,
    _class: JClass<'_>,
) -> jstring {
    let json = api::cast_state();
    to_jstring(&mut env, json)
}

/// End the phone's session if it is a cast, and no other (T10k).
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_pocketdesk_android_bridge_RustCore_nativeStopCast(
    _env: JNIEnv<'_>,
    _class: JClass<'_>,
) {
    RUNTIME.block_on(api::stop_cast());
}

/// Tell the computer whether this phone takes control now (C8): 0 sent, 1
/// the link is behind, 2 no cast session.
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_pocketdesk_android_bridge_RustCore_nativeCastControlState(
    _env: JNIEnv<'_>,
    _class: JClass<'_>,
    on: jboolean,
) -> jint {
    RUNTIME.block_on(cast::control_state(on != 0))
}

/// The next control batch from the computer as JSON, waiting up to
/// `timeout_ms`, or null (C8).
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_pocketdesk_android_bridge_RustCore_nativeCastControlTake(
    mut env: JNIEnv<'_>,
    _class: JClass<'_>,
    timeout_ms: jint,
) -> jstring {
    let timeout = std::time::Duration::from_millis(u64::try_from(timeout_ms).unwrap_or(0));
    match cast::take_control(timeout) {
        Some(json) => to_jstring(&mut env, json),
        None => std::ptr::null_mut(),
    }
}

/// Whether the computer asked the cast for a keyframe since the last look.
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_pocketdesk_android_bridge_RustCore_nativeCastKeyframeWanted(
    _env: JNIEnv<'_>,
    _class: JClass<'_>,
) -> jboolean {
    jboolean::from(cast::keyframe_wanted())
}

/// The remote session's state (T10i): `{"state": "none" | "waiting" |
/// "ready" | "tooOld"}`.
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_pocketdesk_android_bridge_RustCore_nativeRemoteState(
    mut env: JNIEnv<'_>,
    _class: JClass<'_>,
) -> jstring {
    let json = api::remote_state();
    to_jstring(&mut env, json)
}

/// The cached iroh WAN identity of the computer at `address`:`port`, or
/// `{"ok": null}` if it came from another computer or none came (AQ3).
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_pocketdesk_android_bridge_RustCore_nativeGetWanIdentity(
    mut env: JNIEnv<'_>,
    _class: JClass<'_>,
    address: JString<'_>,
    port: jint,
) -> jstring {
    let address = jstring_to_string(&mut env, &address);
    let json = envelope(Ok(
        RUNTIME.block_on(api::get_wan_identity(&address, port as u16))
    ));
    to_jstring(&mut env, json)
}

/// Drain up to 16 encoded H.264 frames as a binary blob for MediaCodec.
///
/// Wire format (all big-endian):
/// `u32 count`, then per frame `u32 data_len`, `u8 flags` (bit 0 = keyframe),
/// `u64 sequence`, `data_len` bytes of Annex-B NAL data.
/// Returns an empty byte array when no frames are available.
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_pocketdesk_android_bridge_RustCore_nativeReceiveFrames(
    env: JNIEnv<'_>,
    _class: JClass<'_>,
    timeout_ms: jint,
) -> jbyteArray {
    let frames = RUNTIME.block_on(api::receive_frames(timeout_ms.max(0) as u64));
    let total: usize = frames.iter().map(|f| 17 + f.data.len()).sum();
    let mut buf = Vec::with_capacity(4 + total);
    buf.extend_from_slice(&(frames.len() as u32).to_be_bytes());
    for frame in &frames {
        buf.extend_from_slice(&(frame.data.len() as u32).to_be_bytes());
        buf.push(frame.is_keyframe as u8);
        buf.extend_from_slice(&frame.sequence.to_be_bytes());
        buf.extend_from_slice(&frame.data);
    }
    match env.byte_array_from_slice(&buf) {
        Ok(arr) => arr.into_raw(),
        Err(_) => std::ptr::null_mut(),
    }
}

/// Drain up to 32 Opus audio packets as a binary blob; see
/// [`api::audio_payload`] for the layout.
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_pocketdesk_android_bridge_RustCore_nativeReceiveAudio(
    env: JNIEnv<'_>,
    _class: JClass<'_>,
    timeout_ms: jint,
) -> jbyteArray {
    let packets = RUNTIME.block_on(api::receive_audio(timeout_ms.max(0) as u64));
    match env.byte_array_from_slice(&api::audio_payload(&packets)) {
        Ok(arr) => arr.into_raw(),
        Err(_) => std::ptr::null_mut(),
    }
}

/// Send a pointer event over the streaming (QUIC) or control channel.
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_pocketdesk_android_bridge_RustCore_nativeSendMouseEvent(
    mut env: JNIEnv<'_>,
    _class: JClass<'_>,
    address: JString<'_>,
    port: jint,
    x: jfloat,
    y: jfloat,
    button: jint,
    is_pressed: jboolean,
) -> jstring {
    let address = jstring_to_string(&mut env, &address);
    let json = envelope_unit(RUNTIME.block_on(api::send_mouse_event(
        address,
        port as u16,
        x,
        y,
        button,
        is_pressed != 0,
    )));
    to_jstring(&mut env, json)
}

/// Send a normalized absolute pointer position (0..=65535 per axis).
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_pocketdesk_android_bridge_RustCore_nativeSendMouseAbs(
    mut env: JNIEnv<'_>,
    _class: JClass<'_>,
    x_norm: jint,
    y_norm: jint,
) -> jstring {
    let clamp = |v: jint| v.clamp(0, u16::MAX as i32) as u16;
    let json = envelope_unit(RUNTIME.block_on(api::send_mouse_abs(clamp(x_norm), clamp(y_norm))));
    to_jstring(&mut env, json)
}

/// Send one pen sample (E3): position 0..=65535 as an absolute move,
/// pressure 0..=65535, tilt in degrees, and the `PEN_*` flags.
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_pocketdesk_android_bridge_RustCore_nativeSendPen(
    mut env: JNIEnv<'_>,
    _class: JClass<'_>,
    x_norm: jint,
    y_norm: jint,
    pressure: jint,
    tilt_x: jint,
    tilt_y: jint,
    flags: jint,
) -> jstring {
    let unsigned = |v: jint| v.clamp(0, u16::MAX as i32) as u16;
    let tilt = |v: jint| {
        let max = i32::from(pocketdesk_core::streaming::input_packet::PEN_MAX_TILT);
        v.clamp(-max, max) as i8
    };
    let sample = pocketdesk_core::streaming::PenSample {
        x_norm: unsigned(x_norm),
        y_norm: unsigned(y_norm),
        pressure: unsigned(pressure),
        tilt_x: tilt(tilt_x),
        tilt_y: tilt(tilt_y),
        flags: (flags & 0xFF) as u8,
    };
    let json = envelope_unit(RUNTIME.block_on(api::send_pen(sample)));
    to_jstring(&mut env, json)
}

/// Move the laser dot by `dx`/`dy` pointer pixels, or hide it (G4).
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_pocketdesk_android_bridge_RustCore_nativeSendLaser(
    mut env: JNIEnv<'_>,
    _class: JClass<'_>,
    dx: jint,
    dy: jint,
    show: jboolean,
) -> jstring {
    let held = |v: jint| v.clamp(i16::MIN as i32, i16::MAX as i32) as i16;
    let json = envelope_unit(RUNTIME.block_on(api::send_laser(held(dx), held(dy), show != 0)));
    to_jstring(&mut env, json)
}

/// Whether the remote's computer draws a laser dot (G4).
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_pocketdesk_android_bridge_RustCore_nativeLaserSupported(
    _env: JNIEnv<'_>,
    _class: JClass<'_>,
) -> jboolean {
    api::laser_supported() as jboolean
}

/// Whether the screen session's computer shows what the phone draws.
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_pocketdesk_android_bridge_RustCore_nativeDrawingSupported(
    _env: JNIEnv<'_>,
    _class: JClass<'_>,
) -> jboolean {
    api::drawing_supported() as jboolean
}

/// Draw over the screen session's screen. `points` are `x, y` in turn: those
/// of a line's new part, an arrow's start and tip, or none to take the
/// newest stroke away (`arrow` false) or all of them (`arrow` true).
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_pocketdesk_android_bridge_RustCore_nativeSendDraw(
    mut env: JNIEnv<'_>,
    _class: JClass<'_>,
    stroke: jint,
    colour: jint,
    width: jint,
    arrow: jboolean,
    points: JIntArray<'_>,
) -> jstring {
    use pocketdesk_core::streaming::drawing::DrawStep;
    let mut values = vec![0; env.get_array_length(&points).unwrap_or(0).max(0) as usize];
    if env.get_int_array_region(&points, 0, &mut values).is_err() {
        let _ = env.exception_clear();
        values.clear();
    }
    let axis = |v: jint| v.clamp(0, u16::MAX as i32) as u16;
    let points: Vec<_> = values
        .as_chunks::<2>()
        .0
        .iter()
        .map(|[x, y]| (axis(*x), axis(*y)))
        .collect();
    let (stroke, colour, width) = (stroke as u16, colour as u8, width as u8);
    let step = match (&points[..], arrow != 0) {
        ([], true) => DrawStep::Clear,
        ([], false) => DrawStep::Undo,
        ([from, .., to], true) => DrawStep::Arrow {
            stroke,
            colour,
            width,
            from: *from,
            to: *to,
        },
        _ => DrawStep::Line {
            stroke,
            colour,
            width,
            points,
        },
    };
    let json = envelope_unit(RUNTIME.block_on(api::send_draw(step)));
    to_jstring(&mut env, json)
}

/// Whether the screen session's computer takes a pen (E3).
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_pocketdesk_android_bridge_RustCore_nativePenSupported(
    _env: JNIEnv<'_>,
    _class: JClass<'_>,
) -> jboolean {
    api::pen_supported() as jboolean
}

/// Send a mouse button press/release. `button` is the wire encoding:
/// 0=Left, 1=Middle, 2=Right, 3=Back, 4=Forward.
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_pocketdesk_android_bridge_RustCore_nativeSendMouseClick(
    mut env: JNIEnv<'_>,
    _class: JClass<'_>,
    button: jint,
    pressed: jboolean,
) -> jstring {
    let json = envelope_unit(RUNTIME.block_on(api::send_mouse_click(
        button.clamp(0, 255) as u8,
        pressed != 0,
    )));
    to_jstring(&mut env, json)
}

/// A wheel turn: whole notches and, when `fine` is set, the turn in 120ths
/// of a notch (`x120`, `y120`) beside them. Values saturate to the wire's
/// `i16`.
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_pocketdesk_android_bridge_RustCore_nativeSendScroll(
    mut env: JNIEnv<'_>,
    _class: JClass<'_>,
    dx: jint,
    dy: jint,
    x120: jint,
    y120: jint,
    fine: jboolean,
) -> jstring {
    use pocketdesk_core::streaming::wheel::clamp16;
    let fine = (fine != 0).then(|| (clamp16(x120), clamp16(y120)));
    let json = envelope_unit(RUNTIME.block_on(api::send_scroll(clamp16(dx), clamp16(dy), fine)));
    to_jstring(&mut env, json)
}

/// Restrict capture to a window (R3#7 crop + R4 B2 compositor-side capture);
/// zero width/height clears it. `address` is the Hyprland window address as
/// reported by `get_windows` — empty when unknown, which leaves the server
/// cropping by rect instead.
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_pocketdesk_android_bridge_RustCore_nativeSendWindowCrop(
    mut env: JNIEnv<'_>,
    _class: JClass<'_>,
    x: jint,
    y: jint,
    width: jint,
    height: jint,
    address: JString<'_>,
) -> jstring {
    let nonneg = |v: jint| v.max(0) as u32;
    let address = jstring_to_string(&mut env, &address);
    let json = envelope_unit(RUNTIME.block_on(api::send_window_crop(
        nonneg(x),
        nonneg(y),
        nonneg(width),
        nonneg(height),
        &address,
    )));
    to_jstring(&mut env, json)
}

/// Whether the computer at `address` said, when last heard, that this phone
/// is not paired with it (BB1).
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_pocketdesk_android_bridge_RustCore_nativeUnpairedBy(
    mut env: JNIEnv<'_>,
    _class: JClass<'_>,
    address: JString<'_>,
) -> jboolean {
    let Ok(address) = env.get_string(&address).map(String::from) else {
        return 0;
    };
    unpaired::by(&address) as jboolean
}

/// The phone's default network changed (2b review): tell the live iroh
/// dialing endpoints, which Android gives no such event.
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_pocketdesk_android_bridge_RustCore_nativeNetworkChanged(
    _env: JNIEnv<'_>,
    _class: JClass<'_>,
) {
    RUNTIME.spawn(pocketdesk_core::streaming::network_changed());
    // The wake helper's own endpoint, if it listens.
    RUNTIME.spawn(wake_helper::network_changed());
    // A new network may reach a computer the old one could not (BB5).
    api::INTERNET_PAUSE.clear();
}

/// The person asked for the computer at `address` (Home's Connect): its
/// internet road is tried now, whatever failed before (BB5 review).
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_pocketdesk_android_bridge_RustCore_nativeRetryInternetNow(
    mut env: JNIEnv<'_>,
    _class: JClass<'_>,
    address: JString<'_>,
) {
    let Ok(address) = env.get_string(&address).map(String::from) else {
        return;
    };
    api::INTERNET_PAUSE.succeeded(&address);
}

/// Toggle server-enforced view-only mode (R4 D1): while enabled the server
/// drops all injected input from this session; video keeps flowing.
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_pocketdesk_android_bridge_RustCore_nativeSetViewOnly(
    mut env: JNIEnv<'_>,
    _class: JClass<'_>,
    enabled: jboolean,
) -> jstring {
    let json = envelope_unit(RUNTIME.block_on(api::send_view_only(enabled != 0)));
    to_jstring(&mut env, json)
}

/// The phone's Settings "Files over the internet" (2d): whether a transfer
/// with a computer linked by the internet road rides that link.
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_pocketdesk_android_bridge_RustCore_nativeSetInternetFiles(
    _env: JNIEnv<'_>,
    _class: JClass<'_>,
    enabled: jboolean,
) {
    link::INTERNET_FILES.store(enabled != 0, std::sync::atomic::Ordering::Relaxed);
}

/// Toggle the R4 A3 full-quality override: opt out of the server's
/// relayed-path bitrate clamp (one-tap "give me everything" on WAN).
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_pocketdesk_android_bridge_RustCore_nativeSetFullQuality(
    mut env: JNIEnv<'_>,
    _class: JClass<'_>,
    enabled: jboolean,
) -> jstring {
    let json = envelope_unit(RUNTIME.block_on(api::send_full_quality(enabled != 0)));
    to_jstring(&mut env, json)
}

/// R4 E5: select a named link-profile preset (0 Auto, 1 Quality,
/// 2 Balanced, 3 Economy) the server folds into the live encoder bitrate.
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_pocketdesk_android_bridge_RustCore_nativeSendQualityPreset(
    mut env: JNIEnv<'_>,
    _class: JClass<'_>,
    preset: jint,
) -> jstring {
    let json = envelope_unit(RUNTIME.block_on(api::send_quality_preset(preset as u8)));
    to_jstring(&mut env, json)
}

/// Hand the bridge one duration the app measured, in microseconds: kind 0 is
/// decode (buffer fed → frame drained), kind 1 is render (gap between frames
/// reaching the panel). The streaming poller reports what has accumulated to the
/// desktop once a second, which is where a session's percentile tails are built.
/// Fire-and-forget from a decoder thread: no runtime, no envelope, no error.
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_pocketdesk_android_bridge_RustCore_nativeRecordSample(
    _env: JNIEnv<'_>,
    _class: JClass<'_>,
    kind: jint,
    micros: jlong,
) {
    if micros >= 0 {
        api::record_sample(kind as u8, micros as u64);
    }
}

/// Open the R4 E2 phone→desktop mic (start frame; the server creates its
/// "Pocketdesk Mic" PipeWire source). Opus encoding happens in Kotlin.
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_pocketdesk_android_bridge_RustCore_nativeStartMic(
    mut env: JNIEnv<'_>,
    _class: JClass<'_>,
) -> jstring {
    let json = envelope_unit(RUNTIME.block_on(api::start_mic()));
    to_jstring(&mut env, json)
}

/// Push one encoded Opus frame (20 ms, 48 kHz mono) to the desktop mic relay.
///
/// # Safety
/// `opus` must be a valid `jbyteArray` reference from the JNI caller.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn Java_dev_pocketdesk_android_bridge_RustCore_nativeSendMicOpus(
    mut env: JNIEnv<'_>,
    _class: JClass<'_>,
    opus: jbyteArray,
) -> jstring {
    let json = match env.convert_byte_array(unsafe { jni::objects::JByteArray::from_raw(opus) }) {
        Ok(bytes) => envelope_unit(RUNTIME.block_on(api::send_mic_opus(bytes))),
        Err(e) => format!(r#"{{"error":"JNI byte array: {e}"}}"#),
    };
    to_jstring(&mut env, json)
}

/// Close the phone→desktop mic (server removes its virtual source).
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_pocketdesk_android_bridge_RustCore_nativeStopMic(
    mut env: JNIEnv<'_>,
    _class: JClass<'_>,
) -> jstring {
    let json = envelope_unit(RUNTIME.block_on(api::stop_mic()));
    to_jstring(&mut env, json)
}

/// Send a keyboard event. `key_code` is an Android KeyCode; the bridge maps
/// it to evdev internally. `text` carries the char for UTF-8 input paths.
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_pocketdesk_android_bridge_RustCore_nativeSendKeyboardEvent(
    mut env: JNIEnv<'_>,
    _class: JClass<'_>,
    address: JString<'_>,
    port: jint,
    key_code: jint,
    text: JString<'_>,
) -> jstring {
    let address = jstring_to_string(&mut env, &address);
    let text = jstring_to_string(&mut env, &text);
    let json = envelope_unit(RUNTIME.block_on(api::send_keyboard_event(
        address,
        port as u16,
        key_code,
        text,
    )));
    to_jstring(&mut env, json)
}

/// Send a gamepad state update. `axes` is an IntArray of i16 axis values.
// JNI contracts require taking raw array handles; the JVM guarantees validity.
#[allow(clippy::not_unsafe_ptr_arg_deref)]
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_pocketdesk_android_bridge_RustCore_nativeSendGamepadEvent(
    mut env: JNIEnv<'_>,
    _class: JClass<'_>,
    axes: jni::sys::jintArray,
    buttons: jint,
) -> jstring {
    let axes = if axes.is_null() {
        Vec::new()
    } else {
        let axes_obj = JIntArray::from(unsafe { JObject::from_raw(axes) });
        match unsafe { env.get_array_elements(&axes_obj, ReleaseMode::CopyBack) } {
            Ok(iter) => iter.iter().map(|&v| v as i16).collect(),
            Err(_) => Vec::new(),
        }
    };
    let json =
        envelope_unit(RUNTIME.block_on(api::send_gamepad_event(axes, buttons.max(0) as u32)));
    to_jstring(&mut env, json)
}

/// Send a file from a file descriptor the caller gives up (F7), naming it by
/// `source` so a retry continues it (T6a), and, for a file of a folder send,
/// where it sits (`folder_id`, `folder`, `path_json` a JSON array of names;
/// T6b), and with its modified time (`last_modified`, ms since 1970, 0 for
/// none; K1), and, with `keep`, as a file of a folder this phone keeps on the
/// computer (the folder fields then name that folder): `{"ok": null}` or
/// `{"err": "..."}`.
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_pocketdesk_android_bridge_RustCore_nativeSendFileFd(
    mut env: JNIEnv<'_>,
    _class: JClass<'_>,
    address: JString<'_>,
    port: jint,
    fd: jint,
    name: JString<'_>,
    size: jlong,
    source: JString<'_>,
    folder_id: JString<'_>,
    folder: JString<'_>,
    path_json: JString<'_>,
    drive: JString<'_>,
    last_modified: jlong,
    keep: jboolean,
    was: JString<'_>,
) -> jstring {
    let address = jstring_to_string(&mut env, &address);
    let name = jstring_to_string(&mut env, &name);
    let source = jstring_to_string(&mut env, &source);
    // The computer's drive asked for it (D8): its share says so.
    let drive =
        Some(jstring_to_string(&mut env, &drive)).filter(|d| phone_file_requests::valid_drive(d));
    let folder_id = jstring_to_string(&mut env, &folder_id);
    let folder = jstring_to_string(&mut env, &folder);
    let path: Vec<String> =
        serde_json::from_str(&jstring_to_string(&mut env, &path_json)).unwrap_or_default();
    // A file of a folder send (T6b) when the send has an id; else a plain file.
    let folder = (!folder_id.is_empty()).then_some(api::FolderPart {
        folder_id,
        folder,
        path,
    });
    let size = u64::try_from(size).unwrap_or(0);
    let json = envelope_unit(RUNTIME.block_on(cancel::cancellable(api::send_file_fd(
        address,
        port as u16,
        fd,
        name,
        size,
        source,
        api::ShareTags {
            folder,
            drive,
            modified: u64::try_from(last_modified).ok().filter(|ms| *ms > 0),
            keep: keep != 0,
            // "any" for a folder that only goes one way. Whatever else it is
            // goes as it is, for the computer to refuse if it is no SHA-256.
            was: Some(jstring_to_string(&mut env, &was)).filter(|was| was != "any"),
        },
    ))));
    to_jstring(&mut env, json)
}

/// Stop the file transfer running now, if any (C1): its call returns
/// "cancelled on the phone".
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_pocketdesk_android_bridge_RustCore_nativeCancelTransfer(
    _env: JNIEnv<'_>,
    _class: JClass<'_>,
) {
    cancel::cancel_current();
}

/// The running file transfer as `[sent, total]` bytes.
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_pocketdesk_android_bridge_RustCore_nativeTransferProgress(
    env: JNIEnv<'_>,
    _class: JClass<'_>,
) -> jni::sys::jlongArray {
    let (sent, total) = api::transfer_progress();
    let values = [
        i64::try_from(sent).unwrap_or(i64::MAX),
        i64::try_from(total).unwrap_or(i64::MAX),
    ];
    match env.new_long_array(2) {
        Ok(array) => {
            if env.set_long_array_region(&array, 0, &values).is_err() {
                return std::ptr::null_mut();
            }
            array.into_raw()
        }
        Err(_) => std::ptr::null_mut(),
    }
}

/// Download a file from the desktop into `fd`, which the bridge takes over
/// (F7b): a browsed `value` path, or an offer id when `is_offer`. With a
/// `source`, a broken download keeps its part at `location` (the place `fd`
/// opens) for a retry to continue (T6a). `place` (a `BooleanSupplier`) puts
/// the whole file where it is kept, before the desktop hears it is saved.
/// `{"ok": bytes}` or `{"error": "..."}`.
#[unsafe(no_mangle)]
#[allow(clippy::too_many_arguments)]
pub extern "system" fn Java_dev_pocketdesk_android_bridge_RustCore_nativeFetchFile(
    mut env: JNIEnv<'_>,
    _class: JClass<'_>,
    address: JString<'_>,
    port: jint,
    is_offer: jni::sys::jboolean,
    value: JString<'_>,
    fd: jint,
    source: JString<'_>,
    name: JString<'_>,
    location: JString<'_>,
    place: JObject<'_>,
) -> jstring {
    let address = jstring_to_string(&mut env, &address);
    let value = jstring_to_string(&mut env, &value);
    let source = jstring_to_string(&mut env, &source);
    let name = jstring_to_string(&mut env, &name);
    let location = jstring_to_string(&mut env, &location);
    let target = if is_offer != 0 {
        download::FetchTarget::Offer(value)
    } else {
        download::FetchTarget::Path(value)
    };
    let resume = (pocketdesk_core::protocol::partials::valid_source(&source)
        && !location.is_empty())
    .then_some(download::Resume {
        source,
        name,
        location,
    });
    // The app's own call, on this thread; one that throws did not place it.
    let place = || {
        let placed = env.call_method(&place, "getAsBoolean", "()Z", &[]);
        if env.exception_check().unwrap_or(false) {
            let _ = env.exception_clear();
            return false;
        }
        placed.and_then(|v| v.z()).unwrap_or(false)
    };
    let json = envelope(
        RUNTIME.block_on(cancel::cancellable(download::fetch_file_fd(
            address,
            port as u16,
            target,
            fd,
            resume,
            place,
        ))),
    );
    to_jstring(&mut env, json)
}

/// Ask the desktop at `address:port` about a folder kept the same on both
/// sides (`fields`, a `keep_fetch`'s as JSON), its answer or file into `fd`,
/// continuing the part `source` kept at `location` when both are given.
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_pocketdesk_android_bridge_RustCore_nativeFetchKept(
    mut env: JNIEnv<'_>,
    _class: JClass<'_>,
    address: JString<'_>,
    port: jint,
    fields: JString<'_>,
    fd: jint,
    source: JString<'_>,
    location: JString<'_>,
) -> jstring {
    let address = jstring_to_string(&mut env, &address);
    let fields = jstring_to_string(&mut env, &fields);
    let source = jstring_to_string(&mut env, &source);
    let location = jstring_to_string(&mut env, &location);
    let fields = serde_json::from_str(&fields).unwrap_or_default();
    let resume = (pocketdesk_core::protocol::partials::valid_source(&source)
        && !location.is_empty())
    .then_some(download::Resume {
        source,
        name: "kept".to_string(),
        location,
    });
    let json = envelope(
        RUNTIME.block_on(cancel::cancellable(download::fetch_file_fd(
            address,
            port as u16,
            download::FetchTarget::Kept(fields),
            fd,
            resume,
            || true,
        ))),
    );
    to_jstring(&mut env, json)
}

/// Whether the computer at `address` can keep a folder the same on both
/// sides.
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_pocketdesk_android_bridge_RustCore_nativeKeepsBothWays(
    mut env: JNIEnv<'_>,
    _class: JClass<'_>,
    address: JString<'_>,
) -> jboolean {
    let address = jstring_to_string(&mut env, &address);
    crate::peer_names::keeps_both_ways(&address) as jboolean
}

/// Where the part of `address`'s file `source` an earlier download kept is
/// (T6a), or "" when there is none.
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_pocketdesk_android_bridge_RustCore_nativePartialLocation(
    mut env: JNIEnv<'_>,
    _class: JClass<'_>,
    address: JString<'_>,
    source: JString<'_>,
) -> jstring {
    let address = jstring_to_string(&mut env, &address);
    let source = jstring_to_string(&mut env, &source);
    let location = download::partial_location(&address, &source).unwrap_or_default();
    to_jstring(&mut env, location)
}

/// Forget unfinished downloads older than `max_age_hours`, and return where
/// their bytes are as a JSON array, for the app to delete (T6a).
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_pocketdesk_android_bridge_RustCore_nativeSweepPartials(
    mut env: JNIEnv<'_>,
    _class: JClass<'_>,
    max_age_hours: jint,
) -> jstring {
    let dropped = download::sweep_partials(u32::try_from(max_age_hours).unwrap_or(0));
    let json = serde_json::to_string(&dropped).unwrap_or_else(|_| "[]".to_string());
    to_jstring(&mut env, json)
}

/// Tell the desktop the phone will not fetch offer `id` (F7b).
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_pocketdesk_android_bridge_RustCore_nativeDeclineOffer(
    mut env: JNIEnv<'_>,
    _class: JClass<'_>,
    address: JString<'_>,
    port: jint,
    id: JString<'_>,
    reason: JString<'_>,
) -> jstring {
    let address = jstring_to_string(&mut env, &address);
    let id = jstring_to_string(&mut env, &id);
    let reason = jstring_to_string(&mut env, &reason);
    let json =
        envelope_unit(RUNTIME.block_on(download::decline_offer(address, port as u16, id, reason)));
    to_jstring(&mut env, json)
}

/// Ask the desktop for a whole folder from the remote browser:
/// `{"ok": null}` once it is queued, else `{"error": reason}`.
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_pocketdesk_android_bridge_RustCore_nativeFetchFolder(
    mut env: JNIEnv<'_>,
    _class: JClass<'_>,
    address: JString<'_>,
    port: jint,
    path: JString<'_>,
) -> jstring {
    let address = jstring_to_string(&mut env, &address);
    let path = jstring_to_string(&mut env, &path);
    let json = envelope_unit(RUNTIME.block_on(download::fetch_folder(address, port as u16, path)));
    to_jstring(&mut env, json)
}

/// Video bytes the live session has received so far, counted as frames
/// arrive (0 with no session): the watchdog's sign that a slow link lives.
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_pocketdesk_android_bridge_RustCore_nativeVideoBytes(
    _env: JNIEnv<'_>,
    _class: JClass<'_>,
) -> jni::sys::jlong {
    crate::video_bytes() as jni::sys::jlong
}

/// How long the live session's link has been quiet, in ms (BG6): the time
/// since the datagrams it received last rose (0 with no session). The
/// connection pings every second, so on a live link this stays near zero
/// whether or not a picture is coming.
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_pocketdesk_android_bridge_RustCore_nativeStreamQuietMs(
    _env: JNIEnv<'_>,
    _class: JClass<'_>,
) -> jni::sys::jlong {
    api::stream_quiet_ms() as jni::sys::jlong
}

/// Hand a web link to the computer to open in its browser (T8a):
/// `{"ok": null}`, or `{"error": reason}`.
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_pocketdesk_android_bridge_RustCore_nativeSendLink(
    mut env: JNIEnv<'_>,
    _class: JClass<'_>,
    address: JString<'_>,
    port: jint,
    url: JString<'_>,
) -> jstring {
    let address = jstring_to_string(&mut env, &address);
    let url = jstring_to_string(&mut env, &url);
    let json = envelope_unit(RUNTIME.block_on(links::send_link(address, port as u16, url)));
    to_jstring(&mut env, json)
}

/// Add a note to the computer's notes file (BF4): `{"ok": null}`, or
/// `{"error": reason}`.
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_pocketdesk_android_bridge_RustCore_nativeSendNote(
    mut env: JNIEnv<'_>,
    _class: JClass<'_>,
    address: JString<'_>,
    port: jint,
    text: JString<'_>,
) -> jstring {
    let address = jstring_to_string(&mut env, &address);
    let text = jstring_to_string(&mut env, &text);
    let json = envelope_unit(RUNTIME.block_on(notes::send_note(address, port as u16, text)));
    to_jstring(&mut env, json)
}

/// The computer's state (F2): `{"ok": "{\"cpu\", \"memory\", ...}"}`.
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_pocketdesk_android_bridge_RustCore_nativeSystemState(
    mut env: JNIEnv<'_>,
    _class: JClass<'_>,
    address: JString<'_>,
    port: jint,
) -> jstring {
    let address = jstring_to_string(&mut env, &address);
    let json = envelope(RUNTIME.block_on(deck::system_state(address, port as u16)));
    to_jstring(&mut env, json)
}

/// The presenter view: `wish` is the ask's body (`{"do", "slide"}`), and the
/// answer `{"ok": "{\"showing\", \"slide\", ...}"}`.
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_pocketdesk_android_bridge_RustCore_nativeSlides(
    mut env: JNIEnv<'_>,
    _class: JClass<'_>,
    address: JString<'_>,
    port: jint,
    wish: JString<'_>,
) -> jstring {
    let address = jstring_to_string(&mut env, &address);
    let wish = jstring_to_string(&mut env, &wish);
    let wish = serde_json::from_str(&wish)
        .ok()
        .and_then(|body| pocketdesk_core::protocol::slides::Wish::from_body(&body));
    let json = envelope(match wish {
        Some(wish) => RUNTIME.block_on(deck::slides(address, port as u16, wish)),
        None => Err("Not something to ask a slideshow".to_string()),
    });
    to_jstring(&mut env, json)
}

/// What the computer types here (M4): the oldest batch as
/// `{"ok": "{\"host\", \"port\", \"events\"}"}`, waiting up to `wait_ms`
/// for one; `{"ok": ""}` when none came.
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_pocketdesk_android_bridge_RustCore_nativeTypeTake(
    mut env: JNIEnv<'_>,
    _class: JClass<'_>,
    wait_ms: jint,
) -> jstring {
    let wait = std::time::Duration::from_millis(wait_ms.clamp(0, 5_000) as u64);
    let json = envelope(Ok(typing::take_json(wait)));
    to_jstring(&mut env, json)
}

/// The computer's keyboard and mouse on this phone as a screen (BK5): the
/// oldest batch as `{"ok": "{\"host\", \"port\", \"events\"}"}`, waiting
/// up to `wait_ms` for one; `{"ok": ""}` when none came. Taking keeps the
/// input coming and its pings answered.
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_pocketdesk_android_bridge_RustCore_nativeSharedInputTake(
    mut env: JNIEnv<'_>,
    _class: JClass<'_>,
    wait_ms: jint,
) -> jstring {
    let wait = std::time::Duration::from_millis(wait_ms.clamp(0, 1_000) as u64);
    let json = envelope(Ok(phone_screen::take_json(wait)));
    to_jstring(&mut env, json)
}

/// How many control links this process has opened (BK5): a new one is
/// when the phone says its screen again.
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_pocketdesk_android_bridge_RustCore_nativeControlLinkCount(
    _env: JNIEnv<'_>,
    _class: JClass<'_>,
) -> jlong {
    crate::session::CONTROL_LINKS.load(std::sync::atomic::Ordering::SeqCst) as jlong
}

/// The app refuses the computer's keyboard and mouse now (BK5): for two
/// seconds nothing is kept and no ping answered, so the computer brings
/// its mouse home.
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_pocketdesk_android_bridge_RustCore_nativeSharedInputRefuse(
    _env: JNIEnv<'_>,
    _class: JClass<'_>,
) {
    phone_screen::refuse();
}

/// Tell the computer at `address`:`port`, on the live link, what this phone
/// says of itself as a screen (BK5): `report` is the packet's body.
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_pocketdesk_android_bridge_RustCore_nativeSharedInputScreen(
    mut env: JNIEnv<'_>,
    _class: JClass<'_>,
    address: JString<'_>,
    port: jint,
    report: JString<'_>,
) -> jstring {
    let address = jstring_to_string(&mut env, &address);
    let report = jstring_to_string(&mut env, &report);
    let sent = phone_screen::screen_packet(&report).and_then(|packet| {
        // Bounded: a half-open link's writer could hold it for good (the
        // review's M3).
        RUNTIME.block_on(async {
            tokio::time::timeout(
                std::time::Duration::from_secs(2),
                crate::api::send_on_live(&address, port as u16, &packet),
            )
            .await
            .unwrap_or_else(|_| Err("the computer did not take it in time".to_string()))
        })
    });
    let json = envelope(sent.map(|()| String::new()));
    to_jstring(&mut env, json)
}

/// What the computer allows this phone (M2a): `{"ok": "{\"allowed\": {...}}"}`.
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_pocketdesk_android_bridge_RustCore_nativeAllowed(
    mut env: JNIEnv<'_>,
    _class: JClass<'_>,
    address: JString<'_>,
    port: jint,
) -> jstring {
    let address = jstring_to_string(&mut env, &address);
    let json = envelope(RUNTIME.block_on(deck::allowed(address, port as u16)));
    to_jstring(&mut env, json)
}

/// The devices paired with the computer (remote revoke): `{"ok":
/// "{\"devices\": [...]}"}`, or its refusal for a phone not the owner's.
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_pocketdesk_android_bridge_RustCore_nativeDevicesThere(
    mut env: JNIEnv<'_>,
    _class: JClass<'_>,
    address: JString<'_>,
    port: jint,
    request: JString<'_>,
) -> jstring {
    let address = jstring_to_string(&mut env, &address);
    let request = jstring_to_string(&mut env, &request);
    let json = envelope(RUNTIME.block_on(remote_devices::list(address, port as u16, request)));
    to_jstring(&mut env, json)
}

/// Remove `deviceId` from the computer (remote revoke): `{"ok":
/// "{\"removed\", \"reason\"}"}`.
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_pocketdesk_android_bridge_RustCore_nativeRemoveThere(
    mut env: JNIEnv<'_>,
    _class: JClass<'_>,
    address: JString<'_>,
    port: jint,
    device_id: JString<'_>,
    request: JString<'_>,
) -> jstring {
    let address = jstring_to_string(&mut env, &address);
    let device_id = jstring_to_string(&mut env, &device_id);
    let request = jstring_to_string(&mut env, &request);
    let json = envelope(RUNTIME.block_on(remote_devices::remove(
        address,
        port as u16,
        device_id,
        request,
    )));
    to_jstring(&mut env, json)
}

/// The computers this phone could be introduced to (ecosystem phase 4):
/// `{"ok": "{\"computers\": [...]}"}`, or the computer's refusal.
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_pocketdesk_android_bridge_RustCore_nativeIntroductions(
    mut env: JNIEnv<'_>,
    _class: JClass<'_>,
    address: JString<'_>,
    port: jint,
    request: JString<'_>,
) -> jstring {
    let address = jstring_to_string(&mut env, &address);
    let request = jstring_to_string(&mut env, &request);
    let json = envelope(RUNTIME.block_on(introductions::offers(address, port as u16, request)));
    to_jstring(&mut env, json)
}

/// Introduce this phone to the computer `deviceId` (ecosystem phase 4):
/// `{"ok": "{\"link\": \"pocketdesk://pair?...\"}"}`, or the refusal.
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_pocketdesk_android_bridge_RustCore_nativeIntroduce(
    mut env: JNIEnv<'_>,
    _class: JClass<'_>,
    address: JString<'_>,
    port: jint,
    device_id: JString<'_>,
    request: JString<'_>,
) -> jstring {
    let address = jstring_to_string(&mut env, &address);
    let device_id = jstring_to_string(&mut env, &device_id);
    let request = jstring_to_string(&mut env, &request);
    let json = envelope(RUNTIME.block_on(introductions::introduce(
        address,
        port as u16,
        device_id,
        request,
    )));
    to_jstring(&mut env, json)
}

/// The computer's deck (F1): `{"ok": "{\"buttons\": [...]}"}`.
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_pocketdesk_android_bridge_RustCore_nativeListDeck(
    mut env: JNIEnv<'_>,
    _class: JClass<'_>,
    address: JString<'_>,
    port: jint,
) -> jstring {
    let address = jstring_to_string(&mut env, &address);
    let json = envelope(RUNTIME.block_on(deck::list_deck(address, port as u16)));
    to_jstring(&mut env, json)
}

/// Press the deck's button at `index`, listed as `label` (F1):
/// `{"ok": "{\"index\", \"ok\", \"reason\"}"}`.
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_pocketdesk_android_bridge_RustCore_nativePressDeck(
    mut env: JNIEnv<'_>,
    _class: JClass<'_>,
    address: JString<'_>,
    port: jint,
    index: jint,
    label: JString<'_>,
) -> jstring {
    let address = jstring_to_string(&mut env, &address);
    let label = jstring_to_string(&mut env, &label);
    let json = envelope(RUNTIME.block_on(deck::press_deck(
        address,
        port as u16,
        index.max(0) as u32,
        label,
    )));
    to_jstring(&mut env, json)
}

/// The computer's named tasks (ecosystem 1c): `{"ok": "{\"tasks\": [...]}"}`.
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_pocketdesk_android_bridge_RustCore_nativeListTasks(
    mut env: JNIEnv<'_>,
    _class: JClass<'_>,
    address: JString<'_>,
    port: jint,
) -> jstring {
    let address = jstring_to_string(&mut env, &address);
    let json = envelope(RUNTIME.block_on(tasks::list_tasks(address, port as u16)));
    to_jstring(&mut env, json)
}

/// Start the computer's task `name` as run `id` (ecosystem 1c).
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_pocketdesk_android_bridge_RustCore_nativeRunTask(
    mut env: JNIEnv<'_>,
    _class: JClass<'_>,
    address: JString<'_>,
    port: jint,
    name: JString<'_>,
    id: JString<'_>,
) -> jstring {
    let address = jstring_to_string(&mut env, &address);
    let name = jstring_to_string(&mut env, &name);
    let id = jstring_to_string(&mut env, &id);
    let json = envelope_unit(RUNTIME.block_on(tasks::run_task(address, port as u16, name, id)));
    to_jstring(&mut env, json)
}

/// Run `id`'s latest result as JSON, or empty while none came (ecosystem 1c).
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_pocketdesk_android_bridge_RustCore_nativeTaskResult(
    mut env: JNIEnv<'_>,
    _class: JClass<'_>,
    id: JString<'_>,
) -> jstring {
    let id = jstring_to_string(&mut env, &id);
    let json = tasks::result_json(&id);
    to_jstring(&mut env, json)
}

/// The computer's clipboard text as it last arrived (T10b), taken:
/// `{"ok": "{host, port, content}"}`, or `{"ok": ""}` when nothing came.
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_pocketdesk_android_bridge_RustCore_nativeTakeClipboardPush(
    mut env: JNIEnv<'_>,
    _class: JClass<'_>,
) -> jstring {
    let json = envelope(Ok(clipboard_push::take_json()));
    to_jstring(&mut env, json)
}

/// The computer's answers to this phone's notifications since the last call
/// (T10c), as a JSON array of `{host, port, key, action | message}`:
/// `{"ok": "[...]"}`.
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_pocketdesk_android_bridge_RustCore_nativeTakeNotificationAnswers(
    mut env: JNIEnv<'_>,
    _class: JClass<'_>,
) -> jstring {
    let json = envelope(Ok(notification_answers::take_json()));
    to_jstring(&mut env, json)
}

/// The computer's requests to browse this phone's shared folders since the
/// last call (T10g): `{"ok": "[{host, port, fetch, root, path}]"}`.
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_pocketdesk_android_bridge_RustCore_nativeTakePhoneFileRequests(
    mut env: JNIEnv<'_>,
    _class: JClass<'_>,
) -> jstring {
    let json = envelope(Ok(phone_file_requests::take_json()));
    to_jstring(&mut env, json)
}

/// The computer's requests for this phone's recent photos since the last
/// call (C7): `{"ok": "[{host, port, fetch, id?}]"}`.
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_pocketdesk_android_bridge_RustCore_nativeTakePhotoRequests(
    mut env: JNIEnv<'_>,
    _class: JClass<'_>,
) -> jstring {
    let json = envelope(Ok(photo_requests::take_json()));
    to_jstring(&mut env, json)
}

/// The computer's asks for this phone's location since the last call
/// (GeoClue): `{"ok": "[{host, port, precision}]"}`.
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_pocketdesk_android_bridge_RustCore_nativeTakeLocationRequests(
    mut env: JNIEnv<'_>,
    _class: JClass<'_>,
) -> jstring {
    let json = envelope(Ok(location_requests::take_json()));
    to_jstring(&mut env, json)
}

/// The computer's newest mute for this phone since the last call (D2):
/// `{"ok": "{host, port, minutes}"}`, or `{"ok": "null"}`.
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_pocketdesk_android_bridge_RustCore_nativeTakeQuiet(
    mut env: JNIEnv<'_>,
    _class: JClass<'_>,
) -> jstring {
    let json = envelope(Ok(quiet_requests::take_json()));
    to_jstring(&mut env, json)
}

/// The computer's music as it last pushed it (N5), taken: `{"ok": ""}`
/// when none came since.
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_pocketdesk_android_bridge_RustCore_nativeTakeComputerMedia(
    mut env: JNIEnv<'_>,
    _class: JClass<'_>,
) -> jstring {
    let json = envelope(Ok(computer_media::take_json()));
    to_jstring(&mut env, json)
}

/// Each computer's last word on whether it is in use (N7), as
/// `{"ok": "{\"host:port\": {inUse, ageMs}}"}`.
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_pocketdesk_android_bridge_RustCore_nativeInUseAnswers(
    mut env: JNIEnv<'_>,
    _class: JClass<'_>,
) -> jstring {
    let json = envelope(Ok(in_use::json()));
    to_jstring(&mut env, json)
}

/// Presses for the phone's player from the computer since the last call
/// (T8d), as a JSON array of commands: `{"ok": "[...]"}`.
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_pocketdesk_android_bridge_RustCore_nativeTakeMediaPresses(
    mut env: JNIEnv<'_>,
    _class: JClass<'_>,
) -> jstring {
    let json = envelope(Ok(media_presses::take_json()));
    to_jstring(&mut env, json)
}

/// The screenshots and locks the computer asked of this phone (O2), with
/// their computer, as a JSON array; taken.
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_pocketdesk_android_bridge_RustCore_nativeTakePhoneActions(
    mut env: JNIEnv<'_>,
    _class: JClass<'_>,
) -> jstring {
    let json = envelope(Ok(phone_actions::take_json()));
    to_jstring(&mut env, json)
}

/// The numbers the computer asked this phone to dial (L4), with their
/// computer, as a JSON array; taken.
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_pocketdesk_android_bridge_RustCore_nativeTakeDials(
    mut env: JNIEnv<'_>,
    _class: JClass<'_>,
) -> jstring {
    let json = envelope(Ok(dials::take_json()));
    to_jstring(&mut env, json)
}

/// The questions the computer put to this phone (BF3), each with its
/// computer, as a JSON array; taken.
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_pocketdesk_android_bridge_RustCore_nativeTakeAsks(
    mut env: JNIEnv<'_>,
    _class: JClass<'_>,
) -> jstring {
    let json = envelope(Ok(asks::take_json()));
    to_jstring(&mut env, json)
}

/// The commands the computer sent this phone's automation apps (L6), with
/// their computer, as a JSON array; taken.
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_pocketdesk_android_bridge_RustCore_nativeTakeCommands(
    mut env: JNIEnv<'_>,
    _class: JClass<'_>,
) -> jstring {
    let json = envelope(Ok(commands::take_json()));
    to_jstring(&mut env, json)
}

/// Links the computer handed over since the last call, as a JSON array of
/// strings: `{"ok": "[...]"}`.
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_pocketdesk_android_bridge_RustCore_nativeTakeLinks(
    mut env: JNIEnv<'_>,
    _class: JClass<'_>,
) -> jstring {
    let json = envelope(Ok(links::take_links_json()));
    to_jstring(&mut env, json)
}

/// Files the desktop offered since the last call: `{"ok": "[{id,name,size}]"}`.
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_pocketdesk_android_bridge_RustCore_nativeTakeFileOffers(
    mut env: JNIEnv<'_>,
    _class: JClass<'_>,
) -> jstring {
    let json = envelope(Ok(download::take_file_offers()));
    to_jstring(&mut env, json)
}

/// A folder on the desktop (F7b): `{"ok": {path, parent, files, error?}}`.
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_pocketdesk_android_bridge_RustCore_nativeListRemoteFiles(
    mut env: JNIEnv<'_>,
    _class: JClass<'_>,
    address: JString<'_>,
    port: jint,
    remote_path: JString<'_>,
    recent: jboolean,
) -> jstring {
    let address = jstring_to_string(&mut env, &address);
    let remote_path = jstring_to_string(&mut env, &remote_path);
    let json = envelope(RUNTIME.block_on(api::list_remote_files(
        address,
        port as u16,
        remote_path,
        recent != 0,
    )));
    to_jstring(&mut env, json)
}

/// A screen of this phone's shape on the computer (T10j): `add` or `remove`.
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_pocketdesk_android_bridge_RustCore_nativeVirtualScreen(
    mut env: JNIEnv<'_>,
    _class: JClass<'_>,
    address: JString<'_>,
    port: jint,
    action: JString<'_>,
    width: jint,
    height: jint,
) -> jstring {
    let address = jstring_to_string(&mut env, &address);
    let action = jstring_to_string(&mut env, &action);
    let json = envelope(RUNTIME.block_on(api::virtual_screen(
        address,
        port as u16,
        action,
        width.max(0) as u32,
        height.max(0) as u32,
    )));
    to_jstring(&mut env, json)
}

/// Enumerate remote monitors: `{"ok": [MonitorInfoDto, ...]}`.
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_pocketdesk_android_bridge_RustCore_nativeGetMonitors(
    mut env: JNIEnv<'_>,
    _class: JClass<'_>,
    address: JString<'_>,
    port: jint,
) -> jstring {
    let address = jstring_to_string(&mut env, &address);
    let json = envelope(RUNTIME.block_on(api::get_monitors(address, port as u16)));
    to_jstring(&mut env, json)
}

/// Desktop battery state JSON (`{currentCharge, isCharging}` / `{noBattery}`).
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_pocketdesk_android_bridge_RustCore_nativeGetBattery(
    mut env: JNIEnv<'_>,
    _class: JClass<'_>,
    address: JString<'_>,
    port: jint,
) -> jstring {
    let address = jstring_to_string(&mut env, &address);
    let json = envelope(RUNTIME.block_on(api::get_battery(address, port as u16)));
    to_jstring(&mut env, json)
}

/// Desktop privacy mode (Tier-3 #15): `action` is "grab" | "release" |
/// "status"; `lock` additionally engages the desktop screen locker.
/// Returns the plugin reply as `{"ok": {json}}`.
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_pocketdesk_android_bridge_RustCore_nativeDesktopPrivacy(
    mut env: JNIEnv<'_>,
    _class: JClass<'_>,
    address: JString<'_>,
    port: jint,
    action: JString<'_>,
    lock: jboolean,
) -> jstring {
    let address = jstring_to_string(&mut env, &address);
    let action = jstring_to_string(&mut env, &action);
    let json = envelope(RUNTIME.block_on(api::desktop_privacy(
        address,
        port as u16,
        action,
        lock != 0,
    )));
    to_jstring(&mut env, json)
}

/// Desktop audio control (Tier-3 #16): `body_json` is the
/// `kdeconnect.pocketdesk.audio` request body; returns the plugin reply.
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_pocketdesk_android_bridge_RustCore_nativeAudioControl(
    mut env: JNIEnv<'_>,
    _class: JClass<'_>,
    address: JString<'_>,
    port: jint,
    body_json: JString<'_>,
) -> jstring {
    let address = jstring_to_string(&mut env, &address);
    let body_json = jstring_to_string(&mut env, &body_json);
    let json = envelope(RUNTIME.block_on(api::audio_control(address, port as u16, body_json)));
    to_jstring(&mut env, json)
}

/// Consume the find-my-device siren latch — `{"ok":true}` once per desktop
/// `kdeconnect.findmydevice` push (R3 Tier-2 #11).
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_pocketdesk_android_bridge_RustCore_nativeCheckSiren(
    mut env: JNIEnv<'_>,
    _class: JClass<'_>,
) -> jstring {
    let json = envelope(Ok(api::check_siren()));
    to_jstring(&mut env, json)
}

/// Make the remote desktop ring (find-my-device siren, phone → desktop).
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_pocketdesk_android_bridge_RustCore_nativeSendFindMyDevice(
    mut env: JNIEnv<'_>,
    _class: JClass<'_>,
    address: JString<'_>,
    port: jint,
) -> jstring {
    let address = jstring_to_string(&mut env, &address);
    let json = envelope_unit(RUNTIME.block_on(api::send_findmydevice(address, port as u16)));
    to_jstring(&mut env, json)
}

/// Ask the desktop to show a pairing PIN — `{"ok":"pinSent"|"pinReady"}`.
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_pocketdesk_android_bridge_RustCore_nativeRequestPairPin(
    mut env: JNIEnv<'_>,
    _class: JClass<'_>,
    address: JString<'_>,
    port: jint,
) -> jstring {
    let address = jstring_to_string(&mut env, &address);
    let json = envelope(RUNTIME.block_on(api::request_pair_pin(address, port as u16)));
    to_jstring(&mut env, json)
}

/// The Connection Doctor's identity check (T1): `{"ok":"matches"|"changed"|
/// "not_pinned"|"not_pocketdesk"|"failed"}`.
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_pocketdesk_android_bridge_RustCore_nativeCheckIdentity(
    mut env: JNIEnv<'_>,
    _class: JClass<'_>,
    address: JString<'_>,
    port: jint,
) -> jstring {
    let address = jstring_to_string(&mut env, &address);
    let json = envelope(RUNTIME.block_on(api::check_identity(address, port as u16)));
    to_jstring(&mut env, json)
}

/// O3: the identity check of whoever answers at `address`, judged against
/// the pin held for `pinned`: the same answers as `nativeCheckIdentity`.
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_pocketdesk_android_bridge_RustCore_nativeCheckIdentityAs(
    mut env: JNIEnv<'_>,
    _class: JClass<'_>,
    address: JString<'_>,
    port: jint,
    pinned: JString<'_>,
) -> jstring {
    let address = jstring_to_string(&mut env, &address);
    let pinned = jstring_to_string(&mut env, &pinned);
    let json = envelope(RUNTIME.block_on(api::check_identity_as(address, port as u16, pinned)));
    to_jstring(&mut env, json)
}

/// O3: pin for `to` what is pinned for `from`; `{"ok":true|false}`.
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_pocketdesk_android_bridge_RustCore_nativeCopyPeerCertificate(
    mut env: JNIEnv<'_>,
    _class: JClass<'_>,
    from: JString<'_>,
    to: JString<'_>,
) -> jstring {
    let from = jstring_to_string(&mut env, &from);
    let to = jstring_to_string(&mut env, &to);
    let json = envelope(api::copy_peer_certificate(from, to));
    to_jstring(&mut env, json)
}

/// Submit a pairing PIN; `{"ok":"<deviceId>"}` when the desktop paired us,
/// `{"ok":null}` for a wrong/expired PIN.
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_pocketdesk_android_bridge_RustCore_nativePairWithPin(
    mut env: JNIEnv<'_>,
    _class: JClass<'_>,
    address: JString<'_>,
    port: jint,
    pin: JString<'_>,
) -> jstring {
    let address = jstring_to_string(&mut env, &address);
    let pin = jstring_to_string(&mut env, &pin);
    let json = envelope(RUNTIME.block_on(api::pair_with_pin(address, port as u16, pin)));
    to_jstring(&mut env, json)
}

/// Wait for a pushed pairing decision: `{"ok":"<deviceId>"}` when paired,
/// `{"ok":null}` while still waiting.
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_pocketdesk_android_bridge_RustCore_nativeCheckPairResult(
    mut env: JNIEnv<'_>,
    _class: JClass<'_>,
    wait_secs: jlong,
) -> jstring {
    let json = envelope(Ok(RUNTIME
        .block_on(api::check_pair_result(wait_secs as u64))
        .map(|id| id.to_string())));
    to_jstring(&mut env, json)
}

/// Drain queued desktop notifications as a JSON array
/// (`[{"id","app","title","text","source"}, …]`).
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_pocketdesk_android_bridge_RustCore_nativeTakePendingNotifications(
    mut env: JNIEnv<'_>,
    _class: JClass<'_>,
) -> jstring {
    let json = envelope(Ok(api::take_pending_notifications()));
    to_jstring(&mut env, json)
}

/// Drain queued alerts from `pocketdesk done` (BF1) as a JSON array.
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_pocketdesk_android_bridge_RustCore_nativeTakePendingAlerts(
    mut env: JNIEnv<'_>,
    _class: JClass<'_>,
) -> jstring {
    let json = envelope(Ok(api::take_pending_alerts()));
    to_jstring(&mut env, json)
}

/// The computer the live control connection is to, as JSON, or "".
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_pocketdesk_android_bridge_RustCore_nativeControlPeer(
    mut env: JNIEnv<'_>,
    _class: JClass<'_>,
) -> jstring {
    let json = RUNTIME.block_on(api::control_peer()).unwrap_or_default();
    to_jstring(&mut env, json)
}

/// The name the computer at `address` gave itself when last connected (U3),
/// or "" when it has not said.
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_pocketdesk_android_bridge_RustCore_nativePeerName(
    mut env: JNIEnv<'_>,
    _class: JClass<'_>,
    address: JString<'_>,
) -> jstring {
    let address = jstring_to_string(&mut env, &address);
    to_jstring(&mut env, peer_names::name(&address).unwrap_or_default())
}

/// What the computer at `address` said of its Pocketdesk release at its
/// latest identity on this run (item 4): `{"version":"0.8.1"}`, or
/// `{"version":null}` when it said none (the app then clears its own), or
/// "" when no identity was heard.
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_pocketdesk_android_bridge_RustCore_nativePeerVersion(
    mut env: JNIEnv<'_>,
    _class: JClass<'_>,
    address: JString<'_>,
) -> jstring {
    let address = jstring_to_string(&mut env, &address);
    let said = peer_names::version(&address)
        .map(|version| serde_json::json!({ "version": version }).to_string())
        .unwrap_or_default();
    to_jstring(&mut env, said)
}

/// The replies the desktop asked this phone to text (N5b), as JSON.
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_pocketdesk_android_bridge_RustCore_nativeTakeSmsRequests(
    mut env: JNIEnv<'_>,
    _class: JClass<'_>,
) -> jstring {
    let json = envelope(Ok(api::take_sms_requests()));
    to_jstring(&mut env, json)
}

/// Send the phone's texts or a reply's result to the desktop (N5b).
/// Send a packet the phone may send of itself, only over the control link
/// already up to that computer (never a connection of its own).
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_pocketdesk_android_bridge_RustCore_nativeSendPhonePacketOnLink(
    mut env: JNIEnv<'_>,
    _class: JClass<'_>,
    address: JString<'_>,
    port: jint,
    packet_type: JString<'_>,
    body: JString<'_>,
) -> jstring {
    let address = jstring_to_string(&mut env, &address);
    let packet_type = jstring_to_string(&mut env, &packet_type);
    let body = jstring_to_string(&mut env, &body);
    let json = envelope_unit(RUNTIME.block_on(api::send_phone_packet_on_link(
        address,
        port as u16,
        packet_type,
        body,
    )));
    to_jstring(&mut env, json)
}

/// Open a link to another computer the owner picked (L8 part 2), on the
/// home road: copies go on it, and its answers and clears come back.
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_pocketdesk_android_bridge_RustCore_nativeConnectExtra(
    mut env: JNIEnv<'_>,
    _class: JClass<'_>,
    address: JString<'_>,
    port: jint,
) -> jstring {
    let address = jstring_to_string(&mut env, &address);
    let json = envelope_unit(RUNTIME.block_on(extra_links::connect(address, port as u16)));
    to_jstring(&mut env, json)
}

/// Send a notification, its cancel or how an answer went on the link to
/// another computer (L8 part 2); an error when none is up.
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_pocketdesk_android_bridge_RustCore_nativeSendOnExtra(
    mut env: JNIEnv<'_>,
    _class: JClass<'_>,
    address: JString<'_>,
    port: jint,
    packet_type: JString<'_>,
    body: JString<'_>,
) -> jstring {
    let address = jstring_to_string(&mut env, &address);
    let packet_type = jstring_to_string(&mut env, &packet_type);
    let body = jstring_to_string(&mut env, &body);
    let json = envelope_unit(RUNTIME.block_on(extra_links::send(
        &address,
        port as u16,
        &packet_type,
        &body,
    )));
    to_jstring(&mut env, json)
}

/// Close the links to other computers not in `keep` (a JSON array of
/// `{host, port}`), and say which are up, as the same kind of array.
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_pocketdesk_android_bridge_RustCore_nativeKeepExtra(
    mut env: JNIEnv<'_>,
    _class: JClass<'_>,
    keep: JString<'_>,
) -> jstring {
    let keep = jstring_to_string(&mut env, &keep);
    let keep: Vec<(String, u16)> = serde_json::from_str::<Vec<serde_json::Value>>(&keep)
        .unwrap_or_default()
        .iter()
        .filter_map(|v| {
            Some((
                v.get("host")?.as_str()?.to_string(),
                u16::try_from(v.get("port")?.as_u64()?).ok()?,
            ))
        })
        .collect();
    let json = RUNTIME.block_on(async {
        extra_links::keep_only(&keep).await;
        extra_links::live_json().await
    });
    to_jstring(&mut env, envelope(Ok(json)))
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_pocketdesk_android_bridge_RustCore_nativeSendPhonePacket(
    mut env: JNIEnv<'_>,
    _class: JClass<'_>,
    address: JString<'_>,
    port: jint,
    packet_type: JString<'_>,
    body: JString<'_>,
) -> jstring {
    let address = jstring_to_string(&mut env, &address);
    let packet_type = jstring_to_string(&mut env, &packet_type);
    let body = jstring_to_string(&mut env, &body);
    let json = envelope_unit(RUNTIME.block_on(api::send_phone_packet(
        address,
        port as u16,
        packet_type,
        body,
    )));
    to_jstring(&mut env, json)
}

/// Reply to a desktop notification from the phone (Tier-2 #11c).
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_pocketdesk_android_bridge_RustCore_nativeSendNotificationReply(
    mut env: JNIEnv<'_>,
    _class: JClass<'_>,
    address: JString<'_>,
    port: jint,
    id: JString<'_>,
    text: JString<'_>,
) -> jstring {
    let address = jstring_to_string(&mut env, &address);
    let id = jstring_to_string(&mut env, &id);
    let text = jstring_to_string(&mut env, &text);
    let json = envelope_unit(RUNTIME.block_on(api::send_notification_reply(
        address,
        port as u16,
        id,
        text,
    )));
    to_jstring(&mut env, json)
}

/// Hyprland window list (R3#7 picker):
/// `{"ok": [[WindowInfoDto, ...], activeAddress, screenBoxOrNull]}` where
/// `screenBoxOrNull` is the monitor layout `[x, y, w, h]` in desktop coords.
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_pocketdesk_android_bridge_RustCore_nativeGetWindows(
    mut env: JNIEnv<'_>,
    _class: JClass<'_>,
    address: JString<'_>,
    port: jint,
) -> jstring {
    let address = jstring_to_string(&mut env, &address);
    let json = envelope(RUNTIME.block_on(api::get_windows(address, port as u16)));
    to_jstring(&mut env, json)
}

/// Ask for a power action: `{"ok": {action, ok, error?}}`, or `{"ok":
/// {"silent": true}}` when the computer said nothing.
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_pocketdesk_android_bridge_RustCore_nativeSendPowerCommand(
    mut env: JNIEnv<'_>,
    _class: JClass<'_>,
    address: JString<'_>,
    port: jint,
    action: JString<'_>,
) -> jstring {
    let address = jstring_to_string(&mut env, &address);
    let action = jstring_to_string(&mut env, &action);
    let json = envelope(RUNTIME.block_on(api::send_power_command(address, port as u16, action)));
    to_jstring(&mut env, json)
}

/// "Power off later": see the plan (`action` empty), "cancel" it, or plan
/// `action` in `in_secs`: `{"ok": {ok, error?, plan}}`, or `{"ok":
/// {"silent": true}}` from a computer that does not know of plans.
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_pocketdesk_android_bridge_RustCore_nativePowerLater(
    mut env: JNIEnv<'_>,
    _class: JClass<'_>,
    address: JString<'_>,
    port: jint,
    action: JString<'_>,
    in_secs: jint,
) -> jstring {
    let address = jstring_to_string(&mut env, &address);
    let action = jstring_to_string(&mut env, &action);
    let in_secs = u32::try_from(in_secs).unwrap_or(0);
    let json = envelope(RUNTIME.block_on(api::power_later(address, port as u16, action, in_secs)));
    to_jstring(&mut env, json)
}

/// The programs that use the most of the computer (`end` empty), or the end
/// of one: `{"ok": {ok, error?, off?, programs?, open?}}`, or `{"ok":
/// {"silent": true}}` from a computer that does not know of this.
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_pocketdesk_android_bridge_RustCore_nativePrograms(
    mut env: JNIEnv<'_>,
    _class: JClass<'_>,
    address: JString<'_>,
    port: jint,
    end: JString<'_>,
    force: jboolean,
) -> jstring {
    let address = jstring_to_string(&mut env, &address);
    let end = jstring_to_string(&mut env, &end);
    let json = envelope(RUNTIME.block_on(api::programs(address, port as u16, end, force != 0)));
    to_jstring(&mut env, json)
}

/// Look for `name` in the computer's home folder: `{"ok": {ok, error?, off?,
/// home?, files?, more?, part?}}`, or `{"ok": {"silent": true}}` from a
/// computer that does not know of this.
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_pocketdesk_android_bridge_RustCore_nativeFindFiles(
    mut env: JNIEnv<'_>,
    _class: JClass<'_>,
    address: JString<'_>,
    port: jint,
    name: JString<'_>,
) -> jstring {
    let address = jstring_to_string(&mut env, &address);
    let name = jstring_to_string(&mut env, &name);
    let json = envelope(RUNTIME.block_on(api::find_files(address, port as u16, name)));
    to_jstring(&mut env, json)
}

/// The programs of the computer's menu (`open` empty), or one of them opened:
/// `{"ok": {ok, error?, off?, programs?, opened?}}`, or `{"ok": {"silent":
/// true}}` from a computer that does not know of this.
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_pocketdesk_android_bridge_RustCore_nativeOpenProgram(
    mut env: JNIEnv<'_>,
    _class: JClass<'_>,
    address: JString<'_>,
    port: jint,
    open: JString<'_>,
) -> jstring {
    let address = jstring_to_string(&mut env, &address);
    let open = jstring_to_string(&mut env, &open);
    let json = envelope(RUNTIME.block_on(api::open_program(address, port as u16, open)));
    to_jstring(&mut env, json)
}

/// The windows open on the computer (`act` empty), or one of them shown,
/// minimized or asked to close: `{"ok": {ok, error?, off?, unsupported?,
/// windows?, can?, done?}}`, or `{"ok": {"silent": true}}` from a computer
/// that does not know of this.
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_pocketdesk_android_bridge_RustCore_nativeOpenWindows(
    mut env: JNIEnv<'_>,
    _class: JClass<'_>,
    address: JString<'_>,
    port: jint,
    act: JString<'_>,
    id: JString<'_>,
) -> jstring {
    let address = jstring_to_string(&mut env, &address);
    let act = jstring_to_string(&mut env, &act);
    let id = jstring_to_string(&mut env, &id);
    let json = envelope(RUNTIME.block_on(api::open_windows(address, port as u16, act, id)));
    to_jstring(&mut env, json)
}

/// The computer's clipboard history with `find` in it, one text of it whole
/// (`get`), or one on its clipboard again (`put`): `{"ok": {ok, error?, off?,
/// entries?, any?, text?, cut?, put?}}`, or `{"ok": {"silent": true}}` from a
/// computer that does not know of this.
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_pocketdesk_android_bridge_RustCore_nativeComputerCopies(
    mut env: JNIEnv<'_>,
    _class: JClass<'_>,
    address: JString<'_>,
    port: jint,
    find: JString<'_>,
    get: JString<'_>,
    put: JString<'_>,
) -> jstring {
    let address = jstring_to_string(&mut env, &address);
    let find = jstring_to_string(&mut env, &find);
    let get = jstring_to_string(&mut env, &get);
    let put = jstring_to_string(&mut env, &put);
    let asked = api::computer_copies(address, port as u16, find, get, put);
    let json = envelope(RUNTIME.block_on(asked));
    to_jstring(&mut env, json)
}

/// A scanned code or a `saved` text typed where the computer's cursor is, and the key `then`
/// pressed: `{"ok": {ok, error?, off?}}`, or `{"ok": {"silent": true}}` from
/// a computer that does not know of this.
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_pocketdesk_android_bridge_RustCore_nativeTypeText(
    mut env: JNIEnv<'_>,
    _class: JClass<'_>,
    address: JString<'_>,
    port: jint,
    text: JString<'_>,
    then: JString<'_>,
    saved: jboolean,
) -> jstring {
    let address = jstring_to_string(&mut env, &address);
    let text = jstring_to_string(&mut env, &text);
    let then = jstring_to_string(&mut env, &then);
    let typed = api::type_text(address, port as u16, text, then, saved != 0);
    let json = envelope(RUNTIME.block_on(typed));
    to_jstring(&mut env, json)
}

/// How bright the computer's screens are (`screen` empty), or a change of
/// one: `{"ok": {ok, error?, off?, screens?, percent?}}`, or `{"ok":
/// {"silent": true}}` from a computer that does not know of this.
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_pocketdesk_android_bridge_RustCore_nativeBrightness(
    mut env: JNIEnv<'_>,
    _class: JClass<'_>,
    address: JString<'_>,
    port: jint,
    screen: JString<'_>,
    percent: jint,
) -> jstring {
    let address = jstring_to_string(&mut env, &address);
    let screen = jstring_to_string(&mut env, &screen);
    let percent = percent.max(0) as u32;
    let json = envelope(RUNTIME.block_on(api::brightness(address, port as u16, screen, percent)));
    to_jstring(&mut env, json)
}

/// The computer's printers: `{"ok": {ok, error?, off?, printers?}}`, or
/// `{"ok": {"silent": true}}` from a computer that does not know of this.
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_pocketdesk_android_bridge_RustCore_nativePrinters(
    mut env: JNIEnv<'_>,
    _class: JClass<'_>,
    address: JString<'_>,
    port: jint,
) -> jstring {
    let address = jstring_to_string(&mut env, &address);
    let json = envelope(RUNTIME.block_on(print::printers(address, port as u16)));
    to_jstring(&mut env, json)
}

/// Print the PDF behind `fd`, which this takes over, as `job` (JSON) says;
/// `id` is what [`Java_dev_pocketdesk_android_bridge_RustCore_nativeCancelPrint`]
/// stops it by.
#[cfg(unix)]
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_pocketdesk_android_bridge_RustCore_nativePrint(
    mut env: JNIEnv<'_>,
    _class: JClass<'_>,
    address: JString<'_>,
    port: jint,
    fd: jint,
    id: JString<'_>,
    job: JString<'_>,
) -> jstring {
    use std::os::fd::FromRawFd;
    let address = jstring_to_string(&mut env, &address);
    let id = jstring_to_string(&mut env, &id);
    let job = serde_json::from_str(&jstring_to_string(&mut env, &job)).unwrap_or_default();
    let done = if fd < 0 {
        Err("no file descriptor".to_string())
    } else {
        // SAFETY: the caller gives up `fd` (ParcelFileDescriptor.detachFd),
        // so this File is its only owner and closes it.
        let file = unsafe { std::fs::File::from_raw_fd(fd) };
        RUNTIME.block_on(print::print(address, port as u16, file, id, job))
    };
    to_jstring(&mut env, envelope_unit(done))
}

/// Stop the print job called `id`, if it is still on its way.
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_pocketdesk_android_bridge_RustCore_nativeCancelPrint(
    mut env: JNIEnv<'_>,
    _class: JClass<'_>,
    id: JString<'_>,
) {
    print::cancel(&jstring_to_string(&mut env, &id));
}

/// Record the session, from the next picture that stands on its own.
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_pocketdesk_android_bridge_RustCore_nativeRecordStart(
    _env: JNIEnv<'_>,
    _class: JClass<'_>,
    sound: jboolean,
) {
    record::start(sound != 0);
    RUNTIME.spawn(record::ask_keyframes());
}

/// How the recording goes: `{on, wants, done, ms, bytes, error}`.
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_pocketdesk_android_bridge_RustCore_nativeRecordState(
    mut env: JNIEnv<'_>,
    _class: JClass<'_>,
) -> jstring {
    let json = serde_json::to_string(&record::state()).unwrap_or_default();
    to_jstring(&mut env, json)
}

/// The file the recording waits for, which this takes over.
#[cfg(unix)]
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_pocketdesk_android_bridge_RustCore_nativeRecordFile(
    _env: JNIEnv<'_>,
    _class: JClass<'_>,
    fd: jint,
) {
    use std::os::fd::FromRawFd;
    if fd >= 0 {
        // SAFETY: the caller gives up `fd` (ParcelFileDescriptor.detachFd),
        // so this File is its only owner and closes it.
        record::give(unsafe { std::fs::File::from_raw_fd(fd) });
    }
}

/// End the recording, its last file whole once this returns; its state.
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_pocketdesk_android_bridge_RustCore_nativeRecordStop(
    mut env: JNIEnv<'_>,
    _class: JClass<'_>,
) -> jstring {
    let json = serde_json::to_string(&record::stop()).unwrap_or_default();
    to_jstring(&mut env, json)
}

/// Open a terminal on the computer: its id.
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_pocketdesk_android_bridge_RustCore_nativeTerminalOpen(
    mut env: JNIEnv<'_>,
    _class: JClass<'_>,
    address: JString<'_>,
    port: jint,
    cols: jint,
    rows: jint,
) -> jstring {
    let address = jstring_to_string(&mut env, &address);
    let json = envelope(RUNTIME.block_on(terminal::open(
        address,
        port as u16,
        cols as u16,
        rows as u16,
    )));
    to_jstring(&mut env, json)
}

/// Type into a terminal, or paste.
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_pocketdesk_android_bridge_RustCore_nativeTerminalText(
    mut env: JNIEnv<'_>,
    _class: JClass<'_>,
    id: JString<'_>,
    text: JString<'_>,
    paste: jboolean,
) -> jstring {
    let id = jstring_to_string(&mut env, &id);
    let text = jstring_to_string(&mut env, &text);
    let json = envelope(RUNTIME.block_on(terminal::keys(id, text, paste != 0)));
    to_jstring(&mut env, json)
}

/// Press a key in a terminal, by its name; `modifiers` is 1 Ctrl, 2 Alt, 4 Shift.
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_pocketdesk_android_bridge_RustCore_nativeTerminalKey(
    mut env: JNIEnv<'_>,
    _class: JClass<'_>,
    id: JString<'_>,
    name: JString<'_>,
    modifiers: jint,
) -> jstring {
    let id = jstring_to_string(&mut env, &id);
    let name = jstring_to_string(&mut env, &name);
    let held = |bit: jint| modifiers & bit != 0;
    let json = envelope(RUNTIME.block_on(terminal::key(id, name, held(1), held(2), held(4))));
    to_jstring(&mut env, json)
}

/// The size of a terminal's screen on the phone changed.
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_pocketdesk_android_bridge_RustCore_nativeTerminalResize(
    mut env: JNIEnv<'_>,
    _class: JClass<'_>,
    id: JString<'_>,
    cols: jint,
    rows: jint,
) -> jstring {
    let id = jstring_to_string(&mut env, &id);
    let json = envelope(RUNTIME.block_on(terminal::resize(id, cols as u16, rows as u16)));
    to_jstring(&mut env, json)
}

/// Look further up, or down, what a terminal wrote.
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_pocketdesk_android_bridge_RustCore_nativeTerminalScroll(
    mut env: JNIEnv<'_>,
    _class: JClass<'_>,
    id: JString<'_>,
    lines: jint,
) {
    let id = jstring_to_string(&mut env, &id);
    terminal::scroll(&id, lines);
}

/// A terminal's screen as JSON; empty when still as at `version`.
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_pocketdesk_android_bridge_RustCore_nativeTerminalScreen(
    mut env: JNIEnv<'_>,
    _class: JClass<'_>,
    id: JString<'_>,
    version: jlong,
) -> jstring {
    let id = jstring_to_string(&mut env, &id);
    let json = terminal::screen_json(&id, version as u64);
    to_jstring(&mut env, json)
}

/// End a terminal.
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_pocketdesk_android_bridge_RustCore_nativeTerminalClose(
    mut env: JNIEnv<'_>,
    _class: JClass<'_>,
    id: JString<'_>,
) {
    let id = jstring_to_string(&mut env, &id);
    RUNTIME.block_on(terminal::close(id));
}

/// Run a command line on the computer; its answer as `{"ok": {json}}`.
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_pocketdesk_android_bridge_RustCore_nativeExecuteRemoteCommand(
    mut env: JNIEnv<'_>,
    _class: JClass<'_>,
    address: JString<'_>,
    port: jint,
    command: JString<'_>,
) -> jstring {
    let address = jstring_to_string(&mut env, &address);
    let command = jstring_to_string(&mut env, &command);
    let json =
        envelope(RUNTIME.block_on(api::execute_remote_command(address, port as u16, command)));
    to_jstring(&mut env, json)
}

/// Wake a computer from this phone: the magic packet to each target (N6).
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_pocketdesk_android_bridge_RustCore_nativeWake(
    mut env: JNIEnv<'_>,
    _class: JClass<'_>,
    mac: JString<'_>,
    targets_json: JString<'_>,
) -> jstring {
    let mac = jstring_to_string(&mut env, &mac);
    let targets_json = jstring_to_string(&mut env, &targets_json);
    let json = envelope(api::wake(mac, targets_json).map(|n| n.to_string()));
    to_jstring(&mut env, json)
}

/// How the computer at `address`:`port` said it can be woken, as JSON, or
/// "" (N6).
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_pocketdesk_android_bridge_RustCore_nativeWakeInfo(
    mut env: JNIEnv<'_>,
    _class: JClass<'_>,
    address: JString<'_>,
    port: jint,
) -> jstring {
    let address = jstring_to_string(&mut env, &address);
    let json = RUNTIME
        .block_on(api::get_wake_info(&address, port as u16))
        .unwrap_or_default();
    to_jstring(&mut env, json)
}

/// Who drives, as the computer at `address`:`port` last said, as JSON, or
/// "" (N7).
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_pocketdesk_android_bridge_RustCore_nativeControlState(
    mut env: JNIEnv<'_>,
    _class: JClass<'_>,
    address: JString<'_>,
    port: jint,
) -> jstring {
    let address = jstring_to_string(&mut env, &address);
    let json = RUNTIME
        .block_on(api::get_control_state(&address, port as u16))
        .unwrap_or_default();
    to_jstring(&mut env, json)
}

/// Ask an always-on LAN relay to send the WoL magic packet (Tier-2 #12).
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_pocketdesk_android_bridge_RustCore_nativeWakeViaRelay(
    mut env: JNIEnv<'_>,
    _class: JClass<'_>,
    address: JString<'_>,
    port: jint,
    mac: JString<'_>,
    broadcast: JString<'_>,
) -> jstring {
    let address = jstring_to_string(&mut env, &address);
    let mac = jstring_to_string(&mut env, &mac);
    let broadcast = jstring_to_string(&mut env, &broadcast);
    let json =
        envelope_unit(RUNTIME.block_on(api::wake_via_relay(address, port as u16, mac, broadcast)));
    to_jstring(&mut env, json)
}

/// Start the wake helper's listener (its switch is on, on a charger, on
/// Wi-Fi): `{"ok": "{running, id, relays, ...}"}`. The helper key is its
/// own, kept in the data folder.
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_pocketdesk_android_bridge_RustCore_nativeWakeHelperStart(
    mut env: JNIEnv<'_>,
    _class: JClass<'_>,
) -> jstring {
    let json = envelope(RUNTIME.block_on(wake_helper::start()));
    to_jstring(&mut env, json)
}

/// Stop the wake helper's listener.
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_pocketdesk_android_bridge_RustCore_nativeWakeHelperStop(
    mut env: JNIEnv<'_>,
    _class: JClass<'_>,
) -> jstring {
    RUNTIME.block_on(wake_helper::stop());
    to_jstring(&mut env, envelope_unit(Ok(())))
}

/// The wake helper's state: `{"ok": "{running, id, relays, sent, refused,
/// dropped}"}`.
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_pocketdesk_android_bridge_RustCore_nativeWakeHelperStatus(
    mut env: JNIEnv<'_>,
    _class: JClass<'_>,
) -> jstring {
    let json = envelope(Ok(RUNTIME.block_on(wake_helper::status())));
    to_jstring(&mut env, json)
}

/// Set the duties the helper serves, from the computers' words the app
/// kept (a JSON array of `wake_helper_duty` bodies): how many are held.
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_pocketdesk_android_bridge_RustCore_nativeWakeHelperSetDuties(
    mut env: JNIEnv<'_>,
    _class: JClass<'_>,
    duties_json: JString<'_>,
) -> jstring {
    let duties_json = jstring_to_string(&mut env, &duties_json);
    let json = envelope(wake_helper::set_duties(&duties_json).map(|n| n.to_string()));
    to_jstring(&mut env, json)
}

/// Set the broadcast addresses of the networks the phone is on (a JSON
/// array of strings): how many read.
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_pocketdesk_android_bridge_RustCore_nativeWakeHelperSetNetworks(
    mut env: JNIEnv<'_>,
    _class: JClass<'_>,
    networks_json: JString<'_>,
) -> jstring {
    let networks_json = jstring_to_string(&mut env, &networks_json);
    let json = envelope(wake_helper::set_networks(&networks_json).map(|n| n.to_string()));
    to_jstring(&mut env, json)
}

/// What the computer said about wake helpers since the last call:
/// `{"ok": "[{type, host, port, body}]"}`.
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_pocketdesk_android_bridge_RustCore_nativeTakeWakeHelper(
    mut env: JNIEnv<'_>,
    _class: JClass<'_>,
) -> jstring {
    let json = envelope(Ok(wake_helper::take_json()));
    to_jstring(&mut env, json)
}

/// Ask the wake helper a computer named (its `wake_helper_info` body) to
/// wake that computer: `{"ok": "sent" | "slow_down" | "unknown" |
/// "failed"}`.
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_pocketdesk_android_bridge_RustCore_nativeWakeViaHelper(
    mut env: JNIEnv<'_>,
    _class: JClass<'_>,
    info_json: JString<'_>,
) -> jstring {
    let info_json = jstring_to_string(&mut env, &info_json);
    let json = envelope(RUNTIME.block_on(wake_helper::ask(&info_json)));
    to_jstring(&mut env, json)
}

#[cfg(test)]
mod tests {
    /// A link id crosses JNI as the `Long` with its bits and comes back as
    /// it went, the largest ids included.
    #[test]
    fn a_link_id_round_trips_through_a_long() {
        for id in [
            0,
            7,
            i64::MAX as u64,
            i64::MAX as u64 + 1,
            u64::MAX - 3,
            u64::MAX,
        ] {
            let long = super::link_id_to_java(id);
            let said: i64 = long.to_string().parse().unwrap();
            assert_eq!(super::link_id_from_java(said), id);
        }
        assert_eq!(super::link_id_to_java(u64::MAX), -1, "a real id, not none");
    }
}
