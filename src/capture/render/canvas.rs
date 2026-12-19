//! 2D GUI canvas compositing for ScreenGui overlays and 3D SurfaceGui faces.
use super::super::Canvas;
use super::{H, Texture, W, mix, pick};
use glam::{Vec2, Vec3, vec2, vec3};
use std::collections::HashMap;

fn sample<const N: usize>(keys: &[[f32; N]], t: f32) -> [f32; N] {
    let i = keys.partition_point(|k| k[0] < t).clamp(1, keys.len() - 1);
    let (a, b) = (keys[i - 1], keys[i]);
    let f = ((t - a[0]) / (b[0] - a[0]).max(0.00001)).clamp(0., 1.);
    std::array::from_fn(|j| a[j] + (b[j] - a[j]) * f)
}

impl Canvas {
    pub(super) fn draw(&self, rgb: &mut [u8], textures: &HashMap<u32, Texture>) {
        self.paint(W, H, textures, |pixel, color, alpha| {
            mix(rgb, pixel, color, alpha)
        });
    }

    pub(super) fn texture(&self, textures: &HashMap<u32, Texture>) -> Texture {
        // Limit temporary memory even for very large studs or canvas sizes.
        let size = Vec2::from(self.viewport);
        let extent = (size * (2048. / size.max_element()).min(1.))
            .round()
            .max(Vec2::ONE);
        let (width, height) = (extent.x as usize, extent.y as usize);
        let mut rgba = vec![0u8; width * height * 4];
        self.paint(width, height, textures, |pixel, color, alpha| {
            let dst = &mut rgba[pixel * 4..][..4];
            let retained = dst[3] as f32 / 255. * (1. - alpha);
            let total = alpha + retained;
            if total > 0. {
                for k in 0..3 {
                    dst[k] = ((color[k] * alpha + dst[k] as f32 * retained) / total).round() as u8;
                }
                dst[3] = (total * 255.).round() as u8;
            }
        });
        Texture {
            width,
            height,
            rgba,
        }
    }

    fn paint(
        &self,
        width: usize,
        height: usize,
        textures: &HashMap<u32, Texture>,
        mut blend: impl FnMut(usize, Vec3, f32),
    ) {
        let scale = vec2(width as f32, height as f32) / Vec2::from(self.viewport);
        for l in &self.items {
            let [x, y, w, h] = l.rect;
            let center = vec2(x, y);
            let size = vec2(w, h);
            let half = size * 0.5;
            let radius = l.radius.clamp(0., half.min_element());
            let stroke = l.stroke.unwrap_or(0.).max(0.);
            let axis = Vec2::from_angle(l.rotation.to_radians());
            let span = axis.abs() * half.x + axis.perp().abs() * half.y + Vec2::splat(stroke + 1.);
            let [left, top, right, bottom] = l.clip;
            let start = ((center - span).max(vec2(left, top)) * scale)
                .round()
                .as_uvec2();
            let end = ((center + span).min(vec2(right, bottom)) * scale)
                .round()
                .as_uvec2();
            if start.x >= end.x.min(width as u32) || start.y >= end.y.min(height as u32) {
                continue;
            }
            let image = match l.image {
                Some(id) => {
                    let Some(tex) = textures.get(&id) else {
                        continue;
                    };
                    let [ox, oy, sw, sh] = match l.source {
                        Some(s) if s[2] != 0. && s[3] != 0. => s,
                        _ => [0., 0., tex.width as f32, tex.height as f32],
                    };
                    let source = vec2(sw, sh);
                    let ratio = size / source.abs();
                    let extent = match l.mode.as_deref() {
                        Some("Fit") => source.abs() * ratio.min_element(),
                        Some("Crop") => source.abs() * ratio.max_element(),
                        _ => size,
                    };
                    Some((tex, vec2(ox, oy), source, extent))
                }
                None => None,
            };
            let mask = l.text.as_ref().map(|t| crate::text::mask(t, size));
            let outline = l.text.as_ref().and_then(|t| t.outline.as_ref()).map(|o| {
                let width = o.width.clamp(0., 16.);
                let offsets: [Vec2; 12] = std::array::from_fn(|k| {
                    Vec2::from_angle(k as f32 * std::f32::consts::TAU / 12.) * width
                });
                (Vec3::from(o.color) * 255., o.opacity.clamp(0., 1.), offsets)
            });
            let gradient = l.gradient.as_ref().map(|g| {
                let a = Vec2::from_angle(g.rotation.to_radians());
                (g, a / (a.abs().dot(size)), size * Vec2::from(g.offset))
            });
            for j in start.y..end.y.min(height as u32) {
                for i in start.x..end.x.min(width as u32) {
                    let pixel = j as usize * width + i as usize;
                    let d = vec2(i as f32 + 0.5, j as f32 + 0.5) / scale - center;
                    let p = vec2(d.dot(axis), d.dot(axis.perp()));
                    let q = p.abs() - half + Vec2::splat(radius);
                    let distance = q.max(Vec2::ZERO).length() + q.max_element().min(0.) - radius;
                    let mut coverage = (0.5 + stroke - distance).clamp(0., 1.);
                    if l.stroke.is_some() {
                        coverage -= (0.5 - distance).clamp(0., 1.)
                    }
                    if coverage <= 0. {
                        continue;
                    }
                    let mut color = Vec3::from(l.color) * 255.;
                    let uv = p + half;
                    if let Some((tex, origin, source, extent)) = image {
                        let coord = p / extent + Vec2::splat(0.5);
                        if coord.min_element() < 0. || coord.max_element() >= 1. {
                            continue;
                        }
                        let [r, g, b, a] = tex.texel(
                            pick(origin.x, source.x, coord.x),
                            pick(origin.y, source.y, coord.y),
                        );
                        color *= vec3(r, g, b) / 255.;
                        coverage *= a / 255.;
                    }
                    if let Some(m) = &mask {
                        let alpha = m.get(uv);
                        if let Some((ink, opacity, offsets)) = &outline {
                            let mut edge = alpha;
                            for &off in offsets {
                                edge = edge.max(m.get(uv + off));
                            }
                            let a = edge * coverage * *opacity;
                            if a > 0. {
                                blend(pixel, *ink, a);
                            }
                        }
                        coverage *= alpha;
                        if coverage <= 0. {
                            continue;
                        }
                    }
                    if let Some((g, dir, offset)) = gradient {
                        let t = 0.5 + (p - offset).dot(dir);
                        let [_, r, gc, b] = sample(&g.colors, t);
                        color *= vec3(r, gc, b);
                        coverage *= sample(&g.alpha, t)[1];
                    }
                    let alpha = (coverage * l.opacity).clamp(0., 1.);
                    if alpha > 0. {
                        blend(pixel, color, alpha);
                    }
                }
            }
        }
    }
}
