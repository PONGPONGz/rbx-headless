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
fn pointer_center_matches_capture_and_screen_ray() {
    let tmp = tempfile::tempdir().unwrap();
    let src = r#"
        headless.viewport = Vector2.new(800, 500)
        local p = game.Players.Player1
        local world = headless.clientGame(p)
        local gui = Instance.new("ScreenGui", world.Players.LocalPlayer.PlayerGui)
        local b = Instance.new("TextButton", gui)
        b.Position = UDim2.fromScale(0.5, 0.5)
        b.Size = UDim2.fromOffset(100, 50)
        local uis = world:GetService("UserInputService")
        local point
        b.Activated:Connect(function(i) point = i.Position end)
        headless.tap(p, b)
        local pixel = b.AbsolutePosition + b.AbsoluteSize / 2
        assert(pixel == Vector2.new(450, 304) and uis:GetMouseLocation() == pixel)
        assert(point == Vector3.new(450, 246, 0))
        local cam = world.Workspace.CurrentCamera
        local ray = cam:ScreenPointToRay(point.X, point.Y)
        assert(ray.Direction == cam:ViewportPointToRay(pixel.X, pixel.Y).Direction)
        local screen = cam:WorldToScreenPoint(ray.Origin + ray.Direction * 10)
        assert(math.abs(screen.X - point.X) + math.abs(screen.Y - point.Y) < 0.001)
    "#;
    let r = run(
        tmp.path(),
        &["--capture", "replay", "--capture-player", "1", "-e", src],
        true,
    );
    let replay = fs::read_to_string(path(&r)).unwrap();
    let frame: Value = serde_json::from_str(replay.lines().last().unwrap()).unwrap();
    let screen = &frame["scene"]["screen"];
    assert_eq!(screen["viewport"], serde_json::json!([800.0, 500.0]));
    assert_eq!(
        screen["items"][0]["rect"],
        serde_json::json!([450.0, 304.0, 100.0, 50.0])
    );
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
    let has_ffmpeg = Command::new("ffmpeg").arg("-version").output().is_ok();
    let mode = if has_ffmpeg { "image" } else { "replay" };
    let r = run(
        tmp.path(),
        &["--capture", mode, "--capture-player", "1", "-e", &src],
        true,
    );
    if !has_ffmpeg {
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
    let has_ffmpeg = Command::new("ffmpeg").arg("-version").output().is_ok();
    for mode in ["image", "replay"] {
        if mode == "image" && !has_ffmpeg {
            continue;
        }
        let r = run(
            tmp.path(),
            &["--capture", mode, "--capture-player", "1", "-e", src],
            true,
        );
        if !has_ffmpeg {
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

#[test]
fn automatic_size_wrapped_and_scaled_text_do_not_collapse() {
    let tmp = tempfile::tempdir().unwrap();
    let src = r#"headless.runClients([[
        local gui = Instance.new("ScreenGui", game.Players.LocalPlayer.PlayerGui)
        gui.ScreenInsets = Enum.ScreenInsets.None
        local wrapped = Instance.new("TextLabel", gui)
        wrapped.Size = UDim2.fromOffset(0, 0)
        wrapped.AutomaticSize = Enum.AutomaticSize.XY
        wrapped.TextWrapped = true
        wrapped.TextSize = 24
        wrapped.Text = "Missions"
        assert(
            wrapped.AbsoluteSize.X > wrapped.AbsoluteSize.Y * 2,
            "wrapped auto-size collapsed: " .. tostring(wrapped.AbsoluteSize)
        )
        local scaled = Instance.new("TextLabel", gui)
        scaled.Size = UDim2.fromOffset(200, 0)
        scaled.AutomaticSize = Enum.AutomaticSize.Y
        scaled.TextScaled = true
        scaled.Text = "Title"
        assert(
            scaled.AbsoluteSize.Y >= 20,
            "scaled auto-size collapsed: " .. tostring(scaled.AbsoluteSize)
        )
    ]])"#;
    run(tmp.path(), &["-e", src], true);
}

#[test]
fn large_pixels_per_stud_surface_gui_downscales_without_failing() {
    if Command::new("ffmpeg").arg("-version").output().is_err() {
        return;
    }
    let tmp = tempfile::tempdir().unwrap();
    let src = r#"headless.runClients([[
        workspace.CurrentCamera.CFrame = CFrame.new(0, 0, 20)
        local part = Instance.new("Part", workspace)
        part.Anchored = true
        part.Size = Vector3.new(400, 10, 1)
        local gui = Instance.new("SurfaceGui", part)
        gui.Face = Enum.NormalId.Back
        gui.SizingMode = Enum.SurfaceGuiSizingMode.PixelsPerStud
        gui.PixelsPerStud = 50
        local f = Instance.new("Frame", gui)
        f.Size = UDim2.fromScale(1, 1)
        f.BackgroundColor3 = Color3.new(1, 0, 0)
    ]])"#;
    run(
        tmp.path(),
        &["--capture", "image", "--capture-player", "1", "-e", src],
        true,
    );
}

