//! Performance presets: one command applies a set of existing settings tuned for a class of
//! hardware (Settings ▸ Memory & CPU ▸ Optimize for Low-End Hardware, or `prefs.preset`).
//!
//! A preset only writes settings that already exist and already change behaviour; it never
//! touches Recent lists, labels, themes, keyboard shortcuts or the scripting permissions, so
//! unrelated preferences survive. Everything it writes can be set back by hand, and
//! Settings ▸ Startup & Repair ▸ Reset Settings returns the defaults.

use super::{Value, json};

/// The presets [`values`] answers to, with their settings-page title.
pub const PRESETS: &[(&str, &str)] = &[("lowEnd", "Low-End Hardware")];

/// Settings the Low-End Hardware preset writes, for `installed` bytes of RAM (`None`: unknown).
///
/// The values keep EffectCraft inside a machine with two cores and 8 GB: the caches give way to
/// Windows and other applications, previews render in draft, the interface does less work, and
/// the GPU renders one frame at a time in the memory it shares with the system. Final renders
/// are not affected: they read their own renderer choice and quality.
pub fn values(name: &str, installed: Option<u64>) -> Option<Vec<(&'static str, Value)>> {
    match name {
        "lowEnd" => Some(low_end(installed)),
        _ => None,
    }
}

/// RAM left for other applications on a low-end machine: 3 GB of 8 GB or less, 4 GB of 16, else
/// the default 6 GB.
fn reserved_gb(installed: Option<u64>) -> u64 {
    match installed.map(|t| t >> 30) {
        Some(gb) if gb <= 10 => 3,
        Some(gb) if gb <= 18 => 4,
        _ => 6,
    }
}

fn low_end(installed: Option<u64>) -> Vec<(&'static str, Value)> {
    vec![
        // Memory: leave room for Windows and other applications, and shrink the caches when the
        // system is low, so the machine does not swap.
        ("memory.ramReservedGb", json!(reserved_gb(installed))),
        ("memory.reduceCacheWhenLow", json!(true)),
        // The GPU shares the system's RAM: one frame at a time keeps its memory in check.
        ("memory.gpuFramesInFlight", json!("1")),
        // Previews: draft playback with adaptive resolution, so playback stays near real time.
        ("previews.adaptivePlayback", json!(true)),
        ("previews.adaptiveResolutionLimit", json!("1/8")),
        ("previews.fastPreviews", json!(true)),
        ("previews.zoomQuality", json!("faster")),
        // No work while the user is not looking: idle frame caching wakes the CPU and the disk.
        ("previews.cacheFramesWhenIdle", json!(false)),
        // Less work for the integrated GPU and the two cores in the interface itself.
        ("composition.hardwareAcceleratePanels", json!(false)),
        // Fewer undo levels: each one holds a copy of the affected data.
        ("general.undoLevels", json!(16)),
        // A smaller disk cache: less HDD activity, and the free space stays available.
        ("disk.diskCacheMaxGb", json!(10)),
    ]
}
