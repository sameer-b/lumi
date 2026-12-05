//! Rust desktop components. Full desktop parity remains under development.

pub mod apply;
pub mod backend;
pub mod bridge;
pub mod community_view;
pub mod controller;
pub mod editor_view;
pub mod gallery;
pub mod media_view;
pub mod overlay_view;
pub mod view;

#[cfg(feature = "desktop")]
pub mod host;

#[cfg(feature = "desktop")]
pub mod desktop;

pub mod preview;
pub mod setup_view;

#[cfg(any(feature = "desktop", test))]
mod file_picker;
mod media_preview;
