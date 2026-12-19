//! The parent owns a separate temporary directory per recording. Only expose
//! completed artifacts, including those from tests that failed an assertion.
mod render;
use anyhow::{Context, Result, bail, ensure};
use clap::ValueEnum;
use mlua::{Function, Lua, LuaSerdeExt, Table};
pub(crate) use render::install_measure;
use serde::{Deserialize, Serialize};
use std::{
    cell::RefCell,
    fs::{self, File},
    io::{BufRead, BufReader, BufWriter, Read, Write},
    path::{Path, PathBuf},
    rc::Rc,
};
use tempfile::TempDir;

const MAX_FRAMES: u32 = 36_000;
const MAX_LINE: u64 = 16 * 1024 * 1024;
const FORMAT: &str = "rbx-headless/1";

#[derive(Clone, Copy, Debug, PartialEq, Eq, ValueEnum, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    Off,
    Replay,
    Render,
    Image,
}
impl Mode {
    pub fn label(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::Replay => "replay",
            Self::Render => "render",
            Self::Image => "image",
        }
    }
    fn filename(self) -> &'static str {
        match self {
            Self::Replay => "replay.jsonl",
            Self::Render => "render.mp4",
            Self::Image => "render.png",
            Self::Off => unreachable!(),
        }
    }
}
pub struct Job {
    dir: TempDir,
    mode: Mode,
}
impl Job {
    pub fn new(mode: Mode, dir: &Path) -> Result<Self> {
        ensure!(mode != Mode::Off, "Select replay, render or image");
        fs::create_dir_all(dir).with_context(|| format!("Creating {}", dir.display()))?;
        Ok(Self {
            dir: tempfile::Builder::new()
                .prefix("run-")
                .tempdir_in(dir.canonicalize()?)?,
            mode,
        })
    }
    pub fn path(&self) -> &Path {
        self.dir.path()
    }
    pub fn publish(self) -> Result<PathBuf> {
        let file = self.path().join(self.mode.filename());
        ensure!(file.is_file(), "Capture did not finish");
        let _ = self.dir.keep();
        Ok(file)
    }
}

