use serde_json::Value;
use std::{collections::HashSet, fs, path::Path, process::Command};

const MOVE: &str = r#"
local p=Instance.new("Part")
p.Name="Parcel"
p.Color=Color3.fromRGB(240,60,20)
p.Parent=workspace
task.wait(0.2)
p.CFrame=CFrame.new(2,0,0)
task.wait(0.1)
p:Destroy()
"#;
fn run(dir: &Path, args: &[&str], success: bool) -> Value {
    let out = Command::new(env!("CARGO_BIN_EXE_rbx-headless"))
        .current_dir(dir)
        .args(["--empty", "--json", "--fps", "10"])
        .args(args)
        .output()
        .unwrap();
    assert_eq!(out.status.success(), success, "{out:?}");
    serde_json::from_slice(&out.stdout).unwrap()
}
fn path(r: &Value) -> &str {
    r["results"][0]["capture"]["path"].as_str().unwrap()
}
fn play(dir: &Path, input: &str, output: &str, ok: bool) {
    let result = Command::new(env!("CARGO_BIN_EXE_rbx-headless"))
        .current_dir(dir)
        .args(["replay", input, "-o", output])
        .output()
        .unwrap();
    assert_eq!(result.status.success(), ok, "{result:?}");
}
#[test]
fn default_run_writes_nothing_even_with_output_options() {
    let tmp = tempfile::tempdir().unwrap();
    for args in [
        vec!["-e", MOVE],
        vec!["--capture", "off", "--capture-dir", "clips", "-e", MOVE],
    ] {
        let r = run(tmp.path(), &args, true);
        assert!(r["results"][0].get("capture").is_none());
        assert_eq!(tmp.path().read_dir().unwrap().count(), 0);
    }
}
#[test]
fn replay_records_motion_removal_and_parallel_seeds() {
    let tmp = tempfile::tempdir().unwrap();
    let r = run(
        tmp.path(),
        &[
            "--capture",
            "replay",
            "--repeat",
            "4",
            "--jobs",
            "4",
            "-e",
            MOVE,
        ],
        true,
    );
    let mut paths = HashSet::new();
    for row in r["results"].as_array().unwrap() {
        let path = row["capture"]["path"].as_str().unwrap();
        assert!(paths.insert(path));
        let lines: Vec<Value> = fs::read_to_string(path)
            .unwrap()
            .lines()
            .map(|s| serde_json::from_str(s).unwrap())
            .collect();
        assert_eq!(lines.len(), 4);
        assert_eq!(lines[0]["seed"], row["seed"]);
        assert_eq!(lines[0]["fps"], 10);
        assert_eq!(lines[1]["frames"], 2);
        assert_eq!(lines[1]["scene"]["parts"][0]["name"], "Parcel");
        assert_eq!(lines[2]["scene"]["parts"][0]["transform"][0], 2.0);
        assert_eq!(lines[3]["scene"]["parts"].as_array().unwrap().len(), 0);
    }
    assert_eq!(paths.len(), 4);
}
#[test]
fn records_assertions_and_rejects_overlong_runs() {
    let t = tempfile::tempdir().unwrap();
    let r = run(
        t.path(),
        &[
            "--capture",
            "replay",
            "-e",
            "local p=Instance.new('Part');p.Position=Vector3.new(4,5,6);p.Parent=workspace;error('expected')",
        ],
        false,
    );
    assert!(
        fs::read_to_string(path(&r))
            .unwrap()
            .contains("[4.0,5.0,6.0")
    );
    let r = run(
        t.path(),
        &["--capture", "replay", "-e", "task.wait(99999)"],
        false,
    );
    assert!(
        r["results"][0]["log"]
            .as_str()
            .unwrap()
            .contains("36000 frames")
    );
    assert!(r["results"][0].get("capture").is_none());
    assert_eq!(
        t.path().join(".rbx-headless").read_dir().unwrap().count(),
        1
    );
}
#[test]
fn invalid_inputs_never_overwrite_files() {
    let t = tempfile::tempdir().unwrap();
    fs::write(t.path().join("bad"), "{}\n").unwrap();
    play(t.path(), "bad", "new.mp4", false);
    assert!(!t.path().join("new.mp4").exists());
    let replay = run(t.path(), &["--capture", "replay", "-e", MOVE], true);
    play(t.path(), path(&replay), "bad", false);
    assert_eq!(fs::read_to_string(t.path().join("bad")).unwrap(), "{}\n");
}
#[test]
fn movie_matches_replay_and_shows_motion() {
    if Command::new("ffmpeg").arg("-version").output().is_err() {
        return;
    }
    let t = tempfile::tempdir().unwrap();
    let live = run(t.path(), &["--capture", "render", "-e", MOVE], true);
    let replay = run(t.path(), &["--capture", "replay", "-e", MOVE], true);
    play(t.path(), path(&replay), "offline.mp4", true);
    let decode = |name: &str| {
        let out = Command::new("ffmpeg")
            .current_dir(t.path())
            .args([
                "-v",
                "error",
                "-i",
                name,
                "-vf",
                "scale=128:72",
                "-pix_fmt",
                "rgb24",
                "-f",
                "rawvideo",
                "-",
            ])
            .output()
            .unwrap();
        assert!(out.status.success());
        out.stdout
    };
    let a = decode(path(&live));
    let n = 128 * 72 * 3;
    assert_eq!(a.len(), 4 * n);
    assert!(a == decode("offline.mp4"));
    assert!(a[..n] != a[2 * n..3 * n]);
    assert!(a[2 * n..3 * n] != a[3 * n..]);
}

