//! Animation on the CPU: the [`AnimationPlayer`] (play, cross-fade, blend and stop clips, with
//! speed, pause, layers, loop modes, weights and fades) that writes an instance's local
//! transforms and morph weights, the channel sampling it uses (STEP, LINEAR with shortest-arc
//! rotations, CUBICSPLINE; a key cursor per channel), and the [`Pose`] of a model: node matrices
//! for node animation and joint matrices for skinning.

mod loop_mode;
mod player;
mod pose;
pub(crate) mod sampling;
mod state;

pub use loop_mode::AnimationLoopMode;
pub use player::{AnimationPlayer, PlayOptions};
pub(crate) use player::{PlayerData, PoseSource, PoseTarget};
pub(crate) use pose::pose_bounds;
pub use pose::Pose;
pub use state::AnimationState;
