//! Blob identity from frame to frame, and the LED labels the blobs carry.
//!
//! Each camera's blobs are matched to the previous frame's by their predicted places
//! (last place plus last motion), nearest pairs first, within [`BlobTrackConfig::gate_px`].
//! A blob that continues one keeps its identity number and its label: which LED of which
//! controller it was found to be. Labels come from poses the tracker's filter accepted
//! or a candidate filter took (every matched blob is labelled, a controller's labels
//! not matched again are dropped) and from the search
//! running behind the frames ([`crate::tracker`]): its result names the blobs of an older
//! frame, and the identities carry the labels to the newest one. A label expires after
//! [`BlobTrackConfig::max_label_age`] frames without being confirmed, and a blob whose
//! match was ambiguous (two candidates nearly as close) loses its label: wrong labels
//! cost more than missing ones.
//!
//! [`crate::tracker::ConstellationTracker`] owns one [`BlobTracker`] for all cameras and
//! updates it first thing for every frame set; its fast path
//! ([`crate::tracker::SearchMode::Deferred`]) fits a controller to the blobs still
//! labelled as its LEDs before anything else is tried.
//!
//! The prediction is per frame, not per unit of time: the controller frames come 11.1 ms
//! and then 22.2 ms apart (two in each 33.3 ms cycle), and the gate absorbs the
//! difference.
//!
//! The idea follows the blob tracking of the open constellation trackers (OpenHMD's
//! and Monado's blobwatch, which give every blob an identity and velocity so that
//! labels found by a slow search can be applied frames later), as described to this
//! project (THIRD-PARTY-NOTICES.txt 1.19); this is a new implementation, those files
//! were not read for it and no code was taken. The settings ([`BlobTrackConfig`]) were
//! CHOSEN, not taken from them (Monado's gate is reported as 50 px).

use glam::DVec2;

use crate::blobs::Blob;

/// Settings of a [`BlobTracker`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BlobTrackConfig {
    /// Largest distance between a blob and the predicted place of the one it continues,
    /// pixels (chosen, 30: with the cameras at 90 frames per second there are 60
    /// controller frames per second, and a hand at 2 m/s half a metre away moves about
    /// 15 to 20 pixels from one to the next on average, at the Odyssey cameras' roughly
    /// 270 pixels per radian near the centre).
    pub gate_px: f64,
    /// A match is ambiguous (the label is dropped) when another candidate is within
    /// this factor of the best distance (or within 1.5 pixels, whichever is more) and
    /// within the gate (chosen, 1.5).
    pub ambiguity_ratio: f64,
    /// Frames a label survives without being confirmed (chosen, 30: half a second of
    /// controller frames).
    pub max_label_age: u32,
    /// Weight of the newest motion in the blob's velocity (0 to 1; chosen, 0.6).
    pub velocity_gain: f64,
}

impl Default for BlobTrackConfig {
    fn default() -> Self {
        Self { gate_px: 30.0, ambiguity_ratio: 1.5, max_label_age: 30, velocity_gain: 0.6 }
    }
}

/// What a blob was found to be.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BlobLabel {
    /// Controller index.
    pub controller: usize,
    /// LED index.
    pub led: usize,
    /// Frames since the label was set or last confirmed.
    pub age: u32,
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct Tracked {
    id: u64,
    centre: DVec2,
    velocity: DVec2,
    label: Option<BlobLabel>,
}

/// Blob identities and labels of every camera (see the module documentation).
#[derive(Debug, Clone)]
pub struct BlobTracker {
    config: BlobTrackConfig,
    cameras: Vec<Vec<Tracked>>,
    next_id: u64,
    /// Blobs continued and matches found ambiguous since creation (for statistics).
    continued: u64,
    ambiguous: u64,
}

impl BlobTracker {
    /// A tracker for `cameras` cameras.
    pub fn new(cameras: usize, config: BlobTrackConfig) -> Self {
        Self { config, cameras: vec![Vec::new(); cameras], next_id: 1, continued: 0, ambiguous: 0 }
    }

