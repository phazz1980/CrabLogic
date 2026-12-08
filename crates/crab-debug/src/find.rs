//! Search of CrabLogic boards in the local network (`specs/net-find`).
//!
//! One UDP broadcast request per IPv4 adapter of this computer, replies collected on a socket
//! bound to each adapter's address. The wire format lives in `crab-netfind`.

use std::io::{ErrorKind, Read};
use std::net::{IpAddr, Ipv4Addr, SocketAddr, TcpStream, UdpSocket};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;
use std::thread;
use std::time::{Duration, Instant};

use crab_netfind::{decode_reply, request, Board, PORT};

/// True if `addr` accepts a TCP connection and sends the board's login greeting (`auth <32 hex>`,
/// `netauth.rs`). Anything else that merely accepts connections (a VPN or proxy adapter answers for
/// every address, checked 05.12.2026) is not a board.
fn is_board_port(addr: &SocketAddr) -> bool {
    let Ok(mut stream) = TcpStream::connect_timeout(addr, TCP_TIMEOUT) else {
        return false;
    };
    let _ = stream.set_read_timeout(Some(TCP_TIMEOUT));
    let mut buf = [0u8; 64];
    stream
        .read(&mut buf)
        .map(|n| is_auth_greeting(&buf[..n]))
        .unwrap_or(false)
}

fn is_auth_greeting(bytes: &[u8]) -> bool {
    bytes
        .strip_prefix(b"auth ")
        .is_some_and(|hex| hex.len() >= 32 && hex[..32].iter().all(u8::is_ascii_hexdigit))
}

/// A board that answered the search.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Found {
    /// Address the reply came from.
    pub ip: Ipv4Addr,
    /// `None`: only the TCP port 4040 is open, the board did not answer the UDP search.
    pub board: Option<Board>,
}

/// TCP port of the master (upload and debug over the network).
const TCP_PORT: u16 = 4040;
/// How long one TCP probe waits for the connection.
const TCP_TIMEOUT: Duration = Duration::from_millis(600);
/// Most threads of one subnet sweep.
const SWEEP_THREADS: usize = 64;

/// Longest packet read from a socket; anything longer than a reply is rejected by the decoder.
const BUF_LEN: usize = 512;
/// Read timeout of one socket; the sockets are polled in turn until the search time is over.
const POLL: Duration = Duration::from_millis(20);
/// The request is sent again this often: UDP is lossy, and a board in Wi-Fi power save only hears a
/// broadcast on the access point's DTIM beacon (checked 05.12.2026: 1.5 s was too short at -83 dBm).
const RESEND: Duration = Duration::from_millis(800);

/// Searches the boards of the local network for `timeout`. Sends a request on every IPv4 adapter
/// with a broadcast address (loopback skipped) and returns the boards sorted by address, one
/// entry per board id. Returns an empty list if the adapters cannot be listed.
pub fn find_boards(timeout: Duration) -> Vec<Found> {
    find_with(&adapter_targets(), timeout)
}

/// All search levels at once (`specs/net-find`): the remembered addresses `hosts_first`, the
/// broadcast and the sweep of every adapter's subnet. Results are merged by board id (by address
/// when there is no data), sorted by address.
pub fn find_all(timeout: Duration, hosts_first: &[Ipv4Addr]) -> Vec<Found> {
    find_levels(timeout, hosts_first, true)
}

