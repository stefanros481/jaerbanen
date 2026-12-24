//! The surface of buildings: brick, wooden cladding, render, roof tiles and roofing felt. Which
//! of them it is stands in the alpha of the vertices. They only add structure: on average each
//! leaves the colour of the vertices as it is.

use bevy::asset::embedded_asset;
use bevy::math::Vec4;
use bevy::pbr::{ExtendedMaterial, MaterialExtension};
use bevy::prelude::*;
use bevy::render::render_resource::AsBindGroup;
use bevy::shader::ShaderRef;

use crate::ground_textures::{SIZE, centred, pixels, tiling_noise};
use crate::mesh_data::hash01;
use crate::textures::{Content, repeating_image_with_alpha};

/// Bricks, boards and roof tiles per side of the texture, across and down. The shader says how
/// many metres that is. Every second course of bricks is shifted by half a brick.
const BRICKS: Vec2 = Vec2::new(8.0, 24.0);
const BOARDS: f32 = 12.0;
const ROOF_TILES: Vec2 = Vec2::new(8.0, 6.0);

pub type FacadeMaterial = ExtendedMaterial<StandardMaterial, Facade>;

/// What a wall or roof is made of.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Surface {
    Render,
    Brick,
    Timber,
    Tiles,
    Felt,
}

impl Surface {
    /// The alpha of a vertex. As in `facade.wesl`.
    pub fn alpha(self) -> f32 {
        let number = match self {
            Surface::Felt => 1.0,
            Surface::Tiles => 2.0,
            Surface::Timber => 3.0,
            Surface::Brick => 4.0,
            Surface::Render => 5.0,
        };
        number / 5.0
    }
}

#[derive(Asset, AsBindGroup, TypePath, Debug, Clone)]
pub struct Facade {
    #[texture(100)]
    #[sampler(101)]
    detail: Handle<Image>,
}

impl MaterialExtension for Facade {
    fn fragment_shader() -> ShaderRef {
        "embedded://jaerbanen/facade.wesl".into()
    }

    fn deferred_fragment_shader() -> ShaderRef {
        Self::fragment_shader()
    }
}

pub fn plugin(app: &mut App) {
    embedded_asset!(app, "facade.wesl");
    app.add_plugins(MaterialPlugin::<FacadeMaterial>::default());
}

pub fn facade_material(images: &mut Assets<Image>, base: StandardMaterial) -> FacadeMaterial {
    let detail = repeating_image_with_alpha(facade_detail(), SIZE, Content::Values);
    FacadeMaterial {
        base,
        extension: Facade {
            detail: images.add(detail),
        },
    }
}

fn smoothstep(from: f32, to: f32, x: f32) -> f32 {
    let t = ((x - from) / (to - from)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn brick(uv: Vec2) -> f32 {
    let mut p = uv * BRICKS;
    let course = p.y.floor();
    p.x += 0.5 * (course % 2.0);
    let column = p.x.floor() % BRICKS.x;
    let f = p - p.floor();
    // Distance to the joint, as a share of the height of a course.
    let edge = (f.x.min(1.0 - f.x) * 3.0).min(f.y.min(1.0 - f.y));
    let joint = 1.0 - smoothstep(0.06, 0.14, edge);
    let shade = 0.42 + 0.30 * (hash01(column as u32, course as u32, 110) - 0.5);
    let grain = 0.16 * (tiling_noise(uv, 96, 2, 111) - 0.5);
    (shade + grain).lerp(0.86, joint)
}

/// Boards that lie on each other, each with a shadow below the one above.
fn timber(uv: Vec2) -> f32 {
    let p = uv.y * BOARDS;
    let (board, f) = (p.floor(), p.fract());
    let shade = 0.10 * (hash01(board as u32, 0, 120) - 0.5);
    let shadow = 0.42 * (1.0 - smoothstep(0.04, 0.17, f));
    // Fibres run along the board.
    let fibre = tiling_noise(Vec2::new(uv.x, (uv.y * 16.0).fract()), 16, 3, 121) - 0.5;
    0.56 + shade + 0.05 * f + 0.10 * fibre - shadow
}

/// Curved tiles in rows, each row lying on the one below it.
fn roof_tile(uv: Vec2) -> f32 {
    let p = uv * ROOF_TILES;
    let (tile, f) = (p.floor(), p - p.floor());
    let shade = 0.16 * (hash01(tile.x as u32, tile.y as u32, 130) - 0.5);
    let curve = 0.17 * (f.x * std::f32::consts::TAU).sin();
    let gap = 0.16 * (1.0 - smoothstep(0.0, 0.09, f.x.min(1.0 - f.x)));
    let shadow = 0.34 * (1.0 - smoothstep(0.03, 0.18, f.y));
    0.56 + shade + curve - gap - shadow
}

/// Brick in red, timber in green, roof tiles in blue, and in alpha patches and grain for all.
fn facade_detail() -> Vec<Vec4> {
    let made = centred(pixels(|uv| Vec3::new(brick(uv), timber(uv), roof_tile(uv))));
    let worn = centred(pixels(|uv| {
        let patches = tiling_noise(uv, 5, 5, 140) - 0.5;
        let grain = tiling_noise(uv, 128, 1, 146) - 0.5;
        Vec3::splat(0.5 + 1.1 * patches + 0.25 * grain)
    }));
    let both = made.into_iter().zip(worn);
    both.map(|(m, w)| m.extend(w.x)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn structure_leaves_the_average_colour_alone() {
        let p = facade_detail();
        let mean = p.iter().sum::<Vec4>() / p.len() as f32;
        assert!((mean - 0.5).abs().max_element() < 0.01, "{mean}");
        let differs = p.iter().map(|v| (*v - mean).abs()).sum::<Vec4>() / p.len() as f32;
        assert!(differs.min_element() > 0.03, "{differs}");
    }

    #[test]
    fn surfaces_can_be_told_apart() {
        use Surface::*;
        let all = [Render, Brick, Timber, Tiles, Felt].map(|s| (s.alpha() * 5.0).round() as u32);
        assert_eq!(all, [5, 4, 3, 2, 1]);
    }
}
