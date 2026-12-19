//! Font loading, text measurement, and glyph mask rasterization via cosmic-text.
use anyhow::{Result, ensure};
use cosmic_text::{
    Attrs, Buffer, Color, Family, FontSystem, Metrics, Shaping, SwashCache, Weight, Wrap,
};
use glam::{Vec2, vec2};
use mlua::{Lua, LuaSerdeExt, Table, Value};
use serde::{Deserialize, Serialize};
use std::cell::RefCell;

#[derive(Serialize, Deserialize)]
pub struct TextOutline {
    pub width: f32,
    pub color: [f32; 3],
    pub opacity: f32,
}

#[derive(Serialize, Deserialize)]
pub struct Label {
    pub value: String,
    pub font: String,
    pub size: f32,
    pub scaled: bool,
    pub wrap: bool,
    pub align_x: String,
    pub align_y: String,
    pub line: f32,
    pub min: f32,
    pub max: f32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub outline: Option<TextOutline>,
}

impl Label {
    pub fn check(&self) -> Result<()> {
        ensure!(
            self.value.len() <= 65536
                && [self.min, self.max, self.line, self.size]
                    .iter()
                    .all(|v| v.is_finite())
                && self.outline.as_ref().is_none_or(|o| {
                    [o.width, o.opacity]
                        .iter()
                        .chain(&o.color)
                        .all(|v| v.is_finite())
                }),
            "Invalid text"
        );
        Ok(())
    }
}

pub struct Mask {
    size: Vec2,
    pixels: Vec<u8>,
}

impl Mask {
    pub fn get(&self, p: Vec2) -> f32 {
        if p.min_element() < 0. || p.x >= self.size.x || p.y >= self.size.y {
            return 0.;
        }
        self.pixels[p.y as usize * self.size.x as usize + p.x as usize] as f32 / 255.
    }
}

struct Fonts {
    system: FontSystem,
    cache: SwashCache,
    has_montserrat: bool,
}

thread_local! {
    static FONTS: RefCell<Option<Fonts>> = const { RefCell::new(None) };
}

fn with_fonts<R>(f: impl FnOnce(&mut Fonts) -> R) -> R {
    FONTS.with(|cell| f(cell.borrow_mut().get_or_insert_with(Fonts::new)))
}

impl Fonts {
    fn new() -> Self {
        let mut system = FontSystem::new();
        if let Some(dir) = crate::native::fonts_dir() {
            for face in ["Regular", "Medium", "Bold", "Black"] {
                let _ = system
                    .db_mut()
                    .load_font_file(dir.join(format!("Montserrat-{face}.ttf")));
            }
            for face in ["FredokaOne", "PressStart2P"] {
                let _ = system
                    .db_mut()
                    .load_font_file(dir.join(format!("{face}-Regular.ttf")));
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
        let has_montserrat = system
            .db()
            .faces()
            .any(|f| f.families.iter().any(|n| n.0 == "Montserrat"));
        Self {
            system,
            cache: SwashCache::new(),
            has_montserrat,
        }
    }

    fn shape(&mut self, label: &Label, size: Vec2) -> (Buffer, Vec2) {
        let font = &label.font;
        let montserrat =
            self.has_montserrat && (font.contains("Gotham") || font.contains("Montserrat"));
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
        let mut lo = label.min.clamp(1., 512.);
        let mut hi = label.max.clamp(lo, 512.);
        // Calibrated against the Studio capture of examples/ui.test.luau at 15-38 px.
        let em = if montserrat || font.contains("Fredoka") {
            0.84
        } else {
            1.
        };
        let line = label.line.clamp(0.1, 10.);
        let metrics = |px: f32| Metrics::new(px * em, px * 1.15 * line);
        let px = label.size.clamp(lo, hi);
        let mut buffer = Buffer::new(&mut self.system, metrics(px));
        let mut buf = buffer.borrow_with(&mut self.system);
        buf.set_size(Some(size.x), None);
        buf.set_wrap(if label.wrap {
            Wrap::WordOrGlyph
        } else {
            Wrap::None
        });
        buf.set_text(&label.value, &attrs, Shaping::Advanced);
        if label.scaled {
            for _ in 0..10 {
                if lo >= hi {
                    break;
                }
                let mid = ((lo + hi) * 0.5).ceil();
                buf.set_metrics(metrics(mid));
                if buf
                    .layout_runs()
                    .all(|r| r.line_w <= size.x && r.line_top + r.line_height <= size.y)
                {
                    lo = mid
                } else {
                    hi = (mid - 1.).max(lo)
                }
            }
            buf.set_metrics(metrics(lo));
        }
        let bounds = buf.layout_runs().fold(Vec2::ZERO, |v, r| {
            v.max(vec2(r.line_w, r.line_top + r.line_height))
        });
        (buffer, bounds)
    }

    fn mask(&mut self, label: &Label, size: Vec2) -> Mask {
        let size = size.ceil().min(vec2(4096., 4096.)).max(Vec2::ONE);
        let (buffer, bounds) = self.shape(label, size);
        let height = bounds.y;
        let dy = match label.align_y.as_str() {
            "Top" => 0.,
            "Bottom" => size.y - height,
            _ => (size.y - height) * 0.5,
        };
        let mut mask = Mask {
            size,
            pixels: vec![0; (size.x * size.y) as usize],
        };
        for run in buffer.layout_runs() {
            let dx = match label.align_x.as_str() {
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

pub fn mask(label: &Label, size: Vec2) -> Mask {
    with_fonts(|f| f.mask(label, size))
}

pub fn install(lua: &Lua, host: &Table) -> mlua::Result<()> {
    host.set(
        "measure",
        lua.create_function(|lua, (value, w, h): (Value, f32, f32)| {
            let label: Label = lua.from_value(value)?;
            if !w.is_finite() || !h.is_finite() || label.check().is_err() {
                return Err(mlua::Error::runtime("Invalid text metrics"));
            }
            let size = vec2(w, h).ceil().clamp(Vec2::ONE, Vec2::splat(4096.));
            let (_, bounds) = with_fonts(|f| f.shape(&label, size));
            Ok((bounds.x.ceil(), bounds.y.ceil()))
        })?,
    )
}
