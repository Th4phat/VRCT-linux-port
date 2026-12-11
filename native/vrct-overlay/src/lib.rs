//! VRCT's SteamVR overlays (models/overlay): the log images, the log overlays and the VR UI.
//! The overlays themselves are Windows only (D3D11, the VR view's window); elsewhere `overlay` is
//! overlay_unavailable.rs, the same API never connected, and the images and calculations stay.
pub mod image;
#[cfg(any(windows, test))]
#[cfg_attr(not(windows), allow(dead_code))]
mod input;
pub mod layout;
pub mod math;
#[cfg(windows)]
pub mod overlay;
#[cfg(not(windows))]
#[path = "overlay_unavailable.rs"]
pub mod overlay;
#[cfg(windows)]
mod panel;
pub mod pose;
// its detector is read by the Windows VR UI only
#[cfg_attr(not(windows), allow(dead_code))]
pub mod shortcut;
#[cfg(windows)]
mod vr;
#[cfg(windows)]
mod vr_ui;
#[cfg(windows)]
pub mod window;
#[cfg(windows)]
mod command_wait;
