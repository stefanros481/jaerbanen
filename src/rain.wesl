// Streaks of falling rain in a box in front of the camera. Where they are depends only on the
// world and the time: the box shows the part of an endless pattern that it covers, so the
// camera moves through the rain and does not drag it along.

import bevy_pbr::render::{
    mesh_view_bindings::view,
    view_transformations::position_world_to_clip,
};

struct Rain {
    // How far the rain has fallen (m), within one box.
    fallen: vec4<f32>,
    // From the tail of a streak to its head (m), as the moving camera sees it. In w how close
    // to the camera streaks may come (m).
    streak: vec4<f32>,
    // Sides of the box (m).
    size: vec4<f32>,
    colour: vec4<f32>,
}

@group(constants::MATERIAL_BIND_GROUP) @binding(0) var<uniform> rain: Rain;

// Half the width of a streak (m), and its least share of the distance: about half a pixel.
const HALF_WIDTH: f32 = 0.002;
const LEAST_ANGLE: f32 = 0.0006;

struct Vertex {
    // Where the streak is in the box, from 0 to 1.
    @location(0) position: vec3<f32>,
    // Which side of the streak, -1 or 1, and how far along it, from 0 to 1.
    @location(2) uv: vec2<f32>,
}

struct Varying {
    @builtin(position) position: vec4<f32>,
    @location(0) alpha: f32,
    @location(1) uv: vec2<f32>,
}

@vertex
fn vertex(in: Vertex) -> Varying {
    let eye = view.world_position;
    let ahead = -view.world_from_view[2].xyz;
    let size = rain.size.xyz;
    let centre = eye + vec3(ahead.x, 0.0, ahead.z) * size.x * 0.36;
    let in_box = fract(in.position + (rain.fallen.xyz - centre) / size) - 0.5;
    let middle = centre + in_box * size;

    let to_eye = eye - middle;
    let distance = length(to_eye);
    let side = normalize(cross(rain.streak.xyz, to_eye) + vec3(1e-5, 0.0, 0.0));
    let half_width = max(HALF_WIDTH, distance * LEAST_ANGLE);
    let place = middle + rain.streak.xyz * (in.uv.y - 0.5) + side * in.uv.x * half_width;

    var out: Varying;
    out.position = position_world_to_clip(place);
    // Fades in at the sides of the box, and close to the eye.
    let edge = 1.0 - smoothstep(0.32, 0.5, max(abs(in_box.x), max(abs(in_box.y), abs(in_box.z))));
    let near = smoothstep(rain.streak.w, rain.streak.w * 1.5, distance);
    // Thinner streaks than can be drawn are fainter instead.
    let thin = 0.35 + 0.65 * HALF_WIDTH / half_width;
    out.alpha = edge * near * thin;
    out.uv = in.uv;
    return out;
}

@fragment
fn fragment(in: Varying) -> @location(0) vec4<f32> {
    let across = 1.0 - in.uv.x * in.uv.x;
    let along = 4.0 * in.uv.y * (1.0 - in.uv.y);
    return vec4(rain.colour.rgb, rain.colour.a * in.alpha * across * along);
}
