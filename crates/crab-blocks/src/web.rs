//! The device page of the web interface. Widgets and pages live in the project's `dashboard.json`
//! / `web.toml` and are served by the master firmware of WASM modules using the CrabDashbord runtime.

use std::sync::OnceLock;

const CORE_CSS: &str = include_str!("../../crab-web/src/dashbord/src/core.css");
const CORE_JS: &str = include_str!("../../crab-web/src/dashbord/src/core.js");
const WIDGETS_JS: &str = include_str!("../../crab-web/src/dashbord/src/widgets.js");
const ESP32_PAGE_JS: &str = include_str!("esp32_page.js");

/// The complete HTML page served at `/` on the device and in constructor preview.
pub fn device_page() -> &'static str {
    static PAGE: OnceLock<String> = OnceLock::new();
    PAGE.get_or_init(|| {
        format!(
            "<!DOCTYPE html><html lang=\"ru\"><head><meta charset=\"utf-8\">\
             <meta name=\"viewport\" content=\"width=device-width,initial-scale=1\">\
             <title>CrabLogic</title><style>{CORE_CSS}\
             .cl-swbtn,.cl-swknob{{transition-duration:30ms}}\
             html,body{{margin:0;min-height:100%;background:#f3f4f5}}\
             </style></head><body><div id=\"root\"></div>\
             <script>{CORE_JS}\n{WIDGETS_JS}\n{ESP32_PAGE_JS}</script></body></html>"
        )
    })
    .as_str()
}
