//! Single-pass stereo (MULTIVIEW, `wgpu::Features::MULTIVIEW`): both eyes drawn by ONE render
//! pass into a 2-layer eye texture, every draw recorded once and run by the GPU for each view.
//!
//! THE SHADER VARIANTS are made from the ordinary two-pass shaders by [`multiview_source`]: the
//! per-frame uniform block that a two-pass pipeline binds once per eye becomes an array of both
//! eyes' blocks (`frame` -> `frame_views: array<Frame, 2>`), every entry point takes
//! `@builtin(view_index)` and keeps it in a private `mv_view`, and each use of a field that
//! differs between the eyes (the view-projection, its inverse, the eye position; for glows the
//! view, the projection and the view-space lighting directions) reads `frame_views[mv_view]`;
//! every other field reads `frame_views[0]` (both blocks hold the same value), so no branch of a
//! fragment stage depends on the view index (uniform control flow stays provable for texture
//! sampling). Nothing else of a shader changes, so the two paths draw the same pixels.
//!
//! [`MultiviewMode`] is the setting; the scene decides per frame whether a frame CAN be drawn in
//! one pass (the device has the feature, nothing in the frame needs a per-eye capture) and the
//! caller draws it with [`crate::Scene::render_eyes`].

/// When the scene draws both eyes in one pass (multiview).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum MultiviewMode {
    /// Two passes, one per eye (the default: the drawing every caller of
    /// [`crate::Scene::render_eye`] / [`crate::Scene::draw_eye`] gets).
    #[default]
    Off,
    /// One pass for both eyes whenever the frame allows it (the device has
    /// `wgpu::Features::MULTIVIEW` and no water surface needs per-eye captures); two passes
    /// otherwise.
    On,
    /// The measured policy: one pass where it was measured faster on the development GPU, two
    /// otherwise (see [`crate::Scene::multiview_frame`] for the rule and the module documentation
    /// of `render::multiview` for the numbers).
    Auto,
}

/// The multiview variant of a WGSL source whose per-frame uniform block is the variable
/// `variable` (declared `var<uniform> variable: Type;`): see the module documentation. `per_eye`
/// names the block's fields that differ between the eyes. Panics when the source does not
/// declare the variable (a programming error caught by the unit tests).
pub(crate) fn multiview_source(source: &str, variable: &str, per_eye: &[&str]) -> String {
    let declaration = format!("var<uniform> {variable}: ");
    let at = source.find(&declaration).unwrap_or_else(|| panic!("the source declares `{declaration}`"));
    let type_start = at + declaration.len();
    let type_end = type_start + source[type_start..].find(';').expect("a declaration ends with ;");
    let type_name = source[type_start..type_end].trim().to_string();
    let views = format!("{variable}_views");
    let mut out = String::with_capacity(source.len() + 1024);
    out.push_str(&source[..at]);
    out.push_str(&format!("var<uniform> {views}: array<{type_name}, 2>;\nvar<private> mv_view: u32"));
    let rest = &source[type_end..];
    // Every `variable.field` (at an identifier boundary) reads the right element.
    let bytes = rest.as_bytes();
    let pattern = format!("{variable}.");
    let mut i = 0;
    let mut replaced = String::with_capacity(rest.len() + 1024);
    while i < rest.len() {
        if rest[i..].starts_with(&pattern) && (i == 0 || !(bytes[i - 1].is_ascii_alphanumeric() || bytes[i - 1] == b'_')) {
            let field_start = i + pattern.len();
            let field_len = rest[field_start..].find(|c: char| !(c.is_ascii_alphanumeric() || c == '_')).unwrap_or(rest.len() - field_start);
            let field = &rest[field_start..field_start + field_len];
            let index = if per_eye.contains(&field) { "mv_view" } else { "0" };
            replaced.push_str(&format!("{views}[{index}].{field}"));
            i = field_start + field_len;
            continue;
        }
        let c = rest[i..].chars().next().expect("in bounds");
        replaced.push(c);
        i += c.len_utf8();
    }
    out.push_str(&replaced);
    add_view_index(&out)
}

/// Every `@vertex` and `@fragment` entry point takes `@builtin(view_index) mv_index: u32` and
/// stores it in `mv_view` first.
fn add_view_index(source: &str) -> String {
    let mut out = String::with_capacity(source.len() + 512);
    let mut rest = source;
    loop {
        let next = ["@vertex", "@fragment"].iter().filter_map(|a| rest.find(a)).min();
        let Some(at) = next else {
            out.push_str(rest);
            return out;
        };
        let fn_at = at + rest[at..].find("fn ").expect("an entry point attribute is followed by fn");
        let open = fn_at + rest[fn_at..].find('(').expect("an entry point has parameters");
        // The matching parenthesis (attributes inside the parameters have their own).
        let mut depth = 0;
        let mut close = open;
        for (k, c) in rest[open..].char_indices() {
            match c {
                '(' => depth += 1,
                ')' => {
                    depth -= 1;
                    if depth == 0 {
                        close = open + k;
                        break;
                    }
                }
                _ => {}
            }
        }
        let body = close + rest[close..].find('{').expect("an entry point has a body");
        let empty = rest[open + 1..close].trim().is_empty();
        out.push_str(&rest[..open + 1]);
        out.push_str(if empty { "@builtin(view_index) mv_index: u32" } else { "@builtin(view_index) mv_index: u32, " });
        out.push_str(&rest[open + 1..body + 1]);
        out.push_str("\n    mv_view = mv_index;");
        rest = &rest[body + 1..];
    }
}

