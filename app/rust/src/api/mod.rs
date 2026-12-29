//! Flutter-facing API. Every `pub fn` in these modules becomes a Dart function
//! after `flutter_rust_bridge_codegen generate` (run in `app/`).

pub mod accounts;
pub mod app;
pub mod cast;
pub mod catalog;
pub mod diagnostics;
pub mod discover;
pub mod phone_setup;
pub mod recommendations;
pub mod search;
pub mod sources;
pub mod store;
pub mod stream;
pub mod subtitles;
pub mod types;
pub mod update;
