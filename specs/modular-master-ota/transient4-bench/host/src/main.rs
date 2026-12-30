mod bundle;
mod sdk_archive;
mod server;
mod wire;

use std::{
    env, fs, io,
    net::{SocketAddrV4, TcpListener},
    path::{Path, PathBuf},
    sync::Arc,
};
use wire::invalid;

fn protected_destination(path: &Path) -> io::Result<()> {
    let parent = path
        .parent()
        .ok_or_else(|| invalid("bundle needs existing protected parent directory"))?;
    let parent = fs::canonicalize(parent)?;
    let checkout = fs::canonicalize(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../.."))?;
    if parent.starts_with(&checkout) {
        return Err(invalid("lab bundle must be outside source checkout"));
    }
    if path.exists() {
        return Err(invalid("bundle destination exists"));
    }
    Ok(())
}
fn endpoint(s: &str) -> io::Result<SocketAddrV4> {
    s.parse()
        .map_err(|_| invalid("explicit IPv4 address:port required"))
}
fn run() -> io::Result<()> {
    let a: Vec<String> = env::args().skip(1).collect();
    match a.first().map(String::as_str) {
        #[cfg(windows)]
        Some("prepare-successor") if a.len() == 3 && a[2] == "--synthetic-only" => {
            let root = std::fs::canonicalize(Path::new(&a[1]))?;
            let checkout = std::fs::canonicalize(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../.."))?;
            if root.starts_with(checkout) { return Err(invalid("private synthetic fixture outside checkout only")); }
            bundle::prepare_successor(&root)
        }
        Some("provision" | "provision-start") if a.len() == 9 => {
            let out = PathBuf::from(&a[1]);
            protected_destination(&out)?;
            let [base, main, recovery, backup] = bundle::read_inputs(
                Path::new(&a[3]),
                Path::new(&a[4]),
                Path::new(&a[5]),
                Path::new(&a[6]),
            )?;
            let boot = a[8].parse().map_err(|_| invalid("boot floor required"))?;
            bundle::provision(
                &out,
                bundle::Inputs {
                    board: &a[2],
                    base: &base,
                    main: &main,
                    recovery: &recovery,
                    backup: &backup,
                    endpoint: endpoint(&a[7])?,
                    boot,
                },
                a[0] == "provision",
            )
        }
        Some("control-key") if a.len() == 3 && a[2] == "--synthetic-only" => {
            let out = PathBuf::from(&a[1]);
            protected_destination(&out)?;
            bundle::control_key(&out)
        }
        #[cfg(windows)]
        Some("control-serve") if a.len() == 4 && a[3] == "--explicit-lab-lan" => {
            bundle::control_service(Path::new(&a[1]), endpoint(&a[2])?)
        }
        #[cfg(windows)]
        Some("control-resume") if a.len() == 4 && a[3] == "--explicit-lab-lan" => {
            bundle::control_resume(Path::new(&a[1]), endpoint(&a[2])?)
        }
        Some("provision-blob-lab") if a.len() == 4 && a[3] == "--synthetic-only" => {
            let root = PathBuf::from(&a[1]);
            let canonical = fs::canonicalize(&root)?;
            let checkout =
                fs::canonicalize(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../.."))?;
            if canonical.starts_with(&checkout) {
                return Err(invalid("private synthetic fixture outside checkout only"));
            }
            bundle::provision_blob_lab(&root, Path::new(&a[2]))
        }
        Some("autonomous-key") if a.len() == 3 && a[2] == "--synthetic-only" => {
            let out = PathBuf::from(&a[1]);
            protected_destination(&out)?;
            bundle::autonomous_key(&out)
        }
        Some("autonomous-fixture") if a.len() == 9 && a[8] == "--synthetic-only" => {
            let out = PathBuf::from(&a[1]);
            let canonical = fs::canonicalize(&out)?;
            let checkout =
                fs::canonicalize(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../.."))?;
            if canonical.starts_with(&checkout) {
                return Err(invalid("lab fixture outside checkout only"));
            }
            let [base, main, recovery, backup] = bundle::read_inputs(
                Path::new(&a[3]),
                Path::new(&a[4]),
                Path::new(&a[5]),
                Path::new(&a[6]),
            )?;
            let boot = a[7].parse().map_err(|_| invalid("boot floor required"))?;
            bundle::autonomous_fixture(
                &out,
                bundle::Inputs {
                    board: &a[2],
                    base: &base,
                    main: &main,
                    recovery: &recovery,
                    backup: &backup,
                    boot,
                    endpoint: "127.0.0.1:1".parse().unwrap(),
                },
            )
        }
        Some("sdk-archive") if a.len() == 4 && a[3] == "--explicit-lab-lan" => {
            sdk_archive::run(Path::new(&a[1]), endpoint(&a[2])?)
        }
        Some("serve") if a.len() == 3 || a.len() == 4 => {
            let root = Path::new(&a[1]);
            let bind = endpoint(&a[2])?;
            let lab_lan = a.get(3).is_some_and(|s| s == "--explicit-lab-lan");
            if a.len() == 4 && !lab_lan {
                return Err(invalid("unknown option"));
            }
            if bind.ip().is_unspecified()
                || bind.ip().is_multicast()
                || bind.ip().is_broadcast()
                || bind.port() == 0
                || (!bind.ip().is_loopback() && !lab_lan)
            {
                return Err(invalid("refuse wildcard/external default listener"));
            }
            let service = Arc::new(server::Service::open(root)?);
            if service.endpoint() != bind {
                return Err(invalid("bind differs from explicit seed endpoint"));
            }
            let listener = TcpListener::bind(bind)?;
            eprintln!(
                "event=lab_listener address={} scope=explicit process_crash_only=true",
                listener.local_addr()?
            );
            server::serve(listener, service)
        }
        _ => {
            eprintln!("LAB ONLY: provision (pre-seeded RecoveryReady) or provision-start (Prepared) <new-outside-repo-dir> <board c6-mac> <base.bin> <main.bin> <recovery.bin> <synthetic-backup.bin> <IPv4:port> <boot-floor>\nLAB ONLY: serve <bundle-dir> <seed-IPv4:port> [--explicit-lab-lan]\nNo default listener, no real credentials, no flashing, no production use.");
            Err(invalid("explicit lab command required"))
        }
    }
}
fn main() {
    if let Err(e) = run() {
        eprintln!("event=error kind={:?} detail={}", e.kind(), e);
        std::process::exit(1);
    }
}
