//! Window capture into a Rust-owned D3D11 texture (Windows.Graphics.Capture), which the overlay
//! (vrct-overlay) uses for the VR UI.
// D3D11 and Windows.Graphics.Capture only: empty elsewhere (no VR UI there)
#[cfg(windows)]
pub mod capture;
