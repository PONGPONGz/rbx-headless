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

const DRAWING: &str = r#"
    function solid(color, width, height)
        local e = game:GetService("AssetService"):CreateEditableImage({ Size = Vector2.new(width or 1, height or 1) })
        local b = buffer.create(e.Size.X * e.Size.Y * 4)
        for i = 0, buffer.len(b) - 4, 4 do buffer.writeu32(b, i, color) end
        e:WritePixelsBuffer(Vector2.zero, e.Size, b)
        return Content.fromObject(e)
    end
    function block(pos, size, color, transparency)
        local part = Instance.new("Part")
        part.Anchored, part.Size, part.Position = true, Vector3.new(size, size, 1), pos
        part.Color, part.Transparency = color or Color3.new(), transparency or 0
        part.Parent = workspace
        return part
    end
    function decal(part, color)
        local d = Instance.new("Decal")
        d.Face, d.ColorMapContent, d.Parent = Enum.NormalId.Back, solid(color), part
    end
    function sprite(color, parent, adornee)
        local gui = Instance.new("BillboardGui")
        gui.Size = UDim2.fromScale(2, 2)
        local label = Instance.new("ImageLabel")
        label.BackgroundTransparency, label.Size = 1, UDim2.fromScale(1, 1)
        label.ImageContent, label.Parent = solid(color), gui
        gui.Adornee, gui.Parent = adornee, parent
        return gui
    end
    RED, GREEN = 0xff0000ff, 0xff00ff00
    workspace.CurrentCamera.CFrame = CFrame.new(0, 0, 12)
    workspace.CurrentCamera.FieldOfView = 60
"#;

fn pixels(file: &str) -> Vec<u8> {
    let out = Command::new("ffmpeg")
        .args(["-v", "error", "-i", file, "-frames:v", "1"])
        .args(["-f", "rawvideo", "-pix_fmt", "rgb24", "-"])
        .output()
        .unwrap();
    assert_eq!(out.stdout.len(), 1280 * 720 * 3);
    out.stdout
}

#[test]
fn image_layers_decals_glass_and_billboards_by_distance() {
    if Command::new("ffmpeg").arg("-version").output().is_err() {
        return;
    }
    let tmp = tempfile::tempdir().unwrap();
    let src = format!(
        r#"headless.client(game.Players:GetPlayers()[1], [[{DRAWING}
            local clear = Color3.new()
            -- A near card listed before a far one.
            decal(block(Vector3.new(-4, 0, 5), 2, clear, 1), RED)
            decal(block(Vector3.new(-7.08, 0, 0), 6, clear, 1), GREEN)
            -- Blue glass in front of a red decal.
            decal(block(Vector3.zero, 4, Color3.new(1, 1, 1)), RED)
            block(Vector3.new(0, 0, 5), 1, Color3.new(0, 0, 1), 0.4)
            -- A far AlwaysOnTop sprite behind a near ordinary one.
            sprite(GREEN, block(Vector3.new(7.08, 0, 0), 1, clear, 1)).AlwaysOnTop = true
            sprite(RED, block(Vector3.new(3.84, 0, 5.5), 1, clear, 1))
            -- A cloned sprite, and PlayerGui sprites on a live and a removed part.
            sprite(RED):Clone().Parent = block(Vector3.new(0, 4, 0), 1, clear, 1)
            local gui = Instance.new("PlayerGui")
            gui.Parent = game.Players.LocalPlayer
            sprite(GREEN, gui, block(Vector3.new(4, -4, 0), 1, clear, 1))
            local removed = block(Vector3.new(0, -4, 0), 1, clear, 1)
            sprite(GREEN, gui, removed)
            removed.Parent = nil
            local bone = Instance.new("Bone")
            bone.Parent = block(Vector3.new(-4, -4, 0), 1, clear, 1)
            sprite(RED, bone)
        ]])"#
    );
    let r = run(
        tmp.path(),
        &["--capture", "image", "--capture-player", "1", "-e", &src],
        true,
    );
    let rgb = pixels(path(&r));
    let at = |x: usize, y: usize| &rgb[(y * 1280 + x) * 3..][..3];
    let is = |px: &[u8], k: usize| px[k] > 120 && (0..3).all(|j| j == k || px[j] < 60);
    let mut wrong = Vec::new();
    for (name, x, y, channel) in [
        ("near decal", 256, 360, 0),
        ("top sprite", 1008, 360, 1),
        ("cloned sprite", 640, 152, 0),
        ("PlayerGui sprite", 848, 568, 1),
        ("bone sprite", 432, 568, 0),
    ] {
        if !is(at(x, y), channel) {
            wrong.push(format!("{name}: {:?}", at(x, y)));
        }
    }
    let glass = at(640, 360);
    if !(glass[2] > glass[0] && glass[0] > 40) {
        wrong.push(format!("glass: {glass:?}"));
    }
    if at(640, 568)[0] < 200 {
        wrong.push(format!("removed adornee: {:?}", at(640, 568)));
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

#[test]
fn capture_player_must_join_and_keeps_its_view_after_leaving() {
    let tmp = tempfile::tempdir().unwrap();
    let capture = ["--capture", "replay", "--capture-player"];
    let r = run(
        tmp.path(),
        &[&capture[..], &["7", "-e", "workspace.Name = 'Workspace'"]].concat(),
        false,
    );
    assert!(
        r["results"][0]["log"]
            .as_str()
            .unwrap()
            .contains("Capture player 7 never joined"),
        "{r}"
    );
    let leaving = r#"
        for i, p in game.Players:GetPlayers() do
            headless.client(p, `local part = Instance.new("Part") part.Name = "View{i}" part.Parent = workspace`)
        end
        task.wait(0.1)
        headless.leave(game.Players:GetPlayers()[1])
        task.wait(0.2)
    "#;
    let r = run(
        tmp.path(),
        &[&capture[..], &["1", "--players", "2", "-e", leaving]].concat(),
        true,
    );
    let text = fs::read_to_string(path(&r)).unwrap();
    let last: Value = serde_json::from_str(text.lines().last().unwrap()).unwrap();
    assert_eq!(last["scene"]["parts"][0]["name"], "View1");
}

#[test]
fn replay_holds_several_large_images() {
    let tmp = tempfile::tempdir().unwrap();
    let src = format!(
        r#"headless.client(game.Players:GetPlayers()[1], [[{DRAWING}
            for i = 1, 3 do
                local part = block(Vector3.new(i * 5 - 10, 0, 0), 2, Color3.new(), 1)
                decal(part, RED)
                part.Decal.ColorMapContent = solid(RED, 1024, 1024)
            end
        ]])"#
    );
    let r = run(
        tmp.path(),
        &["--capture", "replay", "--capture-player", "1", "-e", &src],
        true,
    );
    if Command::new("ffmpeg").arg("-version").output().is_ok() {
        play(tmp.path(), path(&r), "big.mp4", true);
        let rgb = pixels(tmp.path().join("big.mp4").to_str().unwrap());
        let middle = &rgb[(360 * 1280 + 640) * 3..][..3];
        assert!(middle[0] > 120 && middle[1] < 60, "{middle:?}");
    }
}

