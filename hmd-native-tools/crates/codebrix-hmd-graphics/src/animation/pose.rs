//! [`Pose`]: one moment of a model's node hierarchy - every node's local transform and its
//! model-space matrix - and the joint matrices of a skin in that pose.

use glam::{Mat4, Quat, Vec3};

use crate::bounds::Aabb;
use crate::data::{AnimationPath, ModelAnimation, ModelData, NodeTransform};

/// A pose of a model: each node's local transform and model-space matrix (index = glTF node).
#[derive(Clone, Debug, PartialEq)]
pub struct Pose {
    /// Local transforms (translation, rotation, scale).
    pub local: Vec<NodeTransform>,
    /// Model-space matrices (parent chain applied).
    pub world: Vec<Mat4>,
}

impl Pose {
    /// The rest pose of a model, with its model-space matrices.
    pub(crate) fn rest(model: &ModelData) -> Pose {
        let mut pose = Pose { local: model.nodes.iter().map(|n| n.default_transform).collect(), world: vec![Mat4::IDENTITY; model.nodes.len()] };
        pose.update_world(model);
        pose
    }

    /// Sets every node's local transform from `locals` (a player's pose; nodes beyond its length
    /// keep their rest transform) and recomputes the model-space matrices.
    pub(crate) fn set_locals(&mut self, model: &ModelData, locals: &[NodeTransform]) {
        self.reset(model);
        for (target, source) in self.local.iter_mut().zip(locals) {
            *target = *source;
        }
        self.update_world(model);
    }

    /// Puts every node back at its rest transform (the world matrices are not updated).
    pub(crate) fn reset(&mut self, model: &ModelData) {
        self.local.clear();
        self.local.extend(model.nodes.iter().map(|n| n.default_transform));
        self.world.resize(model.nodes.len(), Mat4::IDENTITY);
    }

    /// Sets the local transforms the clip drives at `time` (the time is used as given; morph
    /// weights are not applied here). Used to find the bounds a model reaches over its clips;
    /// playback goes through the [`AnimationPlayer`](crate::AnimationPlayer).
    pub(crate) fn apply_clip(&mut self, model: &ModelData, clip: &ModelAnimation, time: f32) {
        let mut value = [0.0f32; 4];
        for channel in &clip.channels {
            let Some(local) = self.local.get_mut(channel.node) else {
                continue;
            };
            if model.nodes[channel.node].has_fixed_matrix {
                continue;
            }
            let mut cursor = 0;
            match channel.path {
                AnimationPath::Translation => {
                    super::sampling::sample(channel, time, &mut cursor, &mut value);
                    local.translation = Vec3::new(value[0], value[1], value[2]);
                }
                AnimationPath::Scale => {
                    super::sampling::sample(channel, time, &mut cursor, &mut value);
                    local.scale = Vec3::new(value[0], value[1], value[2]);
                }
                AnimationPath::Rotation => {
                    super::sampling::sample(channel, time, &mut cursor, &mut value);
                    local.rotation = Quat::from_xyzw(value[0], value[1], value[2], value[3]).normalize();
                }
                AnimationPath::Weights => {}
            }
        }
    }

    /// Recomputes the model-space matrices from the local transforms.
    pub(crate) fn update_world(&mut self, model: &ModelData) {
        let mut stack: Vec<(usize, Mat4)> = Vec::with_capacity(16);
        let mut visited = vec![false; model.nodes.len()];
        let roots = model.root_nodes.iter().copied().chain(model.nodes.iter().filter(|n| n.parent.is_none()).map(|n| n.index));
        for root in roots {
            if root >= model.nodes.len() || visited[root] {
                continue;
            }
            stack.push((root, Mat4::IDENTITY));
            while let Some((index, parent)) = stack.pop() {
                if visited[index] {
                    continue;
                }
                visited[index] = true;
                let node = &model.nodes[index];
                let local = if node.has_fixed_matrix { node.local_matrix } else { self.local[index].to_matrix() };
                let world = parent * local;
                self.world[index] = world;
                for child in &node.children {
                    stack.push((*child, world));
                }
            }
        }
    }

    /// The joint matrices of skin `skin` (model space: joint matrix times inverse bind matrix),
    /// written to `out` (cleared first).
    pub fn joint_matrices(&self, model: &ModelData, skin: usize, out: &mut Vec<Mat4>) {
        out.clear();
        let Some(skin) = model.skins.get(skin) else {
            return;
        };
        for (joint, inverse_bind) in skin.joints.iter().zip(&skin.inverse_bind_matrices) {
            out.push(self.world.get(*joint).copied().unwrap_or(Mat4::IDENTITY) * *inverse_bind);
        }
    }
}

/// The model-space bounds of every in-scene mesh node in a pose. A skinned primitive's
/// vertices are boxed per joint they depend on, and the boxes moved by the joints' matrices.
pub(crate) fn pose_bounds(model: &ModelData, pose: &Pose) -> Aabb {
    let mut bounds = Aabb::EMPTY;
    let mut joints = Vec::new();
    for node in model.nodes.iter().filter(|n| n.in_scene) {
        let Some(mesh) = node.mesh.and_then(|m| model.meshes.get(m)) else {
            continue;
        };
        let skin = node.skin.filter(|s| *s < model.skins.len());
        for primitive in &mesh.primitives {
            match (skin, primitive.skin_base_vertex) {
                (Some(skin), Some(skin_base)) => {
                    pose.joint_matrices(model, skin, &mut joints);
                    let mut boxes = vec![Aabb::EMPTY; joints.len()];
                    for v in 0..primitive.vertex_count as usize {
                        let position = model.vertices[primitive.base_vertex as usize + v].position;
                        let skin_vertex = &model.skin_vertices[skin_base as usize + v];
                        for k in 0..4 {
                            let joint = skin_vertex.joints[k] as usize;
                            if skin_vertex.weights[k] > 0.0 && joint < boxes.len() {
                                boxes[joint] = boxes[joint].including(position);
                            }
                        }
                    }
                    for (joint_box, matrix) in boxes.iter().zip(&joints) {
                        bounds = bounds.union(&joint_box.transformed(matrix));
                    }
                }
                _ => {
                    let local = Aabb::new(primitive.bounds_min, primitive.bounds_max);
                    bounds = bounds.union(&local.transformed(&pose.world[node.index]));
                }
            }
        }
    }
    bounds
}
