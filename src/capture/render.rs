//! A windowless software renderer for captured scenes. It draws parts, decals,
//! textures and billboard sprites, from the captured player's camera or from a
//! fitted orthographic view of the server scene.
use super::{Billboard, ImageData, Item, Part, Sample, Scene, Surface};
mod screen;
use anyhow::{Context, Result, ensure};
use base64::{Engine, engine::general_purpose::STANDARD};
use glam::{Mat3, Vec2, Vec3, Vec4, vec2, vec3, vec4};
pub(super) use screen::Screen;
pub(crate) use screen::install_measure;
use std::{
    collections::HashMap,
    io::Write,
    path::{Path, PathBuf},
    process::{Child, Stdio},
};
const W: usize = 1280;
const H: usize = 720;
const NEAR: f32 = 0.05;
/// Lift decals off their face so they win the depth test against it.
const DECAL_LIFT: f32 = 0.02;
/// Blend early past this many translucent pixels, so memory stays bounded.
const MAX_FRAGMENTS: usize = 8 << 20;

struct Texture {
    width: usize,
    height: usize,
    rgba: Vec<u8>,
}
impl Texture {
    fn texel(&self, x: f32, y: f32) -> [f32; 4] {
        let x = (x.floor().max(0.) as usize).min(self.width - 1);
        let y = (y.floor().max(0.) as usize).min(self.height - 1);
        let i = (y * self.width + x) * 4;
        std::array::from_fn(|k| self.rgba[i + k] as f32)
    }
}

enum Output {
    Video(Child),
    Still(PathBuf),
}
/// A translucent pixel, blended in depth order once solid pixels are drawn.
struct Fragment {
    pixel: u32,
    depth: f32,
    color: Vec3,
    alpha: f32,
}
pub(super) struct Movie {
    output: Output,
    framing: Option<(Vec3, f32)>,
    yaw: Option<f32>,
    rgb: Vec<u8>,
    depth: Vec<f32>,
    fragments: Vec<Fragment>,
    textures: HashMap<u32, Texture>,
    fonts: Option<screen::Fonts>,
}

fn encoder(extra: &[&str], fps: &str, path: &Path) -> Result<Child> {
    crate::supervisor::command("ffmpeg")
        .args([
            "-nostdin",
            "-hide_banner",
            "-loglevel",
            "error",
            "-n",
            "-f",
            "rawvideo",
            "-pix_fmt",
            "rgb24",
            "-s",
            "1280x720",
            "-framerate",
            fps,
            "-i",
            "pipe:0",
            "-an",
        ])
        .args(extra)
        .arg(path)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .spawn()
        .context("Rendering requires ffmpeg on PATH")
}