#[test]
fn screen_layout_and_compositing() {
    let tmp = tempfile::tempdir().unwrap();
    let src = format!(
        r#"headless.client(game.Players:GetPlayers()[1], [[{DRAWING}
        local root = game.Players.LocalPlayer.PlayerGui
        local gui = Instance.new("ScreenGui",root)
        assert(gui.AbsoluteSize==Vector2.new(1280,662))
        gui.ScreenInsets=Enum.ScreenInsets.TopbarSafeInsets
        assert(gui.AbsoluteSize.Y==game:GetService("GuiService").TopbarInset.Height)
        assert(gui.AbsolutePosition.Y==0)
        gui.IgnoreGuiInset=true
        gui.DisplayOrder = 2
        local bg = Instance.new("Frame",gui)
        bg.Size = UDim2.fromScale(1,1)
        bg.BackgroundColor3 = Color3.new(1,0,0)
        assert(bg.Parent==gui and gui.Parent==root)
        assert(bg.AbsoluteSize==Vector2.new(1280,720))
        local list = Instance.new("UIListLayout",bg)
        list.Padding = UDim.new(0,10)
        list.SortOrder = Enum.SortOrder.LayoutOrder
        local first = Instance.new("Frame",bg)
        first.Size = UDim2.fromOffset(100,100)
        first.BackgroundColor3 = Color3.new(0,1,0)
        first.ClipsDescendants = true
        Instance.new("UICorner",first).CornerRadius=UDim.new(0,30)
        local image=Instance.new("ImageLabel",first)
        image.ImageContent=solid(0xffff0000)
        image.Position=UDim2.fromOffset(50,50)
        image.Size=UDim2.fromOffset(150,150)
        local text=Instance.new("TextLabel",bg)
        text.LayoutOrder=1
        text.Text="MENU"
        text.TextScaled=true
        text.Size=UDim2.fromOffset(200,60)
        text.BackgroundColor3=Color3.new()
        text.TextColor3=Color3.new(1,1,1)
        assert(text.AbsolutePosition==Vector2.new(0,110))
        local other=Instance.new("ScreenGui",root)
        Instance.new("Frame",other).Size=UDim2.fromScale(1,1)
        local hidden=Instance.new("Frame",bg)
        hidden.Visible=false
        hidden.Size=UDim2.fromScale(1,1)
    ]])"#
    );
    let r = run(
        tmp.path(),
        &["--capture", "image", "--capture-player", "1", "-e", &src],
        true,
    );
    if Command::new("ffmpeg").arg("-version").output().is_err() {
        return;
    }
    let rgb = pixels(path(&r));
    let pixel = |x: usize, y: usize| {
        let i = (y * 1280 + x) * 3;
        &rgb[i..i + 3]
    };
    assert_eq!(pixel(1, 1), [255, 0, 0]);
    assert_eq!(pixel(25, 25), [0, 255, 0]);
    assert_eq!(pixel(75, 75), [0, 0, 255]);
    assert_eq!(pixel(125, 75), [255, 0, 0]);
    assert!((112..168).any(|y| (2..198).any(|x| pixel(x, y)[1] > 200)));
}