#[test]
fn image_draws_client_sprites_decals_and_occlusion() {
    if Command::new("ffmpeg").arg("-version").output().is_err() {
        return;
    }
    let tmp = tempfile::tempdir().unwrap();
    let src = r#"
        local p = game.Players:GetPlayers()[1]
        headless.client(p, [[
            local function image(w, h, colors)
                local e = game:GetService("AssetService"):CreateEditableImage({ Size = Vector2.new(w, h) })
                local b = buffer.create(w * h * 4)
                for i, c in colors do buffer.writeu32(b, (i - 1) * 4, c) end
                e:WritePixelsBuffer(Vector2.zero, e.Size, b)
                return Content.fromObject(e)
            end
            local function block(pos, size, color, transparency)
                local part = Instance.new("Part")
                part.Anchored, part.Size, part.Position = true, size, pos
                part.Color, part.Transparency = color, transparency or 0
                part.Parent = workspace
                return part
            end
            local function sprite(pos, content, mirrored)
                local gui = Instance.new("BillboardGui")
                gui.Size = UDim2.fromScale(2, 2)
                local label = Instance.new("ImageLabel")
                label.BackgroundTransparency = 1
                label.Size = UDim2.fromScale(1, 1)
                label.ImageContent = content
                if mirrored then
                    label.ImageRectOffset, label.ImageRectSize = Vector2.new(2, 0), Vector2.new(-2, 1)
                end
                label.Parent = gui
                gui.Parent = block(pos, Vector3.one, Color3.new(), 1)
            end
            local redGreen = image(2, 1, { 0xff0000ff, 0xff00ff00 })
            block(Vector3.new(0, 0, -5), Vector3.new(8, 8, 1), Color3.new(0, 0, 1))
            sprite(Vector3.new(0, 0, 0), redGreen, false)
            sprite(Vector3.new(0, -2.5, 0), redGreen, true)
            sprite(Vector3.new(0, 3.2, -8), image(1, 1, { 0xffff00ff }), false)
            local decal = Instance.new("Decal")
            decal.Face = Enum.NormalId.Back
            decal.ColorMapContent = image(1, 1, { 0xff00ffff })
            decal.Parent = block(Vector3.new(3, 0, 0), Vector3.one, Color3.new(1, 1, 1))
            workspace.CurrentCamera.CFrame = CFrame.new(0, 0, 10)
            workspace.CurrentCamera.FieldOfView = 60
        ]])
    "#;
    let r = run(
        tmp.path(),
        &["--capture", "image", "--capture-player", "1", "-e", src],
        true,
    );
    assert!(path(&r).ends_with("render.png"));
    let out = Command::new("ffmpeg")
        .args(["-v", "error", "-i", path(&r)])
        .args(["-f", "rawvideo", "-pix_fmt", "rgb24", "-"])
        .output()
        .unwrap();
    assert_eq!(out.stdout.len(), 1280 * 720 * 3);
    let at = |x: usize, y: usize| &out.stdout[(y * 1280 + x) * 3..][..3];
    let (red, green) = ([255, 0, 0], [0, 255, 0]);
    assert_eq!((at(610, 360), at(670, 360)), (&red[..], &green[..]));
    assert_eq!((at(610, 515), at(670, 515)), (&green[..], &red[..]));
    let behind_wall = at(640, 250);
    assert!(
        behind_wall[2] > 150 && behind_wall[0] < 60,
        "{behind_wall:?}"
    );
    let decal = at(837, 360);
    assert!(
        decal[0] > 150 && decal[1] > 150 && decal[2] < 60,
        "{decal:?}"
    );
}