impl Movie {
    pub(super) fn new(path: &Path, fps: u32, yaw: Option<f32>) -> Result<Self> {
        let video = [
            "-c:v",
            "libx264",
            "-threads",
            "2",
            "-preset",
            "veryfast",
            "-crf",
            "17",
            "-pix_fmt",
            "yuv420p",
            "-movflags",
            "+faststart",
            "-f",
            "mp4",
        ];
        Ok(Self::with(
            Output::Video(encoder(&video, &fps.to_string(), path)?),
            yaw,
        ))
    }
    /// Keep only the last frame and save it as a PNG on finish.
    pub(super) fn still(path: &Path) -> Self {
        Self::with(Output::Still(path.into()), None)
    }
    fn with(output: Output, yaw: Option<f32>) -> Self {
        Self {
            output,
            framing: None,
            yaw,
            rgb: vec![0; W * H * 3],
            depth: vec![0.; W * H],
            fragments: Vec::new(),
            textures: HashMap::new(),
            fonts: None,
        }
    }
    pub(super) fn load(&mut self, images: &[ImageData]) -> Result<()> {
        for image in images {
            let rgba = STANDARD.decode(&image.data).context("Invalid image data")?;
            let (width, height) = (image.width as usize, image.height as usize);
            ensure!(rgba.len() == width * height * 4, "Invalid image length");
            self.textures.insert(
                image.id,
                Texture {
                    width,
                    height,
                    rgba,
                },
            );
        }
        Ok(())
    }
    pub(super) fn push(&mut self, sample: &Sample) -> Result<()> {
        let s = &sample.scene;
        self.load(s.images.as_deref().unwrap_or_default())?;
        let cam = Camera::new(s, &mut self.framing, self.yaw);
        self.depth.fill(f32::NEG_INFINITY);
        for (y, row) in self
            .rgb
            .as_chunks_mut::<{ W * 3 }>()
            .0
            .iter_mut()
            .enumerate()
        {
            let t = (y * 24 / H) as u8;
            for px in row.as_chunks_mut::<3>().0 {
                px.copy_from_slice(&[207 + t, 220 + t, 230 + t]);
            }
        }
        let textures = std::mem::take(&mut self.textures);
        for p in &s.parts {
            if p.opacity > 0. {
                self.part(&cam, p);
            }
            for (layer, d) in p.decals.iter().flatten().enumerate() {
                if let Some(canvas) = &d.canvas {
                    let texture = canvas.texture(&textures, &mut self.fonts);
                    self.surface(&cam, p, d, layer, &texture);
                } else if let Some(texture) = d.image.and_then(|id| textures.get(&id)) {
                    self.surface(&cam, p, d, layer, texture);
                }
            }
        }
        let mut boards: Vec<_> = s
            .billboards
            .iter()
            .flatten()
            .map(|b| (cam.eye(b.place(&cam)), b))
            .filter(|(eye, _)| cam.visible(*eye))
            .collect();
        // AlwaysOnTop sprites paint over the finished scene.
        boards.sort_by(|(a, x), (b, y)| x.top.cmp(&y.top).then(b.z.total_cmp(&a.z)));
        let top = boards.partition_point(|(_, b)| !b.top);
        for (i, (eye, b)) in boards.into_iter().enumerate() {
            if i == top {
                self.blend();
            }
            self.billboard(&cam, eye, b, &textures);
        }
        self.blend();
        if let Some(screen) = &s.screen {
            screen.draw(&mut self.rgb, &textures, &mut self.fonts);
        }
        self.textures = textures;
        if let Output::Video(child) = &mut self.output {
            let pipe = child.stdin.as_mut().unwrap();
            for _ in 0..sample.frames {
                pipe.write_all(&self.rgb)
                    .context("FFmpeg stopped accepting frames. Check libx264 support")?;
            }
        }
        Ok(())
    }
    fn part(&mut self, cam: &Camera, p: &Part) {
        let (center, basis, _) = frame(p);
        let color = Vec3::from(p.color).clamp(Vec3::ZERO, Vec3::ONE) * 255.;
        // The origin is on the slope of a wedge, so use an interior point.
        let interior = if p.shape == "Wedge" {
            basis * vec3(0., -0.25, 0.25)
        } else {
            Vec3::ZERO
        };
        mesh(&p.shape, |a, b, c| {
            let [a, b, c] = [a, b, c].map(|v| basis * v);
            let mut normal = (b - a).cross(c - a).normalize_or_zero();
            if normal.dot(a - interior) < 0. {
                normal = -normal
            }
            if !cam.faces(center + a, normal) {
                return;
            }
            let sun = sunlight(normal);
            let shade = color * (0.64 + 0.47 * sun) + vec3(5., 7., 11.) * (1. - sun);
            let alpha = p.opacity.clamp(0., 1.);
            let eye = [a, b, c].map(|v| cam.eye(center + v));
            self.triangle(cam, eye, [Vec2::ZERO; 3], &mut |_| Some((shade, alpha)));
        });
    }
    /// Roblox face orientation is approximated for side faces.
    fn surface(&mut self, cam: &Camera, p: &Part, d: &Surface, layer: usize, texture: &Texture) {
        let Some((n, u, v)) = face(&d.face) else {
            return;
        };
        let (center, basis, rot) = frame(p);
        let normal = (rot * n).normalize_or_zero();
        let lift = normal * (DECAL_LIFT + 0.001 * layer as f32);
        if !cam.faces(center + basis * n + lift, normal) {
            return;
        }
        let size = Vec3::from(p.size);
        let extent = vec2(size.dot(u.abs()), size.dot(v.abs()));
        let map = |q: Vec2| match d.tile {
            Some([tu, tv, ou, ov]) => (q * extent + vec2(ou, ov)) / vec2(tu, tv),
            None => q,
        };
        let light = (0.64 + 0.47 * sunlight(normal)).min(1.);
        let tint = Vec3::from(d.color).clamp(Vec3::ZERO, Vec3::ONE) * light;
        let (tw, th) = (texture.width as f32, texture.height as f32);
        let corners = [Vec2::ZERO, Vec2::X, Vec2::ONE, Vec2::Y].map(|q| {
            let c = n + u * (2. * q.x - 1.) + v * (2. * q.y - 1.);
            (cam.eye(center + basis * c + lift), map(q))
        });
        for [i, j, k] in [[0, 1, 2], [0, 2, 3]] {
            let tri = [corners[i], corners[j], corners[k]];
            self.triangle(cam, tri.map(|t| t.0), tri.map(|t| t.1), &mut |uv| {
                let t = texture.texel(uv.x.rem_euclid(1.) * tw, uv.y.rem_euclid(1.) * th);
                let alpha = t[3] / 255. * d.opacity;
                (alpha > 0.).then(|| (vec3(t[0], t[1], t[2]) * tint, alpha))
            });
        }
    }
    fn billboard(
        &mut self,
        cam: &Camera,
        eye: Vec3,
        b: &Billboard,
        textures: &HashMap<u32, Texture>,
    ) {
        let at = cam.screen(eye);
        let stud = cam.pixels_per_stud(eye.z);
        let canvas = vec2(b.size[0] * stud + b.size[1], b.size[2] * stud + b.size[3]);
        let origin = vec2(at.x, at.y) - canvas * 0.5;
        for (layer, item) in b.items.iter().enumerate() {
            let r = item.rect;
            let pos = origin + vec2(r[0] * canvas.x + r[1], r[2] * canvas.y + r[3]);
            let size = vec2(r[4] * canvas.x + r[5], r[6] * canvas.y + r[7]);
            if size.min_element() <= 0. {
                continue;
            }
            let (sin, cos) = item.rotation.to_radians().sin_cos();
            let middle = pos + size * 0.5;
            // Later items sit a hair nearer, so they cover earlier ones.
            let depth = at.z + at.z.abs() * 1e-6 * layer as f32;
            let corners = [Vec2::ZERO, Vec2::X, Vec2::ONE, Vec2::Y].map(|q| {
                let d = (q - 0.5) * size;
                let p = middle + vec2(d.x * cos - d.y * sin, d.x * sin + d.y * cos);
                (vec4(p.x, p.y, depth, 1.), q)
            });
            let tint = Vec3::from(item.color).clamp(Vec3::ZERO, Vec3::ONE);
            let texture = match item.image {
                Some(id) => match textures.get(&id) {
                    Some(t) => Some(t),
                    None => continue,
                },
                None => None,
            };
            for [i, j, k] in [[0, 1, 2], [0, 2, 3]] {
                let tri = [corners[i], corners[j], corners[k]];
                self.raster(tri.map(|t| t.0), tri.map(|t| t.1), !b.top, &mut |uv| {
                    sprite(item, tint, texture, uv)
                });
            }
        }
    }
    /// Clip a triangle in eye space against the near plane, then draw it.
    fn triangle(
        &mut self,
        cam: &Camera,
        eye: [Vec3; 3],
        uv: [Vec2; 3],
        shade: &mut dyn FnMut(Vec2) -> Option<(Vec3, f32)>,
    ) {
        let mut poly: Vec<(Vec3, Vec2)> = Vec::with_capacity(4);
        for i in 0..3 {
            let (a, b) = ((eye[i], uv[i]), (eye[(i + 1) % 3], uv[(i + 1) % 3]));
            let (ia, ib) = (cam.visible(a.0), cam.visible(b.0));
            if ia {
                poly.push(a);
            }
            if ia != ib {
                let t = (NEAR - a.0.z) / (b.0.z - a.0.z);
                poly.push((a.0.lerp(b.0, t), a.1.lerp(b.1, t)));
            }
        }
        for i in 1..poly.len().saturating_sub(1) {
            let tri = [poly[0], poly[i], poly[i + 1]];
            self.raster(tri.map(|t| cam.screen(t.0)), tri.map(|t| t.1), true, shade);
        }
    }
    /// Screen vertices hold x, y, a depth that grows toward the camera, and a
    /// weight that makes texture coordinates perspective correct.
    fn raster(
        &mut self,
        [a, b, c]: [Vec4; 3],
        uv: [Vec2; 3],
        test: bool,
        shade: &mut dyn FnMut(Vec2) -> Option<(Vec3, f32)>,
    ) {
        let min = a.min(b).min(c).floor().max(Vec4::ZERO);
        let max = a
            .max(b)
            .max(c)
            .ceil()
            .min(vec4(W as f32, H as f32, f32::MAX, f32::MAX));
        let u = b - a;
        let v = c - a;
        let det = u.x * v.y - v.x * u.y;
        if det.abs() < 1e-6 || !det.is_finite() {
            return;
        }
        let dx = vec3(v.y, -u.y, u.y - v.y) / det;
        let dy = vec3(-v.x, u.x, v.x - u.x) / det;
        let weight = vec3(b.w, c.w, a.w);
        let (us, vs) = (
            vec3(uv[1].x, uv[2].x, uv[0].x),
            vec3(uv[1].y, uv[2].y, uv[0].y),
        );
        let (us, vs) = (us * weight, vs * weight);
        let depth = vec3(b.z, c.z, a.z);
        for y in min.y as usize..max.y as usize {
            let mut bary = Vec3::Z + dx * (min.x + 0.5 - a.x) + dy * (y as f32 + 0.5 - a.y);
            for x in min.x as usize..max.x as usize {
                if bary.min_element() >= -0.00001 {
                    let i = y * W + x;
                    let z = bary.dot(depth);
                    if !test || z > self.depth[i] {
                        let q = bary.dot(weight);
                        let at = vec2(bary.dot(us), bary.dot(vs)) / q;
                        if let Some((color, alpha)) = shade(at) {
                            if test && alpha < 1. {
                                self.fragments.push(Fragment {
                                    pixel: i as u32,
                                    depth: z,
                                    color,
                                    alpha,
                                });
                            } else {
                                if test {
                                    self.depth[i] = z;
                                }
                                mix(&mut self.rgb, i, color, alpha);
                            }
                        }
                    }
                }
                bary += dx;
            }
        }
        if self.fragments.len() > MAX_FRAGMENTS {
            self.blend();
        }
    }
    fn blend(&mut self) {
        self.fragments
            .sort_by(|a, b| a.pixel.cmp(&b.pixel).then(a.depth.total_cmp(&b.depth)));
        for f in self.fragments.drain(..) {
            if f.depth > self.depth[f.pixel as usize] {
                mix(&mut self.rgb, f.pixel as usize, f.color, f.alpha);
            }
        }
    }
    pub(super) fn finish(mut self) -> Result<()> {
        if let Output::Still(path) = &self.output {
            let still = [
                "-frames:v",
                "1",
                "-c:v",
                "png",
                "-f",
                "image2",
                "-update",
                "1",
            ];
            let mut child = encoder(&still, "1", path)?;
            let sent = child.stdin.as_mut().unwrap().write_all(&self.rgb);
            close(&mut child, "PNG")?;
            return sent.context("FFmpeg stopped accepting the frame");
        }
        if let Output::Video(child) = &mut self.output {
            close(child, "libx264")?;
        }
        Ok(())
    }
}
impl Drop for Movie {
    fn drop(&mut self) {
        if let Output::Video(child) = &mut self.output {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

fn close(child: &mut Child, codec: &str) -> Result<()> {
    child.stdin.take();
    let status = child.wait()?;
    ensure!(
        status.success(),
        "FFmpeg failed ({status}). Check {codec} support"
    );
    Ok(())
}
fn mix(rgb: &mut [u8], pixel: usize, color: Vec3, alpha: f32) {
    let px = &mut rgb[pixel * 3..][..3];
    for k in 0..3 {
        px[k] = (color[k] * alpha + px[k] as f32 * (1. - alpha)) as u8
    }
}
fn sunlight(normal: Vec3) -> f32 {
    normal.dot(vec3(-0.38, 0.84, 0.38)).max(0.)
}
/// World center, scaled basis from the unit cube, and rotation of a part.
fn frame(p: &Part) -> (Vec3, Mat3, Mat3) {
    let t = p.transform;
    let rot = Mat3::from_cols_array(t[3..].try_into().unwrap()).transpose();
    let basis = rot * Mat3::from_diagonal(Vec3::from(p.size) * 0.5);
    (Vec3::from_slice(&t), basis, rot)
}
/// Outward normal and the directions in which a face's image reads right and down.
fn face(name: &str) -> Option<(Vec3, Vec3, Vec3)> {
    Some(match name {
        "Top" => (Vec3::Y, Vec3::X, Vec3::Z),
        "Bottom" => (-Vec3::Y, Vec3::X, -Vec3::Z),
        "Right" => (Vec3::X, -Vec3::Z, -Vec3::Y),
        "Left" => (-Vec3::X, Vec3::Z, -Vec3::Y),
        "Back" => (Vec3::Z, Vec3::X, -Vec3::Y),
        "Front" => (-Vec3::Z, -Vec3::X, -Vec3::Y),
        _ => return None,
    })
}
fn sprite(item: &Item, tint: Vec3, texture: Option<&Texture>, uv: Vec2) -> Option<(Vec3, f32)> {
    let Some(texture) = texture else {
        return Some((tint * 255., item.opacity));
    };
    let full = [0., 0., texture.width as f32, texture.height as f32];
    let [x, y, w, h] = match item.source {
        Some(s) if s[2] != 0. && s[3] != 0. => s,
        _ => full,
    };
    // A negative ImageRectSize mirrors the sprite.
    let pick = |start: f32, size: f32, t: f32| {
        let (low, high) = (start.min(start + size), start.max(start + size) - 1.);
        (start + size * t).floor().clamp(low, high.max(low))
    };
    let t = texture.texel(pick(x, w, uv.x), pick(y, h, uv.y));
    let alpha = t[3] / 255. * item.opacity;
    (alpha > 0.).then(|| (vec3(t[0], t[1], t[2]) * tint, alpha))
}

impl Billboard {
    fn place(&self, cam: &Camera) -> Vec3 {
        let (right, up, back) = cam.axes();
        let [x, y, z] = self.offset;
        Vec3::from(self.anchor) + right * x + up * y + back * z
    }
}

/// Eye space is x right, y down and z forward.
enum Camera {
    Ortho {
        axes: Mat3,
        center: Vec3,
        scale: f32,
    },
    Perspective {
        rot: Mat3,
        origin: Vec3,
        focal: f32,
    },
}
impl Camera {
    fn new(scene: &Scene, framing: &mut Option<(Vec3, f32)>, yaw: Option<f32>) -> Self {
        if let (Some(p), None) = (&scene.perspective, yaw) {
            let t = p.transform;
            return Self::Perspective {
                rot: Mat3::from_cols_array(t[3..].try_into().unwrap()).transpose(),
                origin: Vec3::from_slice(&t),
                focal: H as f32 * 0.5 / (p.fov.to_radians() * 0.5).tan(),
            };
        }
        let (sy, cy) = yaw.or(scene.yaw).unwrap_or(34.).to_radians().sin_cos();
        let (sp, cp) = scene.pitch.unwrap_or(28.).to_radians().sin_cos();
        let axes = Mat3::from_cols(
            vec3(cy, 0., -sy),
            vec3(sy * sp, -cp, cy * sp),
            vec3(sy * cp, sp, cy * cp),
        )
        .transpose();
        if framing.is_none() && !scene.parts.is_empty() {
            let mut lo = Vec3::splat(f32::INFINITY);
            let mut hi = -lo;
            for p in &scene.parts {
                let (center, _, rot) = frame(p);
                let extent = (axes * rot).abs() * Vec3::from(p.size) * 0.5;
                let pos = axes * center;
                lo = lo.min(pos - extent);
                hi = hi.max(pos + extent);
            }
            let size = hi - lo;
            *framing = Some((
                axes.transpose() * ((lo + hi) * 0.5),
                1.25 * size.y.max(size.x * H as f32 / W as f32).max(8.),
            ));
        }
        let (center, h) = framing.unwrap_or((Vec3::ZERO, 16.));
        Self::Ortho {
            axes,
            center: scene.center.map(Vec3::from).unwrap_or(center),
            scale: H as f32 / scene.height.unwrap_or(h),
        }
    }
    fn eye(&self, p: Vec3) -> Vec3 {
        match self {
            Self::Ortho { axes, center, .. } => {
                let v = *axes * (p - *center);
                vec3(v.x, v.y, -v.z)
            }
            Self::Perspective { rot, origin, .. } => {
                let v = rot.transpose() * (p - *origin);
                vec3(v.x, -v.y, -v.z)
            }
        }
    }
    fn visible(&self, eye: Vec3) -> bool {
        matches!(self, Self::Ortho { .. }) || eye.z >= NEAR
    }
    fn screen(&self, eye: Vec3) -> Vec4 {
        let middle = vec2(W as f32, H as f32) * 0.5;
        match self {
            Self::Ortho { scale, .. } => {
                let p = middle + vec2(eye.x, eye.y) * *scale;
                vec4(p.x, p.y, -eye.z, 1.)
            }
            Self::Perspective { focal, .. } => {
                let z = eye.z.max(NEAR);
                let p = middle + vec2(eye.x, eye.y) * (*focal / z);
                vec4(p.x, p.y, 1. / z, 1. / z)
            }
        }
    }
    fn pixels_per_stud(&self, distance: f32) -> f32 {
        match self {
            Self::Ortho { scale, .. } => *scale,
            Self::Perspective { focal, .. } => *focal / distance.max(NEAR),
        }
    }
    fn faces(&self, point: Vec3, normal: Vec3) -> bool {
        match self {
            Self::Ortho { axes, .. } => normal.dot(axes.row(2)) > 0.,
            Self::Perspective { origin, .. } => normal.dot(*origin - point) > 0.,
        }
    }
    fn axes(&self) -> (Vec3, Vec3, Vec3) {
        match self {
            Self::Ortho { axes, .. } => (axes.row(0), -axes.row(1), axes.row(2)),
            Self::Perspective { rot, .. } => (rot.col(0), rot.col(1), rot.col(2)),
        }
    }
}
fn mesh(shape: &str, mut tri: impl FnMut(Vec3, Vec3, Vec3)) {
    if shape == "Cylinder" || shape == "Ball" {
        let ball = shape == "Ball";
        let rings = if ball { 12 } else { 1 };
        let point = |i: usize, j: usize| {
            let (y, z) = (std::f32::consts::TAU * i as f32 / 24.).sin_cos();
            let (x, r) = if ball {
                (std::f32::consts::PI * (j as f32 / rings as f32 - 0.5)).sin_cos()
            } else {
                (2. * j as f32 - 1., 1.)
            };
            vec3(x, y * r, z * r)
        };
        for i in 0..24 {
            for j in 0..rings {
                let (a, b, c, d) = (
                    point(i, j),
                    point(i + 1, j),
                    point(i + 1, j + 1),
                    point(i, j + 1),
                );
                tri(a, b, c);
                tri(a, c, d);
                if !ball {
                    tri(-Vec3::X, a, b);
                    tri(Vec3::X, c, d);
                }
            }
        }
    } else {
        let vertices: [Vec3; 8] = std::array::from_fn(|i| {
            let x = if i & 1 == 0 { -1. } else { 1. };
            let y = if i & 2 == 0 { -1. } else { 1. };
            let z = if i & 4 == 0 && !(shape == "Wedge" && y > 0.) {
                -1.
            } else {
                1.
            };
            vec3(x, y, z)
        });
        for [a, b, c, d] in [
            [0, 1, 3, 2],
            [4, 5, 7, 6],
            [0, 1, 5, 4],
            [2, 3, 7, 6],
            [0, 2, 6, 4],
            [1, 3, 7, 5],
        ] {
            tri(vertices[a], vertices[b], vertices[c]);
            tri(vertices[a], vertices[c], vertices[d]);
        }
    }
}
