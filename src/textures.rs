//! Turns generated pixels into images that repeat and have every smaller version (mipmap).

use bevy::asset::RenderAssetUsages;
use bevy::image::{ImageAddressMode, ImageSampler, ImageSamplerDescriptor};
use bevy::prelude::*;
use bevy::render::render_resource::{Extent3d, TextureDimension, TextureFormat};

/// What the numbers in the pixels mean.
#[derive(Clone, Copy, PartialEq)]
pub enum Content {
    /// Linear light, stored as sRGB.
    Colour,
    /// Separate values from 0 to 1, stored as they are.
    Values,
}

/// A square image followed by all its smaller versions down to one pixel, as bytes.
/// Each pixel is the average of four in linear light, so that all have the same brightness.
fn mip_chain(mut pixels: Vec<Vec4>, mut size: usize, content: Content) -> Vec<u8> {
    let mut data = Vec::with_capacity(size * size * 16 / 3 + 4);
    loop {
        for p in &pixels {
            data.extend(match content {
                Content::Colour => Color::linear_rgba(p.x, p.y, p.z, p.w)
                    .to_srgba()
                    .to_u8_array(),
                Content::Values => (*p * 255.0).round().to_array().map(|v| v as u8),
            });
        }
        if size == 1 {
            return data;
        }
        let half = size / 2;
        pixels = (0..half * half)
            .map(|i| {
                let k = i / half * 2 * size + i % half * 2;
                (pixels[k] + pixels[k + 1] + pixels[k + size] + pixels[k + size + 1]) / 4.0
            })
            .collect();
        size = half;
    }
}

/// A repeating image of `size` x `size` pixels, a power of two. Bevy makes no smaller versions
/// of generated images, and without them distant surfaces shimmer.
pub fn repeating_image(pixels: Vec<Vec3>, size: usize, content: Content) -> Image {
    let opaque = pixels.into_iter().map(|p| p.extend(1.0)).collect();
    repeating_image_with_alpha(opaque, size, content)
}

/// The same with a fourth value in the alpha.
pub fn repeating_image_with_alpha(pixels: Vec<Vec4>, size: usize, content: Content) -> Image {
    assert!(size.is_power_of_two() && pixels.len() == size * size);
    let mut image = Image::new_uninit(
        Extent3d {
            width: size as u32,
            height: size as u32,
            depth_or_array_layers: 1,
        },
        TextureDimension::D2,
        match content {
            Content::Colour => TextureFormat::Rgba8UnormSrgb,
            Content::Values => TextureFormat::Rgba8Unorm,
        },
        RenderAssetUsages::RENDER_WORLD,
    );
    image.data = Some(mip_chain(pixels, size, content));
    image.texture_descriptor.mip_level_count = size.ilog2() + 1;
    image.sampler = ImageSampler::Descriptor(ImageSamplerDescriptor {
        address_mode_u: ImageAddressMode::Repeat,
        address_mode_v: ImageAddressMode::Repeat,
        anisotropy_clamp: 8,
        ..ImageSamplerDescriptor::linear()
    });
    image
}