/// Like [`find_all`], the subnet sweep can be turned off.
pub fn find_levels(timeout: Duration, hosts_first: &[Ipv4Addr], sweep: bool) -> Vec<Found> {
    let mut sweeps: Vec<(Ipv4Addr, Vec<Ipv4Addr>)> = Vec::new();
    if !hosts_first.is_empty() {
        sweeps.push((Ipv4Addr::UNSPECIFIED, hosts_first.to_vec()));
    }
    if sweep {
        sweeps.extend(adapter_subnets());
    }
    let mut all = thread::scope(|scope| {
        let broadcast = scope.spawn(|| find_with(&adapter_targets(), timeout));
        let jobs: Vec<_> = sweeps
            .iter()
            .map(|(local, hosts)| {
                scope.spawn(|| sweep_with(*local, hosts, PORT, TCP_PORT, timeout))
            })
            .collect();
        let mut all = broadcast.join().unwrap_or_default();
        for job in jobs {
            all.extend(job.join().unwrap_or_default());
        }
        all
    });
    // Entries with data first, so an address-only entry of the same board is dropped below.
    all.sort_by_key(|f| f.board.is_none());
    let mut merged: Vec<Found> = Vec::new();
    for f in all {
        let known = merged.iter().any(|m| match (&m.board, &f.board) {
            (Some(a), Some(b)) => a.id == b.id,
            _ => m.ip == f.ip,
        });
        if !known {
            merged.push(f);
        }
    }
    merged.sort_by_key(|f| f.ip);
    merged
}

/// Addresses to probe in the subnet of `ip`/`prefix`, without `ip` itself. A prefix shorter than
/// /24 is narrowed to /24 around `ip`; /32 gives nothing; network and broadcast addresses are
/// left out except for /31.
pub(crate) fn subnet_hosts(ip: Ipv4Addr, prefix: u32) -> Vec<Ipv4Addr> {
    if prefix >= 32 {
        return Vec::new();
    }
    let prefix = prefix.max(24);
    let mask = u32::MAX << (32 - prefix);
    let network = u32::from(ip) & mask;
    let broadcast = network | !mask;
    let (first, last) = if prefix == 31 {
        (network, broadcast)
    } else {
        (network + 1, broadcast - 1)
    };
    (first..=last)
        .filter(|a| *a != u32::from(ip))
        .map(Ipv4Addr::from)
        .collect()
}

/// (adapter address, addresses of its subnet) for every usable IPv4 adapter.
fn adapter_subnets() -> Vec<(Ipv4Addr, Vec<Ipv4Addr>)> {
    let Ok(interfaces) = if_addrs::get_if_addrs() else {
        return Vec::new();
    };
    let mut out: Vec<(Ipv4Addr, Vec<Ipv4Addr>)> = Vec::new();
    for iface in interfaces {
        let loopback = iface.is_loopback();
        let if_addrs::IfAddr::V4(v4) = iface.addr else {
            continue;
        };
        if loopback
            || v4.ip.is_loopback()
            || v4.ip.is_link_local()
            || out.iter().any(|(ip, _)| *ip == v4.ip)
        {
            continue;
        }
        let hosts = subnet_hosts(v4.ip, v4.netmask.to_bits().count_ones());
        if !hosts.is_empty() {
            out.push((v4.ip, hosts));
        }
    }
    out
}