    /// Takes the next frame's blobs (per camera, in the order the caller keeps them);
    /// returns their identity numbers in that order.
    pub fn update(&mut self, blobs: &[Vec<Blob>]) -> Vec<Vec<u64>> {
        if self.cameras.len() < blobs.len() {
            self.cameras.resize(blobs.len(), Vec::new());
        }
        let mut ids = Vec::with_capacity(blobs.len());
        for (c, list) in blobs.iter().enumerate() {
            let previous = std::mem::take(&mut self.cameras[c]);
            // Candidate pairs within the gate, nearest first.
            let mut pairs: Vec<(f64, usize, usize)> = Vec::new();
            for (n, b) in list.iter().enumerate() {
                for (o, p) in previous.iter().enumerate() {
                    let d = (b.centre - (p.centre + p.velocity)).length();
                    if d <= self.config.gate_px {
                        pairs.push((d, n, o));
                    }
                }
            }
            pairs.sort_by(|a, b| a.0.total_cmp(&b.0));
            let mut new_of_old = vec![None; previous.len()];
            let mut old_of_new: Vec<Option<(usize, f64)>> = vec![None; list.len()];
            for &(d, n, o) in &pairs {
                if old_of_new[n].is_none() && new_of_old[o].is_none() {
                    old_of_new[n] = Some((o, d));
                    new_of_old[o] = Some(n);
                }
            }
            let mut current = Vec::with_capacity(list.len());
            let mut camera_ids = Vec::with_capacity(list.len());
            for (n, b) in list.iter().enumerate() {
                let t = match old_of_new[n] {
                    Some((o, d)) => {
                        let p = previous[o];
                        // Ambiguous: another old blob or another new blob nearly as close.
                        let limit = (d * self.config.ambiguity_ratio).max(1.5);
                        let rival = pairs.iter().any(|&(d2, n2, o2)| d2 <= limit && ((n2 == n && o2 != o) || (o2 == o && n2 != n)));
                        self.continued += 1;
                        let mut label = p.label.map(|l| BlobLabel { age: l.age + 1, ..l }).filter(|l| l.age <= self.config.max_label_age);
                        if rival {
                            self.ambiguous += 1;
                            label = None;
                        }
                        let motion = b.centre - p.centre;
                        let velocity = p.velocity + (motion - p.velocity) * self.config.velocity_gain;
                        Tracked { id: p.id, centre: b.centre, velocity, label }
                    }
                    None => {
                        let id = self.next_id;
                        self.next_id += 1;
                        Tracked { id, centre: b.centre, velocity: DVec2::ZERO, label: None }
                    }
                };
                camera_ids.push(t.id);
                current.push(t);
            }
            self.cameras[c] = current;
            ids.push(camera_ids);
        }
        for c in blobs.len()..self.cameras.len() {
            self.cameras[c].clear();
        }
        ids
    }

    /// The label of blob `index` of camera `camera` in the newest frame.
    pub fn label(&self, camera: usize, index: usize) -> Option<BlobLabel> {
        self.cameras.get(camera)?.get(index)?.label
    }

    /// The newest frame's index of the blob with identity `id` in camera `camera`.
    pub fn index_of(&self, camera: usize, id: u64) -> Option<usize> {
        self.cameras.get(camera)?.iter().position(|t| t.id == id)
    }

    /// Labels the given blobs of the newest frame (camera, index, LED) as controller
    /// `controller`'s; with `replace`, that controller's other labels are dropped
    /// (an accepted pose explains all of them). A blob labelled for the other
    /// controller is relabelled.
    pub fn set_labels(&mut self, controller: usize, labels: &[(usize, usize, usize)], replace: bool) {
        if replace {
            self.clear_labels(controller);
        }
        for &(camera, index, led) in labels {
            if let Some(t) = self.cameras.get_mut(camera).and_then(|c| c.get_mut(index)) {
                t.label = Some(BlobLabel { controller, led, age: 0 });
            }
        }
    }

