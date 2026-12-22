// Gives the vertex-coloured terrain its structure. The red channel of the texture is grass,
// green is bare rock and blue is broad patches; all of them average to 0.5, which changes
// nothing, so the ground keeps its colour in the distance.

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

// The texture at a scale of `tile` metres, turned by an angle, from -1 to 1.
fn at_scale(p: vec2<f32>, tile: f32, turn: vec2<f32>) -> vec3<f32> {
    let q = vec2(p.x * turn.x - p.y * turn.y, p.x * turn.y + p.y * turn.x);
    return textureSample(detail, detail_sampler, q / tile).rgb * 2.0 - 1.0;
}

@fragment
fn fragment(in: VertexOutput, @builtin(front_facing) is_front: bool) -> FragmentOutput {
    var pbr_input = pbr_input_from_standard_material(in, is_front);

    // Scales and angles that do not line up, so that no repeat is seen.
    let p = in.world_position.xz;
    let near = at_scale(p, 4.0, vec2(1.0, 0.0));
    let wide = at_scale(p, 23.0, vec2(0.8, 0.6));
    let broad = at_scale(p, 170.0, vec2(0.28, 0.96)).b * 0.6 + wide.b * 0.4;

    // The vertex alpha says how much of the ground is grass.
    let grassy = saturate(in.color.a);
    let grass = (1.0 + 0.75 * near.r + 0.55 * wide.r)
        * (vec3(1.0) + broad * vec3(0.62, 0.32, 0.45));
    let rock = vec3(1.0 + 0.70 * near.g + 0.60 * wide.g + 0.15 * broad);
    let colour = pbr_input.material.base_color.rgb * mix(rock, grass, grassy);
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
