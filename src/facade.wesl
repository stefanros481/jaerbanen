// Gives walls and roofs their structure. The alpha of the vertices says what they are made of.
// The texture has brick in red, timber in green, roof tiles in blue and patches in alpha; all
// of them average to 0.5, which changes nothing, so colours stay as they are in the distance.

import bevy_pbr::render::{
    pbr_functions::alpha_discard,
    pbr_fragment::pbr_input_from_standard_material,
};

@if(PREPASS_PIPELINE)
import bevy_pbr::{
    prepass::io::{VertexOutput, FragmentOutput},
    deferred::functions::deferred_output,
};
@else
import bevy_pbr::render::{
    forward_io::{VertexOutput, FragmentOutput},
    pbr_functions::{apply_pbr_lighting, main_pass_post_lighting_processing},
};

@group(constants::MATERIAL_BIND_GROUP) @binding(100) var detail: texture_2d<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(101) var detail_sampler: sampler;

// Side of the texture on the wall, and of its patches when seen from further away (m).
const NEAR: f32 = 1.92;
const WIDE: f32 = 13.7;

@fragment
fn fragment(in: VertexOutput, @builtin(front_facing) is_front: bool) -> FragmentOutput {
    var pbr_input = pbr_input_from_standard_material(in, is_front);

    // Metres along the surface, level and downwards: windows differ in width, bricks do not.
    let n = normalize(in.world_normal);
    let is_level = abs(n.y) > 0.999;
    let across = select(normalize(vec3(n.z, 0.0001, -n.x)), vec3(1.0, 0.0, 0.0), is_level);
    let down = cross(across, n);
    let p = vec2(dot(in.world_position.xyz, across), dot(in.world_position.xyz, down));
    let near = textureSample(detail, detail_sampler, p / NEAR) * 2.0 - 1.0;
    let wide = textureSample(detail, detail_sampler, p / WIDE).a * 2.0 - 1.0;

    // As in `Surface::alpha`.
    let kind = i32(round(in.color.a * 5.0));
    var structure = 0.18 * near.a + 0.16 * wide;
    if (kind == 4) {
        structure = 0.75 * near.r + 0.12 * wide;
    } else if (kind == 3) {
        structure = 0.80 * near.g + 0.10 * wide;
    } else if (kind == 2) {
        structure = 0.85 * near.b + 0.18 * wide;
    } else if (kind == 1) {
        structure = 0.30 * near.a + 0.35 * wide;
    }

    // Only on the wall: the texture is white there, and darker on windows and their frames.
    let window = pbr_input.material.base_color.rgb / max(in.color.rgb, vec3(0.001));
    let bare = saturate((window.g - 0.62) / 0.38);
    let colour = pbr_input.material.base_color.rgb * (1.0 + structure * bare);
    pbr_input.material.base_color = alpha_discard(
        pbr_input.material.flags,
        pbr_input.material.alpha_cutoff,
        vec4(colour, 1.0),
    );

@if(PREPASS_PIPELINE)
    let out = deferred_output(in, pbr_input);
@if(!PREPASS_PIPELINE)
    var out: FragmentOutput;
@if(!PREPASS_PIPELINE)
    out.color = apply_pbr_lighting(pbr_input);
@if(!PREPASS_PIPELINE)
    out.color = main_pass_post_lighting_processing(pbr_input, out.color);
    return out;
}