#[test]
fn text_size_constraint_stays_unscaled_under_ui_scale() {
    let tmp = tempfile::tempdir().unwrap();
    let src = r#"headless.runClients([[
        local gui = Instance.new("ScreenGui", game.Players.LocalPlayer.PlayerGui)
        gui.ScreenInsets = Enum.ScreenInsets.None
        local a = Instance.new("TextLabel", gui)
        a.Size = UDim2.fromOffset(400, 100)
        a.TextScaled = false
        a.TextSize = 48
        a.Text = "Hello"
        local c1 = Instance.new("UITextSizeConstraint", a)
        c1.MaxTextSize = 16
        assert(a.TextBounds.Y < 28, "unscaled max constraint ignored: " .. tostring(a.TextBounds))

        local scaledBounds = {}
        for i, s in { 0.5, 1, 2 } do
            local f = Instance.new("Frame", gui)
            f.Size = UDim2.fromOffset(300, 60)
            f.Position = UDim2.fromOffset(20, 20 + i * 100)
            Instance.new("UIScale", f).Scale = s
            local l = Instance.new("TextLabel", f)
            l.Size = UDim2.fromScale(1, 1)
            l.Text = "Sample"
            l.TextScaled = true
            local c = Instance.new("UITextSizeConstraint", l)
            c.MinTextSize = 12
            c.MaxTextSize = 20
            scaledBounds[i] = l.TextBounds
        end
        assert(
            scaledBounds[1] == scaledBounds[2] and scaledBounds[2] == scaledBounds[3],
            "UITextSizeConstraint should not scale with UIScale: "
                .. tostring(scaledBounds[1])
                .. " / "
                .. tostring(scaledBounds[2])
                .. " / "
                .. tostring(scaledBounds[3])
        )

        local holder = Instance.new("Frame", gui)
        holder.Size = UDim2.fromOffset(400, 100)
        Instance.new("UIScale", holder).Scale = 2
        local plain = Instance.new("TextLabel", holder)
        plain.Size = UDim2.fromOffset(200, 50)
        plain.TextScaled = false
        plain.TextSize = 18
        plain.Text = "Hello"
        assert(plain.TextBounds.Y > 30, "plain TextSize should grow with UIScale: " .. tostring(plain.TextBounds))
        local c2 = Instance.new("UITextSizeConstraint", plain)
        c2.MinTextSize = 10
        c2.MaxTextSize = 20
        assert(plain.TextBounds.Y < 30, "constraint should cap scaled TextSize: " .. tostring(plain.TextBounds))
    ]])"#;
    run(tmp.path(), &["-e", src], true);
}