#[derive(Serialize, Deserialize)]
struct Header {
    format: String,
    fps: u32,
    seed: u32,
}
#[derive(Serialize, Deserialize)]
struct Part {
    id: u32,
    name: String,
    shape: String,
    transform: [f32; 12],
    size: [f32; 3],
    color: [f32; 3],
    opacity: f32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    decals: Option<Vec<Surface>>,
}
/// A Decal, or a tiled Texture when `tile` holds StudsPerTileU/V and OffsetStudsU/V.
#[derive(Serialize, Deserialize)]
struct Surface {
    face: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    image: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    canvas: Option<Canvas>,
    color: [f32; 3],
    opacity: f32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    tile: Option<[f32; 4]>,
}
/// A 2D GUI canvas, used for both ScreenGui overlays and 3D SurfaceGui faces.
#[derive(Serialize, Deserialize)]
struct Canvas {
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
    #[serde(default, skip_serializing_if = "Option::is_none")]
    stroke: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    gradient: Option<Gradient>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    text: Option<Label>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    image: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    source: Option<[f32; 4]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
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
struct TextOutline {
    width: f32,
    color: [f32; 3],
    opacity: f32,
}
#[derive(Serialize, Deserialize)]
struct Label {
    value: String,
    font: String,
    size: f32,
    scaled: bool,
    wrap: bool,
    align_x: String,
    align_y: String,
    line: f32,
    min: f32,
    max: f32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    outline: Option<TextOutline>,
}
/// A BillboardGui. `size` is X scale, X offset, Y scale, Y offset.
#[derive(Serialize, Deserialize)]
struct Billboard {
    anchor: [f32; 3],
    offset: [f32; 3],
    size: [f32; 4],
    top: bool,
    items: Vec<Item>,
}
/// A painted GUI rectangle. `rect` holds scale and offset pairs for x, y,
/// width and height of the billboard canvas. `source` is ImageRectOffset and
/// ImageRectSize.
#[derive(Serialize, Deserialize)]
struct Item {
    rect: [f32; 8],
    color: [f32; 3],
    opacity: f32,
    rotation: f32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    image: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    source: Option<[f32; 4]>,
}
/// RGBA pixels of an EditableImage, sent when first seen or changed.
#[derive(Serialize, Deserialize)]
struct ImageData {
    id: u32,
    width: u32,
    height: u32,
    data: String,
}
#[derive(Serialize, Deserialize)]
struct Perspective {
    transform: [f32; 12],
    fov: f32,
}
#[derive(Serialize, Deserialize)]
struct Scene {
    parts: Vec<Part>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    screen: Option<Canvas>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    billboards: Option<Vec<Billboard>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    images: Option<Vec<ImageData>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    perspective: Option<Perspective>,
    time: f64,
    players: u32,
    messages: u64,
    datastore: std::collections::BTreeMap<String, u64>,
    center: Option<[f32; 3]>,
    height: Option<f32>,
    yaw: Option<f32>,
    pitch: Option<f32>,
}
#[derive(Serialize, Deserialize)]
struct Sample {
    frames: u32,
    scene: Scene,
}
/// A replay line. Each image gets its own, so large ones share no size limit.
#[derive(Deserialize)]
#[serde(untagged)]
enum Record {
    Image { image: ImageData },
    Sample(Box<Sample>),
}

impl ImageData {
    fn check(&self) -> Result<()> {
        ensure!(
            (1..=1024).contains(&self.width) && (1..=1024).contains(&self.height),
            "Invalid image size"
        );
        Ok(())
    }
}

impl Label {
    fn check(&self) -> Result<()> {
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

impl Canvas {
    fn check(&self) -> Result<()> {
        ensure!(
            self.viewport
                .iter()
                .all(|v| v.is_finite() && (1.0..=1_000_000.).contains(v))
                && self.items.len() <= 30000,
            "Invalid screen dimensions or layer count"
        );
        for l in &self.items {
            ensure!(
                l.rect
                    .iter()
                    .chain(&l.clip)
                    .chain(&l.color)
                    .chain([&l.opacity, &l.rotation, &l.radius])
                    .chain(l.stroke.iter())
                    .chain(l.source.iter().flatten())
                    .all(|v| v.is_finite())
                    && l.rect[2] > 0.
                    && l.rect[3] > 0.,
                "Invalid UI layer"
            );
            if let Some(g) = &l.gradient {
                ensure!(
                    g.colors.len() >= 2
                        && g.alpha.len() >= 2
                        && g.rotation.is_finite()
                        && g.offset
                            .iter()
                            .chain(g.colors.iter().flatten())
                            .chain(g.alpha.iter().flatten())
                            .all(|v| v.is_finite()),
                    "Invalid gradient"
                );
            }
            if let Some(t) = &l.text {
                t.check()?;
            }
        }
        Ok(())
    }
}

impl Sample {
    fn check(&self, count: u32) -> Result<()> {
        ensure!(
            self.frames > 0 && self.frames <= MAX_FRAMES - count,
            "Capture exceeds {MAX_FRAMES} frames"
        );
        let s = &self.scene;
        ensure!(s.parts.len() <= 10000, "Too many parts");
        ensure!(
            s.height.is_none_or(|h| h.is_finite() && h > 0.001)
                && s.center
                    .iter()
                    .flatten()
                    .chain(s.yaw.iter())
                    .chain(s.pitch.iter())
                    .all(|n| n.is_finite()),
            "Invalid camera"
        );
        for p in &s.parts {
            ensure!(
                p.size
                    .iter()
                    .chain(&p.transform)
                    .chain(&p.color)
                    .chain([&p.opacity])
                    .all(|n| n.is_finite()),
                "Invalid geometry for part {}",
                p.id
            );
            for d in p.decals.iter().flatten() {
                ensure!(
                    d.image.is_some() != d.canvas.is_some(),
                    "Invalid surface source"
                );
                if let Some(canvas) = &d.canvas {
                    canvas.check()?;
                }
                ensure!(
                    d.color
                        .iter()
                        .chain([&d.opacity])
                        .chain(d.tile.iter().flatten())
                        .all(|n| n.is_finite())
                        && d.tile.is_none_or(|t| t[0] > 0. && t[1] > 0.),
                    "Invalid surface on part {}",
                    p.id
                );
            }
        }
        if let Some(screen) = &s.screen {
            screen.check()?;
        }
        let boards = s.billboards.as_deref().unwrap_or_default();
        ensure!(boards.len() <= 10000, "Too many billboards");
        for b in boards {
            ensure!(
                b.anchor
                    .iter()
                    .chain(&b.offset)
                    .chain(&b.size)
                    .chain(b.items.iter().flat_map(|i| {
                        i.rect
                            .iter()
                            .chain(&i.color)
                            .chain([&i.opacity, &i.rotation])
                            .chain(i.source.iter().flatten())
                    }))
                    .all(|n| n.is_finite()),
                "Invalid billboard"
            );
        }
        for i in s.images.as_deref().unwrap_or_default() {
            i.check()?;
        }
        if let Some(p) = &s.perspective {
            ensure!(
                p.transform.iter().all(|n| n.is_finite()) && p.fov > 0. && p.fov < 180.,
                "Invalid camera"
            );
        }
        Ok(())
    }
}
enum Sink {
    Replay(BufWriter<File>),
    Movie(Box<render::Movie>),
}
struct Output {
    sink: Sink,
    count: u32,
    bytes: u64,
    visible: bool,
}
impl Output {
    fn write(&mut self, mut sample: Sample) -> Result<()> {
        sample.check(self.count)?;
        self.visible |= !sample.scene.parts.is_empty()
            || sample.scene.billboards.is_some()
            || sample.scene.screen.is_some();
        match &mut self.sink {
            Sink::Replay(w) => {
                let mut records = Vec::new();
                for image in sample.scene.images.take().unwrap_or_default() {
                    records.push(serde_json::to_vec(&serde_json::json!({ "image": image }))?);
                }
                records.push(serde_json::to_vec(&sample)?);
                for data in records {
                    self.bytes += data.len() as u64 + 1;
                    ensure!(
                        (data.len() as u64) < MAX_LINE && self.bytes <= 512 * 1024 * 1024,
                        "Replay exceeds 16 MiB per record or 512 MiB total"
                    );
                    w.write_all(&data)?;
                    w.write_all(b"\n")?;
                }
            }
            Sink::Movie(m) => m.push(&sample)?,
        }
        self.count += sample.frames;
        Ok(())
    }
}

pub struct Recorder {
    output: Rc<RefCell<Option<Output>>>,
    stop: Function,
    dir: PathBuf,
    mode: Mode,
}
impl Recorder {
    pub fn start(
        lua: &Lua,
        host: &Table,
        mode: Mode,
        dir: &Path,
        fps: u32,
        seed: u32,
    ) -> Result<Self> {
        ensure!((1..=60).contains(&fps), "FPS must be 1 to 60");
        let path = dir.join("partial");
        let sink = match mode {
            Mode::Replay => {
                let mut f = BufWriter::new(File::create_new(&path)?);
                serde_json::to_writer(
                    &mut f,
                    &Header {
                        format: FORMAT.into(),
                        fps,
                        seed,
                    },
                )?;
                f.write_all(b"\n")?;
                Sink::Replay(f)
            }
            Mode::Render => Sink::Movie(Box::new(render::Movie::new(&path, fps, None)?)),
            Mode::Image => Sink::Movie(Box::new(render::Movie::still(&path))),
            Mode::Off => bail!("Recording disabled"),
        };
        let output = Rc::new(RefCell::new(Some(Output {
            sink,
            count: 0,
            bytes: 0,
            visible: false,
        })));
        let handle = output.clone();
        let setup = || -> mlua::Result<Function> {
            let emit = lua.create_function(move |lua, (scene, frames): (mlua::Value, u32)| {
                let scene: Scene = lua.from_value(scene)?;
                let mut guard = handle.borrow_mut();
                let Some(out) = guard.as_mut() else {
                    return Err(mlua::Error::runtime("Recording stopped"));
                };
                if let Err(e) = out.write(Sample { scene, frames }) {
                    guard.take();
                    return Err(mlua::Error::runtime(format!("{e:#}")));
                }
                Ok(())
            })?;
            let canvas: Function = lua
                .load(include_str!("canvas.luau"))
                .set_name("@canvas")
                .eval()?;
            lua.load(include_str!("capture.luau"))
                .set_name("@capture")
                .eval::<Function>()?
                .call((host.clone(), emit, fps, mode == Mode::Image, canvas))
        };
        let stop = setup().map_err(|e| anyhow::anyhow!("{e}"))?;
        Ok(Self {
            output,
            stop,
            dir: dir.into(),
            mode,
        })
    }
    pub fn finish(self) -> Result<u32> {
        self.stop
            .call::<()>(())
            .map_err(|e| anyhow::anyhow!("{e}"))?;
        let out = self
            .output
            .borrow_mut()
            .take()
            .context("Incomplete recording")?;
        if !out.visible {
            eprintln!(
                "Capture saw no visible Workspace parts. Video will show only the background."
            );
        }
        match out.sink {
            Sink::Replay(mut w) => w.flush()?,
            Sink::Movie(m) => m.finish()?,
        }
        fs::rename(
            self.dir.join("partial"),
            self.dir.join(self.mode.filename()),
        )?;
        Ok(out.count)
    }
}

pub fn replay(input: &Path, output: &Path, yaw: Option<f32>) -> Result<()> {
    ensure!(
        !output.exists(),
        "Output already exists: {}",
        output.display()
    );
    ensure!(yaw.is_none_or(f32::is_finite), "Invalid yaw");
    let mut file = BufReader::new(File::open(input).context("Opening replay")?);
    ensure!(
        file.get_ref().metadata()?.len() <= 512 * 1024 * 1024,
        "Replay exceeds 512 MiB"
    );
    let mut read = || -> Result<Option<String>> {
        let mut line = String::new();
        let n = file.by_ref().take(MAX_LINE + 1).read_line(&mut line)?;
        if n == 0 {
            return Ok(None);
        }
        ensure!(
            n as u64 <= MAX_LINE && line.ends_with('\n'),
            "Truncated or oversized replay record"
        );
        Ok(Some(line))
    };
    let header: Header =
        serde_json::from_str(&read()?.context("Empty replay")?).context("Invalid replay header")?;
    ensure!(
        header.format == FORMAT && (1..=60).contains(&header.fps),
        "Unsupported replay format or FPS"
    );
    let temp = tempfile::Builder::new()
        .prefix(".rbx-")
        .tempdir_in(output.parent().unwrap_or(Path::new(".")))?;
    let path = temp.path().join("partial");
    let mut movie = render::Movie::new(&path, header.fps, yaw)?;
    let mut frames = 0;
    while let Some(record) = read()? {
        match serde_json::from_str(&record).context("Invalid replay frame")? {
            Record::Image { image } => {
                image.check()?;
                movie.load(&[image])?;
            }
            Record::Sample(sample) => {
                sample.check(frames)?;
                movie.push(&sample)?;
                frames += sample.frames;
            }
        }
    }
    ensure!(frames > 0, "No replay frames");
    movie.finish()?;
    fs::hard_link(&path, output).context("Saving movie without replacing an existing file")?;
    println!("Rendered {frames} frames to {}", output.display());
    Ok(())
}
