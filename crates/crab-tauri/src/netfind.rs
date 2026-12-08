//! Board search in the network for the editor settings (`specs/net-find`, task 13).

use std::net::Ipv4Addr;
use std::time::Duration;

use crab_debug::find::{find_all, Found};
use serde::Serialize;

/// One found board; `only_port` — only TCP 4040 answered, nothing else is known.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct FoundJson {
    pub ip: String,
    pub id: String,
    pub chip: String,
    pub master: String,
    pub hash: Option<String>,
    pub has_key: bool,
    /// The network is open without a password (`netopen 1`).
    pub open: bool,
    pub name: String,
    pub only_port: bool,
}

impl From<Found> for FoundJson {
    fn from(f: Found) -> Self {
        let ip = f.ip.to_string();
        match f.board {
            Some(b) => Self {
                ip,
                id: b.id,
                chip: b.chip,
                master: b.master,
                hash: b.hash,
                has_key: b.has_key,
                open: b.open,
                name: b.name,
                only_port: false,
            },
            None => Self {
                ip,
                id: String::new(),
                chip: String::new(),
                master: String::new(),
                hash: None,
                has_key: false,
                open: false,
                name: String::new(),
                only_port: true,
            },
        }
    }
}

/// Searches the network (about 4 s); `hosts_first` are addresses to try first, bad ones are skipped.
#[tauri::command]
pub async fn find_boards(hosts_first: Vec<String>) -> Result<Vec<FoundJson>, String> {
    let first: Vec<Ipv4Addr> = hosts_first
        .iter()
        .filter_map(|h| h.trim().split(':').next()?.parse().ok())
        .collect();
    tauri::async_runtime::spawn_blocking(move || {
        find_all(Duration::from_secs(4), &first)
            .into_iter()
            .map(FoundJson::from)
            .collect()
    })
    .await
    .map_err(|e| e.to_string())
}

/// Network address the board on `port` reports over USB.
#[tauri::command]
pub async fn board_ip_usb(port: String) -> Result<Option<String>, String> {
    tauri::async_runtime::spawn_blocking(move || {
        crab_debug::board_report::ip_over_usb(&port).map(|ip| ip.map(|i| i.to_string()))
    })
    .await
    .map_err(|e| e.to_string())?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn port_only_found_has_flag() {
        let j = FoundJson::from(Found {
            ip: Ipv4Addr::new(192, 168, 1, 130),
            board: None,
        });
        assert!(j.only_port);
        assert_eq!(j.ip, "192.168.1.130");
        assert!(j.id.is_empty());
    }
}