#[test]
fn screen_image_sprite_zero_size_and_mirrored_rect() {
    if Command::new("ffmpeg").arg("-version").output().is_err() {
        return;
    }
    let tmp = tempfile::tempdir().unwrap();
    let src = format!(
        r#"headless.client(game.Players:GetPlayers()[1], [[{DRAWING}
        local gui = Instance.new("ScreenGui", game.Players.LocalPlayer.PlayerGui)
        gui.ScreenInsets = Enum.ScreenInsets.None
        local assets = game:GetService("AssetService")
        local img = assets:CreateEditableImage({{ Size = Vector2.new(2, 2) }})
        local buf = buffer.create(16)
        buffer.writeu32(buf, 0, RED)
        buffer.writeu32(buf, 4, 0xffff0000)
        buffer.writeu32(buf, 8, RED)
        buffer.writeu32(buf, 12, 0xffff0000)
        img:WritePixelsBuffer(Vector2.zero, Vector2.new(2, 2), buf)
        local content = Content.fromObject(img)

        local full = Instance.new("ImageLabel", gui)
        full.BackgroundTransparency = 1
        full.Position = UDim2.fromOffset(0, 0)
        full.Size = UDim2.fromOffset(100, 100)
        full.ImageContent = content
        full.ImageRectOffset = Vector2.new(1, 0)
        full.ImageRectSize = Vector2.zero

        local mirrored = Instance.new("ImageLabel", gui)
        mirrored.BackgroundTransparency = 1
        mirrored.Position = UDim2.fromOffset(200, 0)
        mirrored.Size = UDim2.fromOffset(100, 100)
        mirrored.ImageContent = content
        mirrored.ImageRectOffset = Vector2.new(1, 0)
        mirrored.ImageRectSize = Vector2.new(-1, 2)
    ]])"#
    );
    let r = run(
        tmp.path(),
        &["--capture", "image", "--capture-player", "1", "-e", &src],
        true,
    );
    let rgb = pixels(path(&r));
    let pixel = |x: usize, y: usize| {
        let i = (y * 1280 + x) * 3;
        &rgb[i..i + 3]
    };
    assert_eq!(
        pixel(10, 50),
        [255, 0, 0],
        "zero ImageRectSize should ignore ImageRectOffset"
    );
    assert_eq!(
        pixel(200, 50),
        [255, 0, 0],
        "mirrored ImageRectSize should stay inside sprite bounds"
    );
}

#[test]
fn screen_validation_rejects_non_finite_optional_floats() {
    let tmp = tempfile::tempdir().unwrap();
    for (name, body) in [
        (
            "stroke",
            r#"local f = Instance.new("Frame", gui); f.Size = UDim2.fromOffset(40, 40)
               local s = Instance.new("UIStroke", f); s.Thickness = math.huge"#,
        ),
        (
            "gradient",
            r#"local f = Instance.new("Frame", gui); f.Size = UDim2.fromOffset(40, 40)
               local g = Instance.new("UIGradient", f); g.Offset = Vector2.new(0/0, 0)"#,
        ),
        (
            "text_outline",
            r#"local t = Instance.new("TextLabel", gui); t.Size = UDim2.fromOffset(80, 40); t.Text = "Hi"
               local s = Instance.new("UIStroke", t); s.ApplyStrokeMode = Enum.ApplyStrokeMode.Contextual; s.Thickness = 0/0"#,
        ),
    ] {
        let src = format!(
            r#"headless.runClients([[
                local gui = Instance.new("ScreenGui", game.Players.LocalPlayer.PlayerGui)
                {body}
            ]])"#
        );
        let r = run(
            tmp.path(),
            &["--capture", "replay", "--capture-player", "1", "-e", &src],
            false,
        );
        assert_eq!(
            r["results"][0]["passed"], false,
            "expected {name} non-finite float to fail validation: {r}"
        );
    }
}

#[test]
fn clips_descendants_handles_cancelled_and_full_turn_rotations() {
    if Command::new("ffmpeg").arg("-version").output().is_err() {
        return;
    }
    let tmp = tempfile::tempdir().unwrap();
    let src = r#"headless.runClients([[
        local gui = Instance.new("ScreenGui", game.Players.LocalPlayer.PlayerGui)
        gui.ScreenInsets = Enum.ScreenInsets.None
        local bg = Instance.new("Frame", gui)
        bg.Size = UDim2.fromScale(1, 1)
        bg.BackgroundColor3 = Color3.new(0, 0, 0)

        local parent = Instance.new("Frame", bg)
        parent.Position = UDim2.fromOffset(0, 0)
        parent.Size = UDim2.fromOffset(200, 200)
        parent.Rotation = 90
        parent.BackgroundTransparency = 1
        local child = Instance.new("Frame", parent)
        child.Position = UDim2.fromOffset(0, 0)
        child.Size = UDim2.fromOffset(60, 60)
        child.Rotation = -90
        child.ClipsDescendants = true
        child.BackgroundTransparency = 1
        local inside = Instance.new("Frame", child)
        inside.Size = UDim2.fromScale(1, 1)
        inside.BackgroundColor3 = Color3.new(0, 1, 0)

        local spun = Instance.new("Frame", bg)
        spun.Position = UDim2.fromOffset(300, 100)
        spun.Size = UDim2.fromOffset(60, 60)
        spun.Rotation = 360
        spun.ClipsDescendants = true
        spun.BackgroundTransparency = 1
        local leak = Instance.new("Frame", spun)
        leak.Size = UDim2.fromOffset(120, 60)
        leak.BackgroundColor3 = Color3.new(1, 0, 0)
    ]])"#;
    let r = run(
        tmp.path(),
        &["--capture", "image", "--capture-player", "1", "-e", src],
        true,
    );
    let rgb = pixels(path(&r));
    let pixel = |x: usize, y: usize| {
        let i = (y * 1280 + x) * 3;
        &rgb[i..i + 3]
    };
    assert_eq!(
        pixel(170, 30),
        [0, 255, 0],
        "counter-rotated clipped child should remain visible at rotated center"
    );
    assert_eq!(
        pixel(390, 130),
        [0, 0, 0],
        "360-degree rotated container should still clip descendants"
    );
}

