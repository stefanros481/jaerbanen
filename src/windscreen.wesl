// Drops of rain on the windscreen. Each shows the scene behind it bent and upside down; between
// them nothing is drawn. The glass is measured in metres from the middle of its lower edge.

import bevy_pbr::render::{
    forward_io::VertexOutput,
    mesh_view_bindings::view,
};
@if(VIEW_TRANSMISSION_TEXTURE)
import bevy_pbr::render::mesh_view_bindings::{view_transmission_texture, view_transmission_sampler};

struct Glass {
    // Time since the blade last passed (s), for directions from left to right.
    since: array<vec4<f32>, 16>,
    // Furthest angle of the wiper from upright, from where to where along the arm the blade
    // is (m), and how high the pivot is.
    wiper: vec4<f32>,
    // Time (s), how far the drops have crept up (m), and how much longer than wide they are.
    flow: vec4<f32>,
}

@group(constants::MATERIAL_BIND_GROUP) @binding(0) var<uniform> glass: Glass;

// Width of the cells with one drop each (m), and their height as a multiple of it.
const LARGE: f32 = 0.066;
const SMALL: f32 = 0.030;
const CELL_HEIGHT: f32 = 1.5;
// Share of the cells that ever have a drop.
const FILLED: f32 = 0.95;
// Shortest and longest time that a drop stays (s).
const STAY: vec2<f32> = vec2(6.0, 11.0);
// How far a drop bends the view, as a share of the height of the picture.
const BEND: f32 = 0.16;

// Stirs all bits of a number: the last step of MurmurHash3, which is in the public domain.
fn stir(number: u32) -> u32 {
    var h = number;
    h = (h ^ (h >> 16u)) * 0x85ebca6bu;
    h = (h ^ (h >> 13u)) * 0xc2b2ae35u;
    return h ^ (h >> 16u);
}

// Three random numbers from 0 to 1 for a place given in whole or half steps.
fn hash(p: vec3<f32>) -> vec3<f32> {
    let steps = bitcast<vec3<u32>>(vec3<i32>(floor(p * 2.0)));
    let a = stir(steps.x + stir(steps.y + stir(steps.z + 1u)));
    let b = stir(a + 1u);
    let c = stir(b + 1u);
    return vec3<f32>(vec3(a, b, c) >> vec3(8u)) / 16777216.0;
}

// Time since the glass was wiped at this place.
fn wiped(p: vec2<f32>) -> f32 {
    let from_pivot = p - vec2(0.0, glass.wiper.w);
    let r = length(from_pivot);
    let share = atan2(from_pivot.x, from_pivot.y) / glass.wiper.x * 0.5 + 0.5;
    if (r < glass.wiper.y || r > glass.wiper.z || share < 0.0 || share >= 1.0) {
        return 1e6;
    }
    let i = u32(share * 64.0);
    return glass.since[i / 4u][i % 4u];
}

// Where in a drop this place is, from -1 to 1 both ways, and in z how much of it there is.
fn drop_at(p: vec2<f32>, width: f32, seed: f32) -> vec3<f32> {
    let size = vec2(width, width * CELL_HEIGHT);
    let crept = vec2(0.0, glass.flow.y);
    let column = floor(p.x / size.x);
    // Columns do not line up, so that no rows are seen.
    let shift = vec2(0.0, hash(vec3(column, seed, 7.0)).x * size.y);
    let cell = floor((p - crept - shift) / size);
    let own = hash(vec3(cell, seed));
    let stay = mix(STAY.x, STAY.y, own.x);
    let turns = glass.flow.x / stay + own.y;
    let age = fract(turns) * stay;
    let random = hash(vec3(cell + 0.5, seed + 1.0 + floor(turns) % 512.0));
    if (random.z > FILLED) {
        return vec3(0.0);
    }
    let full = width * mix(0.17, 0.40, random.z / FILLED);
    let radius = full * smoothstep(-0.4, 1.5, age) * smoothstep(0.0, 0.4, stay - age);
    let half = vec2(radius, min(radius * glass.flow.z, size.y * 0.48));
    let centre = (cell + 0.5) * size + (random.xy - 0.5) * max(size - 2.0 * half, vec2(0.0));
    if (age > wiped(centre + crept + shift)) {
        return vec3(0.0);
    }
    let n = (p - crept - shift - centre) / max(half, vec2(1e-5));
    let edge = length(n);
    let soft = clamp(length(fwidth(p)) / max(radius, 1e-5), 0.02, 0.9);
    return vec3(n, 1.0 - smoothstep(1.0 - soft, 1.0, edge));
}

@fragment
fn fragment(in: VertexOutput) -> @location(0) vec4<f32> {
    let large = drop_at(in.uv, LARGE, 1.0);
    let small = drop_at(in.uv, SMALL, 2.0);
    let drop = select(small, large, large.z > 0.0);
@if(VIEW_TRANSMISSION_TEXTURE)
    {
        let round = dot(drop.xy, drop.xy);
        let bend = vec2(-drop.x, drop.y) * (0.35 + 0.65 * round) * BEND;
        let size = view.viewport.zw;
        let at = (in.position.xy - view.viewport.xy) / size + bend * vec2(size.y / size.x, 1.0);
        let behind = textureSampleLevel(
            view_transmission_texture,
            view_transmission_sampler,
            clamp(at, vec2(0.002), vec2(0.998)),
            0.0,
        ).rgb;
        // Less light gets through where the surface is steep.
        return vec4(behind * (1.0 - 0.45 * round * round), drop.z);
    }
    return vec4(0.0);
}