#[test]
fn grid_and_text_sizes_survive_replay() {
    let tmp = tempfile::tempdir().unwrap();
    let src = r#"headless.runClients([[
 local gui=Instance.new("ScreenGui",game.Players.LocalPlayer.PlayerGui)
 gui.ScreenInsets=Enum.ScreenInsets.None
 local frame=Instance.new("Frame",gui)
 frame.Size=UDim2.fromOffset(240,240)
 local grid=Instance.new("UIGridLayout",frame)
 grid.CellSize=UDim2.fromOffset(100,80)
 grid.CellPadding=UDim2.fromOffset(12,8)
 for i=1,3 do
 local item=Instance.new("Frame",frame)
 item.LayoutOrder=i
 if i==3 then assert(item.AbsolutePosition==Vector2.new(0,88),tostring(item.AbsolutePosition)) end
 end
 assert(grid.AbsoluteContentSize==Vector2.new(212,168),tostring(grid.AbsoluteContentSize))
 local t=Instance.new("TextLabel",gui)
 t.Size=UDim2.fromOffset(0,0)
 t.AutomaticSize=Enum.AutomaticSize.XY
 t.TextSize=24
 t.Text="Missions"
 assert(t.TextBounds.X>20 and t.TextBounds==t.AbsoluteSize,tostring(t.TextBounds))
 ]])"#;
    let r = run(
        tmp.path(),
        &["--capture", "replay", "--capture-player", "1", "-e", src],
        true,
    );
    assert!(fs::read_to_string(path(&r)).unwrap().contains("Missions"));
    if Command::new("ffmpeg").arg("-version").output().is_ok() {
        play(tmp.path(), path(&r), "ui.mp4", true)
    }
}

#[test]
fn surface_gui_text_projects_onto_transparent_part_and_replays() {
    let tmp = tempfile::tempdir().unwrap();
    let src = r#"headless.runClients([[
        workspace.CurrentCamera.CFrame=CFrame.new(0,0,12)
        workspace.CurrentCamera.FieldOfView=60
        local part=Instance.new("Part",workspace)
        part.Anchored=true
        part.Size=Vector3.new(4,4,1)
        part.Transparency=1
        local gui=Instance.new("SurfaceGui",game.Players.LocalPlayer.PlayerGui)
        gui.Adornee=part
        gui.Face=Enum.NormalId.Back
        gui.SizingMode=Enum.SurfaceGuiSizingMode.PixelsPerStud
        gui.PixelsPerStud=16
        local plus=Instance.new("TextLabel",gui)
        plus.Size=UDim2.fromScale(1,1)
        plus.BackgroundTransparency=1
        plus.Text="+"
        plus.TextColor3=Color3.new(1,0,0)
        plus.TextSize=32
        assert(plus.AbsoluteSize==Vector2.new(64,64))
        local disabled=Instance.new("SurfaceGui",part)
        disabled.Enabled=false
        disabled.Face=gui.Face
        Instance.new("Frame",disabled).Size=UDim2.fromScale(1,1)
    ]])"#;
    for mode in ["image", "replay"] {
        let r = run(
            tmp.path(),
            &["--capture", mode, "--capture-player", "1", "-e", src],
            true,
        );
        if Command::new("ffmpeg").arg("-version").output().is_err() {
            continue;
        }
        let rgb = if mode == "image" {
            pixels(path(&r))
        } else {
            play(tmp.path(), path(&r), "panel.mp4", true);
            pixels(tmp.path().join("panel.mp4").to_str().unwrap())
        };
        let red = rgb
            .chunks_exact(3)
            .enumerate()
            .filter(|(_, c)| c[0] > 180 && c[1] < 80 && c[2] < 80)
            .map(|(i, _)| i)
            .collect::<Vec<_>>();
        assert!(red.len() > 50);
        assert!(
            red.iter()
                .all(|i| (585..695).contains(&(i % 1280)) && (305..415).contains(&(i / 1280)))
        );
    }
}
