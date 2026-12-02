//! The router for the canvas in the browser: JSON in, JSON out through linear memory.
//! Every buffer is a `Box<[u8]>`: the page frees what `alloc` gave and what a call returned.

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

use crate::{free_spot, route, violations, Routes, Violation, World};

#[no_mangle]
pub extern "C" fn alloc(len: usize) -> *mut u8 {
    Box::into_raw(vec![0u8; len].into_boxed_slice()).cast()
}

/// # Safety
/// `ptr` and `len` come from `alloc` or from the result of a call, freed once.
#[no_mangle]
pub unsafe extern "C" fn free(ptr: *mut u8, len: usize) {
    drop(Box::from_raw(std::ptr::slice_from_raw_parts_mut(ptr, len)));
}

fn input<T: DeserializeOwned>(ptr: *const u8, len: usize) -> Result<T, String> {
    // SAFETY: the page wrote `len` bytes at `ptr`, a buffer from `alloc`.
    let bytes = unsafe { std::slice::from_raw_parts(ptr, len) };
    serde_json::from_slice(bytes).map_err(|e| e.to_string())
}

/// JSON of the answer (or `{"error": …}`) as `ptr << 32 | len`.
fn output<T: Serialize>(answer: Result<T, String>) -> u64 {
    let json = match answer {
        Ok(v) => serde_json::to_vec(&v),
        Err(e) => serde_json::to_vec(&serde_json::json!({ "error": e })),
    }
    .unwrap_or_default()
    .into_boxed_slice();
    let len = json.len() as u64;
    let ptr = Box::into_raw(json).cast::<u8>() as usize as u64;
    (ptr << 32) | len
}

#[derive(Serialize)]
struct Laid {
    routes: Routes,
    violations: Vec<Violation>,
}

/// `World` → `{ routes, violations }`.
#[no_mangle]
pub extern "C" fn layout_json(ptr: *const u8, len: usize) -> u64 {
    output(input::<World>(ptr, len).map(|w| {
        let routes = route(&w);
        let violations = violations(&w, &routes);
        Laid { routes, violations }
    }))
}

#[derive(Deserialize)]
struct SpotAsk {
    world: World,
    id: String,
    want: (i32, i32),
}

/// `{ world, id, want: [x, y] }` → `[x, y]`.
#[no_mangle]
pub extern "C" fn free_spot_json(ptr: *const u8, len: usize) -> u64 {
    output(input::<SpotAsk>(ptr, len).map(|a| free_spot(&a.world, &a.id, a.want)))
}