/// Probes every host: one UDP search request (repeated like the broadcast) and a TCP connect to
/// `tcp_port`. A UDP reply gives the full board; an open TCP port without a reply gives an entry
/// without data. UDP is sent from `local` (`UNSPECIFIED` lets the system choose).
pub(crate) fn sweep_with(
    local: Ipv4Addr,
    hosts: &[Ipv4Addr],
    udp_port: u16,
    tcp_port: u16,
    timeout: Duration,
) -> Vec<Found> {
    let deadline = Instant::now() + timeout;
    let socket = UdpSocket::bind(SocketAddr::new(IpAddr::V4(local), 0)).ok();
    let socket = socket.filter(|s| s.set_read_timeout(Some(POLL)).is_ok());
    let next = AtomicUsize::new(0);
    let open: Mutex<Vec<Ipv4Addr>> = Mutex::new(Vec::new());
    let mut found: Vec<Found> = Vec::new();
    thread::scope(|scope| {
        for _ in 0..SWEEP_THREADS.min(hosts.len()) {
            scope.spawn(|| {
                while Instant::now() < deadline {
                    let Some(&host) = hosts.get(next.fetch_add(1, Ordering::Relaxed)) else {
                        break;
                    };
                    let addr = SocketAddr::new(IpAddr::V4(host), tcp_port);
                    if is_board_port(&addr) {
                        open.lock().unwrap_or_else(|e| e.into_inner()).push(host);
                    }
                }
            });
        }
        let mut next_send = Instant::now();
        let mut buf = [0u8; BUF_LEN];
        while Instant::now() < deadline {
            let Some(socket) = &socket else {
                thread::sleep(POLL);
                continue;
            };
            if Instant::now() >= next_send {
                for host in hosts {
                    let _ =
                        socket.send_to(&request(), SocketAddr::new(IpAddr::V4(*host), udp_port));
                }
                next_send = Instant::now() + RESEND;
            }
            match socket.recv_from(&mut buf) {
                Ok((len, from)) => {
                    if let (IpAddr::V4(ip), Some(board)) = (from.ip(), decode_reply(&buf[..len])) {
                        if !found.iter().any(|f| f.ip == ip) {
                            found.push(Found {
                                ip,
                                board: Some(board),
                            });
                        }
                    }
                }
                Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => {}
                // See `find_with`: a stale ICMP error on Windows, the socket stays usable.
                Err(_) => thread::sleep(POLL),
            }
        }
    });
    for ip in open.into_inner().unwrap_or_default() {
        if !found.iter().any(|f| f.ip == ip) {
            found.push(Found { ip, board: None });
        }
    }
    found.sort_by_key(|f| f.ip);
    found
}

/// Pairs of (local address to bind, where to send the request) for every usable IPv4 adapter.
fn adapter_targets() -> Vec<(Ipv4Addr, SocketAddr)> {
    let Ok(interfaces) = if_addrs::get_if_addrs() else {
        return Vec::new();
    };
    let mut targets: Vec<(Ipv4Addr, SocketAddr)> = Vec::new();
    for iface in interfaces {
        if iface.is_loopback() {
            continue;
        }
        let if_addrs::IfAddr::V4(v4) = iface.addr else {
            continue;
        };
        if v4.ip.is_loopback() || targets.iter().any(|(ip, _)| *ip == v4.ip) {
            continue;
        }
        if let Some(broadcast) = v4.broadcast {
            targets.push((v4.ip, SocketAddr::new(IpAddr::V4(broadcast), PORT)));
        }
    }
    targets
}

/// The search over explicit targets: binds each local address, sends the request to its
/// destination and collects the replies until `timeout`.
pub(crate) fn find_with(targets: &[(Ipv4Addr, SocketAddr)], timeout: Duration) -> Vec<Found> {
    let mut sockets: Vec<(UdpSocket, SocketAddr)> = Vec::new();
    for (local, dest) in targets {
        let Ok(socket) = UdpSocket::bind(SocketAddr::new(IpAddr::V4(*local), 0)) else {
            continue;
        };
        if socket.set_broadcast(true).is_err()
            || socket.set_read_timeout(Some(POLL)).is_err()
            || socket.send_to(&request(), dest).is_err()
        {
            continue;
        }
        sockets.push((socket, *dest));
    }

    let mut found: Vec<Found> = Vec::new();
    let deadline = Instant::now() + timeout;
    let mut next_send = Instant::now() + RESEND;
    let mut buf = [0u8; BUF_LEN];
    while !sockets.is_empty() && Instant::now() < deadline {
        if Instant::now() >= next_send {
            for (socket, dest) in &sockets {
                let _ = socket.send_to(&request(), dest);
            }
            next_send += RESEND;
        }
        let mut i = 0;
        while i < sockets.len() {
            match sockets[i].0.recv_from(&mut buf) {
                Ok((len, from)) => {
                    if let (IpAddr::V4(ip), Some(board)) = (from.ip(), decode_reply(&buf[..len])) {
                        if !found
                            .iter()
                            .any(|f| f.board.as_ref().is_some_and(|b| b.id == board.id))
                        {
                            found.push(Found {
                                ip,
                                board: Some(board),
                            });
                        }
                    }
                    i += 1;
                }
                Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => {
                    i += 1;
                }
                // Windows reports an earlier unreachable-port error here (ICMP) and the socket
                // still gets the replies that come later. A socket that keeps failing is paced by
                // the sleep, so the loop does not spin.
                Err(_) => {
                    thread::sleep(POLL);
                    i += 1;
                }
            }
        }
    }

    found.sort_by_key(|f| f.ip);
    found
}

