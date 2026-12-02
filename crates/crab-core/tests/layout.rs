//! Block coordinates in `layout.toml` are whole pixels (specs/canvas-rules).

use crab_core::Layout;

#[test]
fn reads_float_coords_rounded() {
    let layout: Layout = toml::from_str(
        "[block.a]\nsheet = 1\nx = 40.5\ny = -0.5\n\n[block.b]\nsheet = 2\nx = 30\ny = 19.4\n",
    )
    .unwrap();
    let a = layout.blocks["a"];
    assert_eq!((a.x, a.y), (41, -1));
    let b = layout.blocks["b"];
    assert_eq!((b.sheet, b.x, b.y), (2, 30, 19));
}

#[test]
fn writes_int_coords() {
    let layout: Layout = toml::from_str("[block.a]\nsheet = 1\nx = 40.0\ny = 80\n").unwrap();
    let text = toml::to_string(&layout).unwrap();
    assert!(text.contains("x = 40\n"), "{text}");
    assert!(text.contains("y = 80\n"), "{text}");
    assert!(!text.contains("40.0"), "{text}");
}
