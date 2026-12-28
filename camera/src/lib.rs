//! The phone's camera as a Windows 11 camera (F6 part 3). Windows makes a
//! camera out of a media source, a COM object in a DLL that its camera
//! service (Frame Server, the LocalService account) loads: this one,
//! `pocketdesk_camera.dll`, which the installer registers under
//! [`wire::CLSID`].
//! The server, in the owner's session, makes the camera with
//! `MFCreateVirtualCamera` while a phone is one, tells it by [`wire::KEY`]
//! which pipe is its own, and serves its pictures there to who says the
//! secret: [`wire::hello`], then NV12 pictures one after the other.
//! While a program watches, the source reads them and gives each at the
//! size and in the layout that program chose.
//!
//! What both ends agree on and what is done to a picture is here for every
//! system, with its tests; the media source is Windows' alone.

// Off Windows only the tests use it.
#[cfg_attr(not(windows), allow(dead_code))]
mod picture;
// The server compiles it too; each end uses its own half.
#[allow(dead_code)]
mod wire;

#[cfg(windows)]
mod activate;
#[cfg(windows)]
mod dll;
#[cfg(windows)]
mod link;
#[cfg(windows)]
mod source;
#[cfg(windows)]
mod stream;
#[cfg(all(test, windows))]
mod tests;