#[cfg(test)]
mod tests {
    use super::*;
    use crab_netfind::is_request;

    const LOOPBACK: Ipv4Addr = Ipv4Addr::LOCALHOST;

    fn board(id: &str, name: &str) -> Board {
        Board {
            id: id.into(),
            chip: "esp32".into(),
            master: "2.0.1".into(),
            hash: Some("0badf00d".into()),
            has_key: true,
            open: false,
            port: 4040,
            name: name.into(),
        }
    }

    /// A fake board on 127.0.0.1: answers every search request with `reply` and, before it, sends
    /// `garbage`. Runs until no request arrives for about a second.
    fn responder(reply: Board, garbage: &'static [u8]) -> SocketAddr {
        let socket = UdpSocket::bind((LOOPBACK, 0)).expect("bind responder");
        socket
            .set_read_timeout(Some(Duration::from_secs(1)))
            .expect("timeout");
        let addr = socket.local_addr().expect("addr");
        thread::spawn(move || {
            let mut buf = [0u8; BUF_LEN];
            let mut out = Vec::new();
            while let Ok((len, from)) = socket.recv_from(&mut buf) {
                if !is_request(&buf[..len]) {
                    continue;
                }
                let _ = socket.send_to(garbage, from);
                out.clear();
                if crab_netfind::encode_reply(&reply, &mut out) {
                    let _ = socket.send_to(&out, from);
                }
            }
        });
        addr
    }

    /// An address where nothing listens: a socket bound and dropped.
    fn silent_address() -> SocketAddr {
        let socket = UdpSocket::bind((LOOPBACK, 0)).expect("bind");
        socket.local_addr().expect("addr")
    }