/// The per-eye fields of the model, ground, sky and skybox frame block.
pub(crate) const FRAME_PER_EYE: &[&str] = &["view_proj", "inverse_view_proj", "eye"];
/// The per-eye fields of the glow and particle globals.
pub(crate) const GLOW_PER_EYE: &[&str] = &["view", "projection", "ambient_up", "light_direction"];

/// The mask variant for one pass: each vertex carries its eye (z) and a vertex of the other eye
/// is moved outside the clip volume, so each view draws its own eye's triangles.
pub(crate) const MASK_SHADER_MULTIVIEW: &str = "@vertex fn vs_mask(@builtin(view_index) view: u32, @location(0) p: vec3<f32>) -> @builtin(position) vec4<f32> {\n    if (u32(p.z + 0.5) != view) { return vec4<f32>(2.0, 2.0, 2.0, 1.0); }\n    return vec4<f32>(p.xy, 0.0, 1.0);\n}\n@fragment fn fs_mask() -> @location(0) vec4<f32> { return vec4<f32>(0.0, 0.0, 0.0, 1.0); }\n";

/// The view mask of a pass or pipeline drawing both eyes (views 0 and 1).
pub(crate) fn both_views() -> Option<std::num::NonZeroU32> {
    std::num::NonZeroU32::new(0b11)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn validate(source: &str) {
        let module = naga::front::wgsl::parse_str(source).unwrap_or_else(|e| panic!("{}\n{source}", e.emit_to_string(source)));
        naga::valid::Validator::new(naga::valid::ValidationFlags::all(), naga::valid::Capabilities::all()).validate(&module).unwrap_or_else(|e| panic!("{e:?}"));
    }

    #[test]
    fn the_block_becomes_an_array_and_only_per_eye_fields_follow_the_view() {
        let source = "struct F { view_proj: mat4x4<f32>, fog: vec4<f32> };\n@group(0) @binding(0) var<uniform> frame: F;\nfn f() -> vec4<f32> { return frame.fog; }\n@vertex\nfn vs(@location(0) p: vec3<f32>) -> @builtin(position) vec4<f32> {\n    return frame.view_proj * vec4<f32>(p, 1.0) + f() * 0.0;\n}\n@fragment fn fs() -> @location(0) vec4<f32> { return frame.fog; }\n";
        let mv = multiview_source(source, "frame", &["view_proj"]);
        assert!(mv.contains("var<uniform> frame_views: array<F, 2>;"));
        assert!(mv.contains("frame_views[mv_view].view_proj") && mv.contains("frame_views[0].fog"));
        assert!(mv.contains("fn vs(@builtin(view_index) mv_index: u32, @location(0) p"));
        assert!(mv.contains("fn fs(@builtin(view_index) mv_index: u32)"));
        assert_eq!(mv.matches("mv_view = mv_index;").count(), 2);
        validate(&mv);
        validate(MASK_SHADER_MULTIVIEW);
    }

    #[test]
    fn every_shader_has_a_valid_multiview_variant() {
        use crate::render::gpu::{GROUND_VARIANTS, SKYBOX_SHADER, Variant, ground_source, shader_source};
        for bits in 0..GROUND_VARIANTS {
            validate(&multiview_source(&ground_source(bits), "frame", FRAME_PER_EYE));
        }
        validate(&multiview_source(SKYBOX_SHADER, "frame", FRAME_PER_EYE));
        for bits in 0..8 {
            validate(&multiview_source(&crate::meshes::renderer::mesh_shader_source(bits & 1 != 0, bits & 2 != 0, bits & 4 != 0), "frame", FRAME_PER_EYE));
        }
        validate(&multiview_source(include_str!("../effects/glow.wgsl"), "globals", GLOW_PER_EYE));
        // Every model variant flag on and off once, and all together.
        let all = Variant { skinned: true, mask: true, a2c: true, blend: false, double_sided: true, foliage: true, normal_map: true, unlit: false, prepassed: false, slot_uv: true, uv1: true, morphed: true, local_lights: true, shadows: true, image_light: true, tone: 2, dither: true };
        let mut variants = vec![Variant::default(), all, Variant { blend: true, mask: false, a2c: false, ..all }, Variant { unlit: true, ..Variant::default() }, Variant { prepassed: true, ..all }];
        for tone in 0..7 {
            variants.push(Variant { tone, ..Variant::default() });
        }
        for v in variants {
            validate(&multiview_source(&shader_source(&v), "frame", FRAME_PER_EYE));
        }
    }
}
