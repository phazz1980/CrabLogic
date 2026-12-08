//! One canvas under the sheets (specs/canvas-rules, task 4).

use std::path::PathBuf;

use crab_core::{Library, Project};
use crab_layout::{world, SHEET_STRIDE};

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn pump() -> (Project, Library) {
    let (lib, _) = Library::load(root().join("library")).unwrap();
    (Project::load(root().join("examples/pump")).unwrap(), lib)
}

#[test]
fn every_placed_block_is_a_box() {
    let (p, lib) = pump();
    let w = world(&p, &lib);
    assert_eq!(w.blocks.len(), p.layout.blocks.len());
    let ids: Vec<&str> = w.blocks.iter().map(|b| b.id.as_str()).collect();
    let mut sorted = ids.clone();
    sorted.sort_unstable();
    assert_eq!(ids, sorted, "boxes go in id order");
}

#[test]
fn sheets_lie_apart_on_one_canvas() {
    let (mut p, lib) = pump();
    p.layout.blocks.get_mut("pump").unwrap().sheet = 2;
    let w = world(&p, &lib);
    let pump = w.blocks.iter().find(|b| b.id == "pump").unwrap();
    let sensor = w.blocks.iter().find(|b| b.id == "sensor").unwrap();
    assert_eq!(pump.sheet, 2);
    assert_eq!(pump.rect.x, SHEET_STRIDE + p.layout.blocks["pump"].x);
    assert_eq!(sensor.rect.x, p.layout.blocks["sensor"].x);
    // A link between sheets is not routed on the canvas.
    assert!(w
        .nets
        .iter()
        .all(|n| n.from.block != "pump" && n.sinks.iter().all(|s| s.port.block != "pump")));
}

#[test]
fn ports_lie_on_the_edges_on_the_grid() {
    let (p, lib) = pump();
    let w = world(&p, &lib);
    for b in &w.blocks {
        assert!(!b.ports.is_empty(), "{} has ports", b.id);
        for port in &b.ports {
            let edge = if port.output {
                b.rect.x + b.rect.w
            } else {
                b.rect.x
            };
            assert_eq!(port.at.0, edge, "{}.{}", b.id, port.name);
            assert!(port.at.1 > b.rect.y && port.at.1 < b.rect.y + b.rect.h);
            assert_eq!(
                (port.at.1 - b.rect.y) % crab_layout::GRID,
                0,
                "{}.{}",
                b.id,
                port.name
            );
        }
    }
}

#[test]
fn one_net_per_output_with_its_inputs() {
    let (p, lib) = pump();
    let w = world(&p, &lib);
    assert_eq!(
        w.nets.iter().map(|n| n.sinks.len()).sum::<usize>(),
        p.logic.links.len()
    );
    for n in &w.nets {
        assert!(w.nets.iter().filter(|m| m.from == n.from).count() == 1);
    }
}

/// A parameter turned into an input is a port like any other.
#[test]
fn parameter_inputs_are_ports() {
    let (lib, _) = Library::load(root().join("library")).unwrap();
    let p = Project::load(root().join("examples/param_inputs")).unwrap();
    let w = world(&p, &lib);
    let port: crab_core::PortRef = "delay.time".parse().unwrap();
    assert!(w.port(&port, false).is_some());
}

#[test]
fn hostile_coordinates_do_not_overflow() {
    let (mut p, lib) = pump();
    for (i, pos) in p.layout.blocks.values_mut().enumerate() {
        pos.x = [i32::MAX, i32::MIN, 0][i % 3];
        pos.y = [i32::MIN, i32::MAX, 5][i % 3];
        pos.sheet = [u32::MAX, 2, 1][i % 3];
    }
    for (i, r) in p.layout.wires.values_mut().enumerate() {
        r.bend = Some([1e30, f32::NAN, -1e30][i % 3]);
    }
    let w = world(&p, &lib);
    let routes = crab_layout::route(&w);
    let _ = crab_layout::violations(&w, &routes);
    let ids: Vec<String> = p.layout.blocks.keys().cloned().collect();
    for id in ids {
        crab_layout::place_free(&mut p, &lib, &id);
    }
}
