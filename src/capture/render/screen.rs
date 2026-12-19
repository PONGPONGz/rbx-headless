//! Screen-space compositing after the 3D pass. Coordinates are logical viewport pixels.
use super::{H, Texture, W, mix};
use anyhow::{Result, ensure};
use cosmic_text::{
    Attrs, Buffer, Color, Family, FontSystem, Metrics, Shaping, SwashCache, Weight, Wrap,
};
use glam::{Vec2, Vec3, vec2, vec3};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

#[derive(Serialize, Deserialize)]
pub(in crate::capture) struct Screen {
    viewport: [f32; 2],
    items: Vec<Layer>,
}
#[derive(Serialize, Deserialize)]
struct Layer {
    rect: [f32; 4],
    clip: [f32; 4],
    rotation: f32,
    radius: f32,
    color: [f32; 3],
    opacity: f32,
    stroke: Option<f32>,
    gradient: Option<Gradient>,
    text: Option<Label>,
    image: Option<u32>,
    source: Option<[f32; 4]>,
    mode: Option<String>,
}
#[derive(Serialize, Deserialize)]
struct Gradient {
    colors: Vec<[f32; 4]>,
    alpha: Vec<[f32; 2]>,
    rotation: f32,
    offset: [f32; 2],
}
#[derive(Serialize, Deserialize)]
struct Label {
    value: String,
    font: String,
    size: f32,
    scaled: bool,
    wrap: bool,
    x: String,
    y: String,
    line: f32,
    min: f32,
    max: f32,
    outline: Option<f32>,
    ink: Option<[f32; 3]>,
    alpha: Option<f32>,
}