    /// Drops every label of controller `controller`.
    pub fn clear_labels(&mut self, controller: usize) {
        for c in &mut self.cameras {
            for t in c.iter_mut() {
                if t.label.is_some_and(|l| l.controller == controller) {
                    t.label = None;
                }
            }
        }
    }

    /// The newest frame's blobs labelled for controller `controller`: (camera, index,
    /// LED), one blob per camera and LED (the youngest label wins).
    pub fn labelled(&self, controller: usize) -> Vec<(usize, usize, usize)> {
        let mut out: Vec<(usize, usize, usize, u32)> = Vec::new();
        for (c, list) in self.cameras.iter().enumerate() {
            for (i, t) in list.iter().enumerate() {
                if let Some(l) = t.label.filter(|l| l.controller == controller) {
                    match out.iter_mut().find(|o| o.0 == c && o.2 == l.led) {
                        Some(o) if o.3 > l.age => *o = (c, i, l.led, l.age),
                        Some(_) => {}
                        None => out.push((c, i, l.led, l.age)),
                    }
                }
            }
        }
        out.into_iter().map(|(c, i, led, _)| (c, i, led)).collect()
    }

    /// Blobs continued and matches found ambiguous so far.
    pub fn counts(&self) -> (u64, u64) {
        (self.continued, self.ambiguous)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn blob(x: f64, y: f64) -> Blob {
        Blob { centre: DVec2::new(x, y), peak: 200, background: 5.0, pixels: 6, energy: 500.0, elongation: 1.0, radius: 1.0 }
    }

    #[test]
    fn identities_and_labels_follow_moving_blobs() {
        let mut t = BlobTracker::new(1, BlobTrackConfig::default());
        // Three blobs moving right by 8 px per frame, 30 px apart.
        let frame = |k: f64| vec![vec![blob(100.0 + 8.0 * k, 50.0), blob(130.0 + 8.0 * k, 50.0), blob(160.0 + 8.0 * k, 60.0)]];
        let first = t.update(&frame(0.0));
        t.set_labels(0, &[(0, 0, 5), (0, 2, 7)], true);
        let mut ids = first.clone();
        for k in 1..10 {
            let mut f = frame(k as f64);
            // Shuffled order each frame.
            f[0].rotate_left(k % 3);
            ids = t.update(&f);
            let labelled = t.labelled(0);
            assert_eq!(labelled.len(), 2, "frame {k}: {labelled:?}");
            for (c, i, led) in labelled {
                let x = f[c][i].centre.x - 8.0 * k as f64;
                assert_eq!((x.round() as i64, led), if led == 5 { (100, 5) } else { (160, 7) });
            }
        }
        // The same three identities throughout.
        let mut a = first[0].clone();
        let mut b = ids[0].clone();
        a.sort();
        b.sort();
        assert_eq!(a, b);
        // A new blob between two (ambiguous for neither, it is new); labels age out.
        let mut t2 = BlobTracker::new(1, BlobTrackConfig { max_label_age: 3, ..Default::default() });
        t2.update(&frame(0.0));
        t2.set_labels(1, &[(0, 1, 3)], false);
        for k in 1..6 {
            t2.update(&frame(k as f64));
        }
        assert!(t2.labelled(1).is_empty());
    }

    #[test]
    fn crossing_blobs_lose_their_labels() {
        let mut t = BlobTracker::new(1, BlobTrackConfig::default());
        t.update(&[vec![blob(100.0, 50.0), blob(110.0, 50.0)]]);
        t.set_labels(0, &[(0, 0, 1), (0, 1, 2)], true);
        // Both jump to nearly the same place between them: ambiguous.
        t.update(&[vec![blob(105.0, 50.0), blob(105.5, 50.5)]]);
        assert!(t.labelled(0).is_empty(), "{:?}", t.labelled(0));
        assert!(t.counts().1 >= 1);
    }
}