#[test]
fn screen_compositing_gradient_stroke_scale_types_and_global_zindex() {
    if Command::new("ffmpeg").arg("-version").output().is_err() {
        return;
    }
    let tmp = tempfile::tempdir().unwrap();
    let src = format!(
        r#"headless.client(game.Players:GetPlayers()[1], [[{DRAWING}
        local gui = Instance.new("ScreenGui", game.Players.LocalPlayer.PlayerGui)
        gui.ScreenInsets = Enum.ScreenInsets.None
        gui.ZIndexBehavior = Enum.ZIndexBehavior.Global

        local gradBox = Instance.new("Frame", gui)
        gradBox.Position = UDim2.fromOffset(0, 0)
        gradBox.Size = UDim2.fromOffset(200, 100)
        gradBox.BackgroundColor3 = Color3.new(1, 1, 1)
        local grad = Instance.new("UIGradient", gradBox)
        grad.Color = ColorSequence.new(Color3.new(1, 0, 0), Color3.new(0, 0, 1))

        local stroked = Instance.new("Frame", gui)
        stroked.Position = UDim2.fromOffset(250, 20)
        stroked.Size = UDim2.fromOffset(60, 60)
        stroked.BackgroundColor3 = Color3.new(0, 0, 0)
        local border = Instance.new("UIStroke", stroked)
        border.Color = Color3.new(0, 1, 0)
        border.Thickness = 6

        local outlined = Instance.new("TextLabel", gui)
        outlined.Position = UDim2.fromOffset(350, 20)
        outlined.Size = UDim2.fromOffset(120, 60)
        outlined.BackgroundColor3 = Color3.new(0, 0, 0)
        outlined.Text = "X"
        outlined.TextSize = 48
        outlined.TextTransparency = 1
        local ctx = Instance.new("UIStroke", outlined)
        ctx.ApplyStrokeMode = Enum.ApplyStrokeMode.Contextual
        ctx.Color = Color3.new(1, 1, 0)
        ctx.Thickness = 3

        local invisible = Instance.new("TextLabel", gui)
        invisible.Position = UDim2.fromOffset(500, 20)
        invisible.Size = UDim2.fromOffset(80, 40)
        invisible.BackgroundTransparency = 1
        invisible.TextTransparency = 1
        invisible.Text = "Hidden"

        local assets = game:GetService("AssetService")
        local tex = solid(0xff00ff00, 2, 2)
        local fit = Instance.new("ImageLabel", gui)
        fit.Position = UDim2.fromOffset(0, 150)
        fit.Size = UDim2.fromOffset(200, 100)
        fit.BackgroundColor3 = Color3.new(0, 0, 0)
        fit.ImageContent = tex
        fit.ScaleType = Enum.ScaleType.Fit

        local crop = Instance.new("ImageLabel", gui)
        crop.Position = UDim2.fromOffset(220, 150)
        crop.Size = UDim2.fromOffset(200, 100)
        crop.BackgroundColor3 = Color3.new(0, 0, 0)
        crop.ImageContent = tex
        crop.ScaleType = Enum.ScaleType.Crop

        local a = Instance.new("Frame", gui)
        a.Position = UDim2.fromOffset(0, 300)
        a.Size = UDim2.fromOffset(80, 80)
        a.BackgroundColor3 = Color3.new(1, 0, 0)
        a.ZIndex = 1
        local aChild = Instance.new("Frame", a)
        aChild.Size = UDim2.fromScale(1, 1)
        aChild.BackgroundColor3 = Color3.new(0, 0, 1)
        aChild.ZIndex = 10
        local b = Instance.new("Frame", gui)
        b.Position = UDim2.fromOffset(0, 300)
        b.Size = UDim2.fromOffset(80, 80)
        b.BackgroundColor3 = Color3.new(0, 1, 0)
        b.ZIndex = 5
    ]])"#
    );
    let r = run(
        tmp.path(),
        &["--capture", "image", "--capture-player", "1", "-e", &src],
        true,
    );
    let rgb = pixels(path(&r));
    let pixel = |x: usize, y: usize| {
        let i = (y * 1280 + x) * 3;
        &rgb[i..i + 3]
    };
    assert!(
        pixel(5, 50)[0] > 200 && pixel(5, 50)[2] < 50,
        "gradient left"
    );
    assert!(
        pixel(195, 50)[2] > 200 && pixel(195, 50)[0] < 50,
        "gradient right"
    );
    assert_eq!(pixel(247, 50), [0, 255, 0], "UIStroke border");
    assert!(
        (22..78).any(|y| (352..468).any(|x| {
            let p = pixel(x, y);
            p[0] > 180 && p[1] > 180 && p[2] < 50
        })),
        "contextual UIStroke outline with transparent text fill"
    );
    assert_eq!(pixel(10, 200), [0, 0, 0], "Fit leaves letterbox margin");
    assert_eq!(pixel(100, 200), [0, 255, 0], "Fit draws centered image");
    assert_eq!(pixel(230, 200), [0, 255, 0], "Crop fills full width");
    assert_eq!(
        pixel(40, 340),
        [0, 0, 255],
        "Global ZIndex 10 beats sibling ZIndex 5"
    );
}