pub(super) struct Fonts {
    system: FontSystem,
    cache: SwashCache,
}
struct Mask {
    size: Vec2,
    pixels: Vec<u8>,
}
impl Mask {
    fn get(&self, p: Vec2) -> f32 {
        if p.min_element() < 0. || p.x >= self.size.x || p.y >= self.size.y {
            return 0.;
        }
        self.pixels[p.y as usize * self.size.x as usize + p.x as usize] as f32 / 255.
    }
}
impl Fonts {
    fn new() -> Self {
        let mut system = FontSystem::new();
        #[cfg(any(target_os = "macos", windows))]
        if let Some(mut dir) = crate::native::installed() {
            dir.pop();
            #[cfg(target_os = "macos")]
            dir.push("../Resources");
            for face in ["Regular", "Medium", "Bold", "Black"] {
                let path = dir.join(format!("content/fonts/Montserrat-{face}.ttf"));
                let _ = system.db_mut().load_font_file(path);
            }
            for face in ["FredokaOne", "PressStart2P"] {
                let _ = system
                    .db_mut()
                    .load_font_file(dir.join(format!("content/fonts/{face}-Regular.ttf")));
            }
        }
        // fontdb's default sans-serif name is not installed on every platform.
        for name in ["Arial", "Liberation Sans", "DejaVu Sans", "Noto Sans"] {
            if system
                .db()
                .faces()
                .any(|face| face.families.iter().any(|f| f.0 == name))
            {
                system.db_mut().set_sans_serif_family(name);
                break;
            }
        }
        Self {
            system,
            cache: SwashCache::new(),
        }
    }
    fn shape(&mut self, label: &Label, size: Vec2) -> (Buffer, Vec2) {
        let font = &label.font;
        let montserrat = (font.contains("Gotham") || font.contains("Montserrat"))
            && self
                .system
                .db()
                .faces()
                .any(|f| f.families.iter().any(|n| n.0 == "Montserrat"));
        let symbols = !label.value.is_empty()
            && label
                .value
                .chars()
                .all(|c| matches!(c, '\u{2190}'..='\u{21ff}' | '\u{25a0}'..='\u{25ff}'));
        let family = if symbols && cfg!(windows) {
            Family::Name("Segoe UI Symbol")
        } else if font.contains("Arcade") || font.contains("PressStart2P") {
            Family::Name("Press Start 2P")
        } else if font.contains("Fredoka") {
            Family::Name("Fredoka One")
        } else if montserrat {
            Family::Name("Montserrat")
        } else if font.contains("Code") || font.contains("Mono") {
            Family::Monospace
        } else if font.contains("Antique") || font.contains("Bodoni") {
            Family::Serif
        } else {
            Family::SansSerif
        };
        let bold = ["Bold", "Black", "Heavy", "Semibold"]
            .iter()
            .any(|s| font.contains(s));
        let attrs =
            Attrs::new()
                .family(family)
                .weight(if bold { Weight::BOLD } else { Weight::NORMAL });
        let mut buffer = Buffer::new(&mut self.system, Metrics::new(14., 16.));
        let mut buf = buffer.borrow_with(&mut self.system);
        buf.set_size(Some(size.x), None);
        buf.set_wrap(if label.wrap {
            Wrap::WordOrGlyph
        } else {
            Wrap::None
        });
        buf.set_text(&label.value, &attrs, Shaping::Advanced);
        let mut lo = label.min.clamp(1., 512.);
        let mut hi = label.max.clamp(lo, 512.);
        // Calibrated against the Studio capture of examples/ui.test.luau at 15-38 px.
        let em = if montserrat || font.contains("Fredoka") {
            0.84
        } else {
            1.
        };
        let mut px = label.size.clamp(1., 512.);
        if label.scaled {
            for _ in 0..10 {
                let mid = ((lo + hi) * 0.5).ceil();
                buf.set_metrics(Metrics::new(
                    mid * em,
                    mid * 1.15 * label.line.clamp(0.1, 10.),
                ));
                if buf
                    .layout_runs()
                    .all(|r| r.line_w <= size.x && r.line_top + r.line_height <= size.y)
                {
                    lo = mid
                } else {
                    hi = (mid - 1.).max(lo)
                }
            }
            px = lo;
        }
        buf.set_metrics(Metrics::new(
            px * em,
            px * 1.15 * label.line.clamp(0.1, 10.),
        ));
        let bounds = buf.layout_runs().fold(Vec2::ZERO, |v, r| {
            v.max(vec2(r.line_w, r.line_top + r.line_height))
        });
        (buffer, bounds)
    }
    fn mask(&mut self, label: &Label, size: Vec2) -> Mask {
        let size = size.ceil().min(vec2(4096., 4096.)).max(Vec2::ONE);
        let (buffer, bounds) = self.shape(label, size);
        let height = bounds.y;
        let dy = match label.y.as_str() {
            "Top" => 0.,
            "Bottom" => size.y - height,
            _ => (size.y - height) * 0.5,
        };
        let mut mask = Mask {
            size,
            pixels: vec![0; (size.x * size.y) as usize],
        };
        for run in buffer.layout_runs() {
            let dx = match label.x.as_str() {
                "Left" => 0.,
                "Right" => size.x - run.line_w,
                _ => (size.x - run.line_w) * 0.5,
            };
            for glyph in run.glyphs {
                let physical = glyph.physical((dx, dy + run.line_y), 1.);
                self.cache.with_pixels(
                    &mut self.system,
                    physical.cache_key,
                    Color::rgb(255, 255, 255),
                    |x, y, c| {
                        let (x, y) = (x + physical.x, y + physical.y);
                        if x >= 0 && y >= 0 && x < size.x as i32 && y < size.y as i32 {
                            let at = y as usize * size.x as usize + x as usize;
                            mask.pixels[at] = mask.pixels[at].max(c.a());
                        }
                    },
                );
            }
        }
        mask
    }
}

fn sample<const N: usize>(keys: &[[f32; N]], t: f32) -> [f32; N] {
    let i = keys.partition_point(|k| k[0] < t).clamp(1, keys.len() - 1);
    let (a, b) = (keys[i - 1], keys[i]);
    let f = ((t - a[0]) / (b[0] - a[0]).max(0.00001)).clamp(0., 1.);
    std::array::from_fn(|j| a[j] + (b[j] - a[j]) * f)
}

pub(crate) fn install_measure(lua: &mlua::Lua, host: &mlua::Table) -> mlua::Result<()> {
    use mlua::LuaSerdeExt;
    let mut fonts = None;
    host.set(
        "measure",
        lua.create_function_mut(move |lua, (value, w, h): (mlua::Value, f32, f32)| {
            let label: Label = lua.from_value(value)?;
            if ![w, h, label.min, label.max, label.size, label.line]
                .iter()
                .all(|v| v.is_finite())
                || label.value.len() > 65536
            {
                return Err(mlua::Error::runtime("Invalid text metrics"));
            }
            let size = vec2(w, h).ceil().clamp(Vec2::ONE, Vec2::splat(4096.));
            let (_, bounds) = fonts.get_or_insert_with(Fonts::new).shape(&label, size);
            Ok((bounds.x.ceil(), bounds.y.ceil()))
        })?,
    )
}

