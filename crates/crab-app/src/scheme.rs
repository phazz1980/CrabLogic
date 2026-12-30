//! The `crab://` scheme of the window: the pages of the web constructors (GET, from `crab-web`)
//! and `POST /api/<command>`, which runs the same command set as the canvas.

use std::sync::Mutex;

use serde_json::{json, Value};

use crate::state::AppState;

/// Scheme name registered in the window; on Windows the page is `http://crab.localhost/…`.
pub const SCHEME: &str = "crab";
/// Event sent after a command from a page changed the project (the front end reloads its view).
pub const PROJECT_CHANGED: &str = "project-changed";
const API_PREFIX: &str = "/api/";
const BUSY_LOCK: &str = "Внутренняя ошибка: перезапустите программу";

/// Answer of the router, before it becomes an HTTP response.
#[derive(Debug, Clone, PartialEq)]
pub struct Reply {
    pub status: u16,
    pub content_type: String,
    pub body: Vec<u8>,
    /// The command changed the project.
    pub changed: bool,
}

impl Reply {
    pub fn text(status: u16, body: &str) -> Self {
        Self {
            status,
            content_type: "text/plain; charset=utf-8".to_owned(),
            body: body.as_bytes().to_vec(),
            changed: false,
        }
    }

    fn json(status: u16, value: &Value) -> Self {
        Self {
            status,
            content_type: "application/json; charset=utf-8".to_owned(),
            body: value.to_string().into_bytes(),
            changed: false,
        }
    }
}

