//! Shared application core of CrabLogic without a desktop or web shell.
//!
//! Both `crab-tauri` (desktop app) and `crab-server` (browser demo / cloud server)
//! operate on [`state::AppState`] and the modules re-exported here.

pub mod boards;
pub mod buses;
pub mod libview;
pub mod network;
pub mod newproject;
pub mod panel;
pub mod scheme;
pub mod settings;
pub mod sim;
pub mod state;
pub mod view;