impl Screen {
    pub(in crate::capture) fn check(&self) -> Result<()> {
        ensure!(
            self.viewport.iter().all(|v| (1.0..=16384.).contains(v)) && self.items.len() <= 30000,
            "Invalid screen dimensions or layer count"
        );
        for l in &self.items {
            ensure!(
                l.rect
                    .iter()
                    .chain(&l.clip)
                    .chain(&l.color)
                    .chain([&l.opacity, &l.rotation, &l.radius])
                    .all(|v| v.is_finite())
                    && l.rect[2] > 0.
                    && l.rect[3] > 0.,
                "Invalid UI layer"
            );
            if let Some(g) = &l.gradient {
                ensure!(
                    g.colors.len() >= 2 && g.alpha.len() >= 2,
                    "Invalid gradient"
                )
            }
            if let Some(t) = &l.text {
                ensure!(
                    t.value.len() <= 65536
                        && [t.min, t.max, t.line, t.size].iter().all(|v| v.is_finite()),
                    "Invalid text"
                )
            }
        }
        Ok(())
    }
    pub(super) fn draw(
        &self,
        rgb: &mut [u8],
        textures: &HashMap<u32, Texture>,
        fonts: &mut Option<Fonts>,
    ) {
        self.paint(W, H, textures, fonts, |pixel, color, alpha| {
            mix(rgb, pixel, color, alpha)
        });
    }

    pub(super) fn texture(
        &self,
        textures: &HashMap<u32, Texture>,
        fonts: &mut Option<Fonts>,
    ) -> Texture {
        // Limit temporary memory even for very large studs or canvas sizes.
        let size = Vec2::from(self.viewport);
        let extent = (size * (2048. / size.max_element()).min(1.))
            .round()
            .max(Vec2::ONE);
        let (width, height) = (extent.x as usize, extent.y as usize);
        let mut rgba = vec![0u8; width * height * 4];
        self.paint(width, height, textures, fonts, |pixel, color, alpha| {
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
        fonts: &mut Option<Fonts>,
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
            let mask = l
                .text
                .as_ref()
                .map(|t| fonts.get_or_insert_with(Fonts::new).mask(t, size));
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
                    if let Some(id) = l.image {
                        let Some(tex) = textures.get(&id) else {
                            continue;
                        };
                        let [ox, oy, sw, sh] = l.source.unwrap_or_default();
                        let source = if sw == 0. || sh == 0. {
                            vec2(tex.width as f32, tex.height as f32)
                        } else {
                            vec2(sw, sh)
                        };
                        let ratio = size / source.abs();
                        let extent = match l.mode.as_deref() {
                            Some("Fit") => source.abs() * ratio.min_element(),
                            Some("Crop") => source.abs() * ratio.max_element(),
                            _ => size,
                        };
                        let coord = p / extent + Vec2::splat(0.5);
                        if coord.min_element() < 0. || coord.max_element() >= 1. {
                            continue;
                        }
                        let pos = vec2(ox, oy) + source * coord;
                        let [r, g, b, a] = tex.texel(pos.x, pos.y);
                        color *= vec3(r, g, b) / 255.;
                        coverage *= a / 255.;
                    }
                    if let (Some(m), Some(t)) = (&mask, &l.text) {
                        let alpha = m.get(uv);
                        if let Some(ink) = t.ink {
                            let width = t.outline.unwrap_or(1.).clamp(0., 16.);
                            let mut edge = alpha;
                            for k in 0..12 {
                                edge = edge.max(m.get(
                                    uv + Vec2::from_angle(k as f32 * std::f32::consts::TAU / 12.)
                                        * width,
                                ));
                            }
                            blend(
                                pixel,
                                Vec3::from(ink) * 255.,
                                edge * coverage * t.alpha.unwrap_or(1.).clamp(0., 1.),
                            );
                        }
                        coverage *= alpha;
                    }
                    if let Some((g, dir, offset)) = gradient {
                        let t = 0.5 + (p - offset).dot(dir);
                        let [_, r, gc, b] = sample(&g.colors, t);
                        color *= vec3(r, gc, b);
                        coverage *= sample(&g.alpha, t)[1];
                    }
                    blend(pixel, color, (coverage * l.opacity).clamp(0., 1.));
                }
            }
        }
    }
}