/// Answers one request. Takes the state lock only for a command.
pub fn route(
    state: &Mutex<AppState>,
    method: &str,
    path: &str,
    content_type: &str,
    body: &[u8],
) -> Reply {
    // The query string (`?display=lcd`) belongs to the page, not to the router.
    let path = path.split(['?', '#']).next().unwrap_or("");
    match method {
        "OPTIONS" => Reply {
            status: 204,
            content_type: "text/plain; charset=utf-8".to_owned(),
            body: Vec::new(),
            changed: false,
        },
        "GET" => match crab_web::asset(path) {
            Some((content_type, body)) => Reply {
                status: 200,
                content_type: content_type.to_owned(),
                body,
                changed: false,
            },
            None => Reply::text(404, "not found"),
        },
        "POST" if path.starts_with(API_PREFIX) => {
            // A plain cross-site form cannot send JSON, so this blocks forged posts.
            if !content_type.starts_with("application/json") {
                return Reply::text(415, "json only");
            }
            let args: Value = if body.is_empty() {
                json!({})
            } else {
                match serde_json::from_slice(body) {
                    Ok(v) => v,
                    Err(e) => {
                        let answer = json!({"ok": false, "error": format!("плохой JSON: {e}")});
                        return Reply::json(400, &answer);
                    }
                }
            };
            let command = &path[API_PREFIX.len()..];
            let Ok(mut app) = state.lock() else {
                let answer = json!({"ok": false, "error": BUSY_LOCK});
                return Reply::json(200, &answer);
            };
            let before = app.revision();
            let result = app.run(command, &args);
            let changed = app.revision() != before;
            drop(app);
            let answer = match result {
                Ok(v) => json!({"ok": true, "result": v}),
                Err(e) => json!({"ok": false, "error": e}),
            };
            Reply {
                changed,
                ..Reply::json(200, &answer)
            }
        }
        _ => Reply::text(404, "not found"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pump_state() -> Mutex<AppState> {
        let mut state = AppState::new();
        let pump = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/pump");
        state.open(&pump).expect("examples/pump opens");
        Mutex::new(state)
    }

    fn json_of(reply: &Reply) -> Value {
        serde_json::from_slice(&reply.body).expect("JSON answer")
    }

    #[test]
    fn get_serves_the_designer_page() {
        let state = pump_state();
        let reply = route(&state, "GET", "/", "", b"");
        assert_eq!(reply.status, 200);
        assert!(reply.content_type.starts_with("text/html"));
        assert!(!reply.body.is_empty());
        let screens = route(&state, "GET", "/screens?display=lcd", "", b"");
        assert_eq!(screens.status, 200);
        assert!(!reply.changed && !screens.changed);
    }

    #[test]
    fn post_runs_a_read_command_on_the_open_project() {
        let state = pump_state();
        let reply = route(&state, "POST", "/api/get_schema", "application/json", b"");
        assert_eq!(reply.status, 200);
        let answer = json_of(&reply);
        assert_eq!(answer["ok"], true);
        assert!(answer["result"]["logic"].is_object());
        assert!(!reply.changed, "a read does not change the project");
    }

    #[test]
    fn post_edit_reports_a_change() {
        let state = pump_state();
        let reply = route(
            &state,
            "POST",
            "/api/add_block",
            "application/json",
            br#"{"type":"add","id":"scheme_test_add"}"#,
        );
        assert_eq!(json_of(&reply)["ok"], true);
        assert!(reply.changed);
    }

    #[test]
    fn web_widget_batch_roundtrips_into_logic_and_designer() {
        use crab_core::widget_blocks::WEB_WIDGETS;
        use crab_core::SignalType;
        use crab_core::SignalType::{Bool, Float, Int, String as Text};

        type Ports = &'static [(&'static str, SignalType)];
        let types: [(&str, Ports, Ports); 19] = [
            ("web_value", &[("in", Float)], &[]),
            ("web_label", &[], &[]),
            ("web_led", &[("in", Bool)], &[]),
            ("web_gauge", &[("in", Float)], &[]),
            ("web_tank", &[("in", Float)], &[]),
            ("web_chart", &[("in", Float)], &[]),
            ("web_button", &[("in", Bool)], &[("out", Bool)]),
            ("web_switch", &[("in", Bool)], &[("out", Bool)]),
            ("web_slider", &[("in", Float)], &[("out", Float)]),
            ("web_input", &[("in", Float)], &[("out", Float)]),
            ("web_select", &[("in", Float)], &[("out", Float)]),
            (
                "web_text_input",
                &[("write", Bool), ("in", Text)],
                &[("out", Text)],
            ),
            ("web_text", &[("in", Text)], &[]),
            ("web_logger", &[("in", Text)], &[]),
            ("web_icon", &[("in", Bool)], &[]),
            ("web_image", &[], &[]),
            ("web_shape", &[], &[]),
            ("web_clock", &[], &[]),
            (
                "web_net",
                &[],
                &[
                    ("ssid", Text),
                    ("password", Text),
                    ("dhcp", Bool),
                    ("ip", Text),
                    ("gateway", Text),
                    ("subnet", Text),
                    ("mode", Int),
                    ("changed", Bool),
                ],
            ),
        ];
        assert_eq!(types.map(|(kind, _, _)| kind), WEB_WIDGETS);

        let state = pump_state();
        let post = |url: &str, args: &Value| {
            let reply = route(
                &state,
                "POST",
                url,
                "application/json",
                args.to_string().as_bytes(),
            );
            let answer = json_of(&reply);
            assert_eq!(answer["ok"], true, "{url}: {answer}");
            (reply.changed, answer["result"].clone())
        };

        let mut dashboard_widgets = Vec::new();
        let mut commands = Vec::new();
        for (i, (kind, _, _)) in types.iter().enumerate() {
            let id = format!("test_web_{i}");
            let params = if matches!(*kind, "web_slider" | "web_input" | "web_gauge") {
                json!({"row": 1, "decimals": 2})
            } else {
                json!({"row": 1})
            };
            commands.push(json!({"name":"add_block","args":{"type":kind,"id":id,"params":params}}));
            dashboard_widgets.push(json!({"id":id, "type":kind, "placed":true}));
        }
        commands.push(
            json!({"name":"set_dashboard","args":{"dashboard":{"widgets":dashboard_widgets}}}),
        );
        assert!(post("/api/batch", &json!({"commands":commands})).0);

        for (i, (kind, expected_in, expected_out)) in types.iter().enumerate() {
            let id = format!("test_web_{i}");
            {
                let app = state.lock().unwrap();
                let choices = app.widget_choices(false).unwrap();
                assert!(choices.iter().any(|w| w.id == id && !w.placed), "{kind}");
                assert!(
                    !app.logic_view().unwrap().blocks.iter().any(|b| b.id == id),
                    "{kind}"
                );
            }
            // Decorations remain available in the web designer but need no logic input/output.
            if expected_in.is_empty() && expected_out.is_empty() {
                let app = state.lock().unwrap();
                let def = &app.library_data().get(kind).unwrap().def;
                assert!(def.inputs.is_empty() && def.outputs.is_empty(), "{kind}");
                continue;
            }
            let (_, result) = post(
                "/api/place_on_sheet",
                &json!({"id":id,"sheet":1,"x":20,"y":20}),
            );
            let view = state.lock().unwrap().logic_view().unwrap();
            let block = view.blocks.iter().find(|b| result["id"] == b.id).unwrap();
            let inputs: Vec<_> = block
                .inputs
                .iter()
                .map(|p| (p.name.as_str(), p.ty))
                .collect();
            let outputs: Vec<_> = block
                .outputs
                .iter()
                .map(|p| (p.name.as_str(), p.ty))
                .collect();
            assert_eq!(inputs.as_slice(), *expected_in, "{kind} inputs");
            assert_eq!(outputs.as_slice(), *expected_out, "{kind} outputs");
        }

        let (changed, designer) = post("/api/get_schema", &json!({}));
        assert!(!changed);
        assert_eq!(designer["dashboard"]["widgets"], json!(dashboard_widgets));
        let blocks = designer["logic"]["block"].as_array().unwrap();
        for (i, (kind, _, _)) in types.iter().enumerate() {
            let id = format!("test_web_{i}");
            let b = blocks.iter().find(|b| b["id"] == id).unwrap();
            assert_eq!(b["type"], *kind);
            if matches!(*kind, "web_slider" | "web_input" | "web_gauge") {
                assert_eq!(b["decimals"], 2);
            }
        }

        // This is the same batch the Dashboard sends after its Int selector changes.
        assert!(post("/api/batch", &json!({"commands":[{"name":"set_params","args":{"id":"test_web_5","params":{"integer":true}}}]})).0);
        let view = state.lock().unwrap().logic_view().unwrap();
        let charts: Vec<_> = view
            .blocks
            .iter()
            .filter(|b| b.kind == "web_chart")
            .collect();
        assert!(!charts.is_empty());
        assert!(charts
            .iter()
            .all(|b| b.inputs.len() == 1 && b.inputs[0].name == "in_i" && b.inputs[0].ty == Int));
        assert!(post("/api/batch", &json!({"commands":[{"name":"set_params","args":{"id":"test_web_5","params":{"integer":false}}}]})).0);
        let view = state.lock().unwrap().logic_view().unwrap();
        assert!(view
            .blocks
            .iter()
            .filter(|b| b.kind == "web_chart")
            .all(|b| b.inputs.len() == 1 && b.inputs[0].name == "in" && b.inputs[0].ty == Float));
    }

    #[test]
    fn graph_series_are_separate_logic_choices_with_independent_ports() {
        use crab_core::SignalType;
        let state = pump_state();
        let post = |url: &str, args: &Value| {
            let reply = route(
                &state,
                "POST",
                url,
                "application/json",
                args.to_string().as_bytes(),
            );
            let answer = json_of(&reply);
            assert_eq!(answer["ok"], true, "{url}: {answer}");
            answer["result"].clone()
        };
        let mut commands = Vec::new();
        let series = [
            ("graph", 1, 0, "in", SignalType::Float),
            ("graph_i", 2, 2, "in_i", SignalType::Int),
            ("graph_b", 3, 3, "in_b", SignalType::Bool),
            ("graph_f", 1, 4, "in", SignalType::Float),
        ];
        for (id, signal, index, _, _) in series {
            let owner = if index == 0 { "" } else { "graph" };
            commands.push(json!({"name":"add_block","args":{"type":"web_chart","id":id,"params":{"signal":signal,"row":if index==0 {1}else{0},"series_owner":owner,"series_index":index}}}));
        }
        commands.push(json!({"name":"set_dashboard","args":{"dashboard":{"widgets":[{"id":"graph","type":"trend","bind":{"value":"graph","value2":"graph_i","value3":"graph_b","value4":"graph_f"}}]}}}));
        post("/api/batch", &json!({"commands":commands}));
        for (id, _, _, port, ty) in series {
            assert!(state
                .lock()
                .unwrap()
                .widget_choices(false)
                .unwrap()
                .iter()
                .any(|w| w.id == id && !w.placed));
            let r = post(
                "/api/place_on_sheet",
                &json!({"id":id,"sheet":1,"x":20,"y":20}),
            );
            let view = state.lock().unwrap().logic_view().unwrap();
            let card = view.blocks.iter().find(|b| r["id"] == b.id).unwrap();
            assert_eq!(card.inputs.len(), 1);
            assert_eq!(card.inputs[0].name, port);
            assert_eq!(card.inputs[0].ty, ty);
        }
        post(
            "/api/batch",
            &json!({"commands":[{"name":"rename_block","args":{"id":"graph_b","new_id":"graph_bool"}},{"name":"remove_tag","args":{"id":"graph_i"}}]}),
        );
        let schema = post("/api/get_schema", &json!({}));
        let blocks = schema["logic"]["block"].as_array().unwrap();
        assert!(blocks
            .iter()
            .any(|b| b["id"] == "graph_bool" && b["series_owner"] == "graph"));
        assert!(!blocks
            .iter()
            .any(|b| b["id"] == "graph_i" || b["tag"] == "graph_i"));
    }

    #[test]
    fn chart_primary_promotion_preserves_linked_children_after_archive_reopen() {
        let state = pump_state();
        let post = |url: &str, args: &Value| {
            let answer = json_of(&route(
                &state,
                "POST",
                url,
                "application/json",
                args.to_string().as_bytes(),
            ));
            assert_eq!(answer["ok"], true, "{url}: {answer}");
            answer["result"].clone()
        };
        let mut commands = Vec::new();
        for (id, index) in [("chart_old", 0), ("chart_keep", 2), ("chart_third", 3)] {
            commands.push(json!({"name":"add_block","args":{"type":"web_chart","id":id,"params":{"signal":1,"row":if index==0 {1}else{0},"series_owner":if index==0 {""}else{"chart_old"},"series_index":index}}}));
        }
        post("/api/batch", &json!({"commands":commands}));
        let mut linked = Vec::new();
        for id in ["chart_old", "chart_keep", "chart_third"] {
            let copy = post(
                "/api/place_on_sheet",
                &json!({"id":id,"sheet":1,"x":400,"y":100}),
            );
            let target = format!("{}.in", copy["id"].as_str().unwrap());
            post("/api/connect", &json!({"from":"pressure.out","to":target}));
            linked.push(target);
        }
        // Match the dashboard bridge batch, including child rename before promotion.
        post(
            "/api/batch",
            &json!({"commands":[
                {"name":"rename_block","args":{"id":"chart_keep","new_id":"chart_promoted"}},
                {"name":"set_params","args":{"id":"chart_promoted","params":{"row":1,"series_owner":"","series_index":0}}},
                {"name":"set_params","args":{"id":"chart_third","params":{"series_owner":"chart_promoted"}}},
                {"name":"remove_tag","args":{"id":"chart_old"}},
                {"name":"set_dashboard","args":{"dashboard":{"widgets":[{"id":"chart_promoted","type":"trend","bind":{"value":"chart_promoted","value3":"chart_third"}}]}}}
            ]}),
        );
        {
            let mut app = state.lock().unwrap();
            let (name, bytes) = app.export_archive_bytes().unwrap();
            app.open_archive_bytes(&name, &bytes).unwrap();
        }
        let view = state.lock().unwrap().logic_view().unwrap();
        assert!(!view.links.iter().any(|l| l.to == linked[0]));
        assert!(view
            .links
            .iter()
            .any(|l| l.from == "pressure.out" && l.to == linked[1]));
        assert!(view
            .links
            .iter()
            .any(|l| l.from == "pressure.out" && l.to == linked[2]));
        let schema = post("/api/get_schema", &json!({}));
        let blocks = schema["logic"]["block"].as_array().unwrap();
        assert!(blocks.iter().any(|b| b["id"] == "chart_promoted"
            && b["series_owner"] == ""
            && b["series_index"] == 0));
        assert!(blocks
            .iter()
            .any(|b| b["id"] == "chart_third" && b["series_owner"] == "chart_promoted"));
        assert!(!blocks
            .iter()
            .any(|b| b["id"] == "chart_old" || b["tag"] == "chart_old"));
        assert_eq!(
            schema["dashboard"]["widgets"][0]["bind"],
            json!({"value":"chart_promoted","value3":"chart_third"})
        );
    }

    #[test]
    fn unknown_paths_and_methods_are_404() {
        let state = pump_state();
        assert_eq!(route(&state, "GET", "/nope", "", b"").status, 404);
        assert_eq!(
            route(&state, "POST", "/other", "application/json", b"").status,
            404
        );
        assert_eq!(route(&state, "DELETE", "/", "", b"").status, 404);
    }

    #[test]
    fn post_without_json_is_refused() {
        let state = pump_state();
        let reply = route(&state, "POST", "/api/get_schema", "text/plain", b"");
        assert_eq!(reply.status, 415);
    }

    #[test]
    fn post_without_project_says_so() {
        let state = Mutex::new(AppState::new());
        let reply = route(&state, "POST", "/api/get_schema", "application/json", b"");
        assert_eq!(reply.status, 200);
        assert_eq!(json_of(&reply)["ok"], false);
        assert_eq!(json_of(&reply)["error"], "Проект не открыт");
    }
}
