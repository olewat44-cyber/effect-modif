//! Lightweight timing counters for the 3D Studio preview, with no extra dependency.
//!
//! One preview writes a [`Stats`] value: the engine's `studio.preview` fills the scene-evaluation
//! and camera phases, the rasteriser fills its own, and the editor window reads the whole thing
//! after the render. The cost is a handful of `Instant::now()` calls per frame (nanoseconds each),
//! never per pixel: shading stays inside `raster_us`, so a per-sample timer would distort what it
//! measures.

use std::sync::Mutex;

/// Where one preview's CPU time went, in milliseconds.
#[derive(Clone, Copy, Debug, Default)]
pub struct Stats {
    /// Comp/layer lookup, parameter evaluation and scene parse.
    pub eval_us: f64,
    /// The editor or composition camera, and the screen mapping.
    pub camera_us: f64,
    /// World matrices, mesh cache lookups, frustum culling and vertex transforms.
    pub setup_us: f64,
    /// Near-plane clipping, triangle rasterisation, depth test and shading.
    pub raster_us: f64,
    /// The editor's grid.
    pub grid_us: f64,
    /// Sample resolve, background, sRGB encode and premultiply.
    pub resolve_us: f64,
    /// Triangles submitted to the rasteriser.
    pub triangles: u32,
    /// Samples shaded (the depth-tested ones).
    pub samples: u32,
    /// Objects drawn (after culling).
    pub objects: u32,
}

impl Stats {
    const ZERO: Stats =
        Stats { eval_us: 0.0, camera_us: 0.0, setup_us: 0.0, raster_us: 0.0, grid_us: 0.0, resolve_us: 0.0, triangles: 0, samples: 0, objects: 0 };
}

static LAST: Mutex<Stats> = Mutex::new(Stats::ZERO);

/// Publish one preview's timings (the rasteriser and the engine command both write here).
pub fn store(s: Stats) {
    if let Ok(mut last) = LAST.lock() {
        *last = s;
    }
}

/// The timings of the most recent preview.
pub fn last() -> Stats {
    LAST.lock().map(|s| *s).unwrap_or(Stats::ZERO)
}

/// Milliseconds between two instants.
pub fn ms(start: std::time::Instant) -> f64 {
    start.elapsed().as_secs_f64() * 1000.0
}