#[test]
fn screen_and_surface_validation_error_paths() {
    let tmp = tempfile::tempdir().unwrap();
    let bad_metrics = r#"headless.runClients([[
        local gui = Instance.new("ScreenGui", game.Players.LocalPlayer.PlayerGui)
        local t = Instance.new("TextLabel", gui)
        t.Size = UDim2.fromOffset(100, 40)
        t.TextSize = 0 / 0
        t.Text = "bad"
        local _ = t.TextBounds
    ]])"#;
    let r = run(tmp.path(), &["-e", bad_metrics], false);
    assert!(
        r["results"][0]["log"]
            .as_str()
            .unwrap()
            .contains("Invalid text metrics"),
        "{r}"
    );

    if Command::new("ffmpeg").arg("-version").output().is_err() {
        return;
    }
    let header = r#"{"format":"rbx-headless/1","fps":30,"seed":1}"#;
    let cases = [
        (
            "bad_viewport",
            r#"{"frames":1,"scene":{"parts":[],"screen":{"viewport":[0,720],"items":[]},"time":0,"players":1,"messages":0,"datastore":{},"center":null,"height":null,"yaw":null,"pitch":null}}"#,
            "Invalid screen dimensions",
        ),
        (
            "bad_gradient",
            r#"{"frames":1,"scene":{"parts":[],"screen":{"viewport":[1280,720],"items":[{"rect":[10,10,20,20],"clip":[0,0,1280,720],"rotation":0,"radius":0,"color":[1,1,1],"opacity":1,"gradient":{"colors":[[0,1,0,0]],"alpha":[[0,1],[1,1]],"rotation":0,"offset":[0,0]}}]},"time":0,"players":1,"messages":0,"datastore":{},"center":null,"height":null,"yaw":null,"pitch":null}}"#,
            "Invalid gradient",
        ),
        (
            "bad_surface_source",
            r#"{"frames":1,"scene":{"parts":[{"id":1,"name":"P","shape":"Block","transform":[0,0,0,1,0,0,0,1,0,0,0,1],"size":[2,2,2],"color":[1,1,1],"opacity":1,"decals":[{"face":"Front","color":[1,1,1],"opacity":1}]}],"time":0,"players":1,"messages":0,"datastore":{},"center":null,"height":null,"yaw":null,"pitch":null}}"#,
            "Invalid surface source",
        ),
    ];
    for (name, line, expected) in cases {
        let replay = tmp.path().join(format!("{name}.jsonl"));
        fs::write(&replay, format!("{header}\n{line}\n")).unwrap();
        let out = Command::new(env!("CARGO_BIN_EXE_rbx-headless"))
            .current_dir(tmp.path())
            .args([
                "replay",
                replay.to_str().unwrap(),
                "-o",
                &format!("{name}.mp4"),
            ])
            .output()
            .unwrap();
        assert!(!out.status.success(), "{name} unexpectedly succeeded");
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(stderr.contains(expected), "{name}: {stderr}");
    }
}