    #[test]
    fn finds_board_with_its_address_and_skips_garbage() {
        let dest = responder(board("a1b2c3d4e5f6", "Pump"), b"CRABHERE\tgarbage");
        let found = find_with(&[(LOOPBACK, dest)], Duration::from_millis(800));
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].ip, LOOPBACK);
        assert_eq!(found[0].board, Some(board("a1b2c3d4e5f6", "Pump")));
    }

    #[test]
    fn two_adapters_reaching_one_board_give_one_entry() {
        let dest = responder(board("a1b2c3d4e5f6", "Pump"), b"\x00\x01junk");
        let targets = [(LOOPBACK, dest), (LOOPBACK, dest)];
        let found = find_with(&targets, Duration::from_millis(800));
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].board.as_ref().unwrap().id, "a1b2c3d4e5f6");
    }

    #[test]
    fn two_boards_are_both_listed_sorted_by_address() {
        let first = responder(board("000000000001", "A"), b"");
        let second = responder(board("000000000002", "B"), b"");
        let found = find_with(
            &[(LOOPBACK, second), (LOOPBACK, first)],
            Duration::from_millis(800),
        );
        let ids: Vec<&str> = found
            .iter()
            .map(|f| f.board.as_ref().unwrap().id.as_str())
            .collect();
        assert_eq!(ids.len(), 2);
        assert!(ids.contains(&"000000000001"));
        assert!(ids.contains(&"000000000002"));
        assert!(found.windows(2).all(|w| w[0].ip <= w[1].ip));
    }

    #[test]
    fn no_responder_gives_empty_list_within_timeout() {
        let timeout = Duration::from_millis(300);
        let started = Instant::now();
        let found = find_with(&[(LOOPBACK, silent_address())], timeout);
        let took = started.elapsed();
        assert!(found.is_empty());
        assert!(took >= timeout);
        assert!(took < timeout + Duration::from_millis(500), "took {took:?}");
    }

    #[test]
    fn no_targets_give_empty_list() {
        assert!(find_with(&[], Duration::from_millis(50)).is_empty());
    }

    fn tcp_listener() -> (std::net::TcpListener, u16) {
        let l = std::net::TcpListener::bind((LOOPBACK, 0)).expect("bind tcp");
        let port = l.local_addr().expect("addr").port();
        // Like the board: a login greeting right after the connection.
        let l2 = l.try_clone().expect("clone");
        thread::spawn(move || {
            while let Ok((mut c, _)) = l2.accept() {
                let _ = std::io::Write::write_all(
                    &mut c,
                    b"auth 00112233445566778899aabbccddeeff
",
                );
            }
        });
        (l, port)
    }

    #[test]
    fn sweep_finds_unicast_only_board_with_data() {
        // The responder answers only a direct request: there is no broadcast in the sweep.
        let dest = responder(board("a1b2c3d4e5f6", "Pump"), b"junk");
        let (_l, tcp) = tcp_listener();
        let found = sweep_with(
            LOOPBACK,
            &[LOOPBACK],
            dest.port(),
            tcp,
            Duration::from_millis(800),
        );
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].board, Some(board("a1b2c3d4e5f6", "Pump")));
    }

    #[test]
    fn sweep_gives_address_only_entry_when_udp_is_silent() {
        let (_l, tcp) = tcp_listener();
        let udp = silent_address().port();
        let found = sweep_with(LOOPBACK, &[LOOPBACK], udp, tcp, Duration::from_millis(800));
        assert_eq!(
            found,
            vec![Found {
                ip: LOOPBACK,
                board: None
            }]
        );
    }

    #[test]
    fn sweep_without_anything_open_is_empty() {
        let l = std::net::TcpListener::bind((LOOPBACK, 0)).expect("bind tcp");
        let tcp = l.local_addr().expect("addr").port();
        drop(l);
        let udp = silent_address().port();
        let found = sweep_with(LOOPBACK, &[LOOPBACK], udp, tcp, Duration::from_millis(300));
        assert!(found.is_empty());
    }

    #[test]
    fn greeting_is_recognized_and_junk_is_not() {
        assert!(is_auth_greeting(
            b"auth 00112233445566778899aabbccddeeff
"
        ));
        assert!(!is_auth_greeting(
            b"auth 0011
"
        ));
        assert!(!is_auth_greeting(b"HTTP/1.1 200 OK"));
        assert!(!is_auth_greeting(b""));
    }

    #[test]
    fn open_port_without_greeting_is_not_a_board() {
        let l = std::net::TcpListener::bind((LOOPBACK, 0)).expect("bind");
        let addr = l.local_addr().expect("addr");
        thread::spawn(move || while l.accept().is_ok() {});
        assert!(!is_board_port(&addr));
    }

    #[test]
    fn subnet_hosts_by_prefix() {
        let ip = Ipv4Addr::new(192, 168, 1, 130);
        assert!(subnet_hosts(ip, 32).is_empty());
        let h24 = subnet_hosts(ip, 24);
        assert_eq!(h24.len(), 253);
        assert!(!h24.contains(&ip));
        assert_eq!(h24[0], Ipv4Addr::new(192, 168, 1, 1));
        assert_eq!(h24[252], Ipv4Addr::new(192, 168, 1, 254));
        // Shorter than /24 is narrowed to /24 around the address.
        assert_eq!(subnet_hosts(ip, 16), h24);
        assert_eq!(
            subnet_hosts(Ipv4Addr::new(10, 0, 0, 5), 30),
            vec![Ipv4Addr::new(10, 0, 0, 6)]
        );
        assert_eq!(
            subnet_hosts(Ipv4Addr::new(10, 0, 0, 4), 30),
            vec![Ipv4Addr::new(10, 0, 0, 5), Ipv4Addr::new(10, 0, 0, 6)]
        );
    }
}
