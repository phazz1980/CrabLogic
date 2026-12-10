// Hides the console window on Windows release builds; `--console` brings one back (see `console`).
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

// A release binary without `custom-protocol` embeds no UI and opens `devUrl` (`http://127.0.0.1:5173`).
#[cfg(all(not(debug_assertions), not(test)))]
const _: () = assert!(
    !tauri::is_dev(),
    "release build of crab-tauri requires `--features custom-protocol` (otherwise it opens http://127.0.0.1:5173)"
);

/// Start options for finding out why the window does not open (a video card driver, WebView2):
/// `--console` shows a console with the start steps and panics, `--no-gpu` starts WebView2
/// without video acceleration. `CRAB_CONSOLE=1` / `CRAB_NO_GPU=1` do the same without arguments.
#[cfg(windows)]
mod console {
    extern "system" {
        fn AttachConsole(process: u32) -> i32;
        fn AllocConsole() -> i32;
    }

    /// Opens the console: the one of the parent shell if there is one, else a window of its own.
    /// Returns whether the window is its own (it must not vanish before the text is read).
    pub fn open() -> bool {
        // SAFETY: plain Win32 calls without pointers.
        unsafe {
            if AttachConsole(u32::MAX) != 0 {
                return false;
            }
            AllocConsole() != 0
        }
    }
}

fn flag(name: &str, env: &str) -> bool {
    std::env::args().skip(1).any(|a| a == name) || std::env::var_os(env).is_some_and(|v| v != "0")
}

fn main() {
    let own_console = if flag("--console", "CRAB_CONSOLE") {
        #[cfg(windows)]
        let own = console::open();
        #[cfg(not(windows))]
        let own = false;
        std::env::set_var("RUST_BACKTRACE", "1");
        println!("CrabLogic {}: запуск с консолью", env!("CARGO_PKG_VERSION"));
        let previous = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            eprintln!("\nАварийная остановка: {info}");
            previous(info);
            if own {
                wait_for_enter();
            }
        }));
        own
    } else {
        false
    };
    if flag("--no-gpu", "CRAB_NO_GPU") {
        // Read by WebView2 when the window is created.
        let mut args = std::env::var("WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS").unwrap_or_default();
        args.push_str(" --disable-gpu --disable-gpu-compositing");
        std::env::set_var("WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS", args);
        println!("Видеоускорение WebView2 выключено (--no-gpu)");
    }
    println!("Запускаю окно…");
    crab_tauri_lib::run();
    println!("Окно закрыто.");
    if own_console {
        wait_for_enter();
    }
}

/// Keeps an own console window open until Enter.
fn wait_for_enter() {
    eprintln!("Нажмите Enter, чтобы закрыть окно…");
    let _ = std::io::stdin().read_line(&mut String::new());
}
