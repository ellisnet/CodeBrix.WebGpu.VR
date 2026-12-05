//! The tracker over the harder simulated scenes ([`codebrix_hmd_constellation::sim_scenes`]): the
//! search inline against the fast path with the search behind
//! the frames (its result handed back as many frames later as it took).

use codebrix_hmd_constellation::sim_scenes::{self, PHASES, SceneConfig};
use codebrix_hmd_constellation::tracker::{SearchMode, TrackerConfig};
use codebrix_hmd_constellation::SearchConfig;

fn short_config() -> TrackerConfig {
    TrackerConfig { search: SearchConfig::short_exposure(), ..TrackerConfig::default() }
}

#[test]
fn the_scene_phases_inline_and_behind_the_frames() {
    let config = SceneConfig::default();
    let mut results = Vec::new();
    for mode in [SearchMode::Inline, SearchMode::Deferred] {
        let out = sim_scenes::run_scene(&config, short_config(), mode);
        eprintln!("--- {mode:?} ---");
        for line in sim_scenes::describe(&out) {
            eprintln!("{line}");
        }
        results.push(out);
    }
    let deferred = &results[1];
    for (p, row) in deferred.phases.iter().enumerate() {
        for (c, f) in row.iter().enumerate() {
            // Never a wrong position shown for long: at most a few frames per phase.
            assert!(f.wrong <= 6, "{} {c}: {} wrong frames", PHASES[p], f.wrong);
        }
    }
    // Still hands in front: tracked nearly always, with sub-millimetre jitter.
    for (c, f) in deferred.phases[0].iter().enumerate() {
        assert!(f.tracked_in_view as f64 >= 0.97 * f.in_view as f64, "still {c}: {f:?}");
        assert!(f.jitter < 1e-3, "still {c}: jitter {}", f.jitter);
    }
    // A full search never delays a frame: the fast path stays cheap.
    assert!(deferred.frame_cost.1 < results[0].frame_cost.1, "{:?} vs {:?}", deferred.frame_cost, results[0].frame_cost);
}
