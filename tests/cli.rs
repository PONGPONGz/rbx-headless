use serde_json::Value;
use std::{fs, path::Path, process::Command};

fn invoke(cwd: &Path, args: &[&str], code: i32) -> Value {
    let out = Command::new(env!("CARGO_BIN_EXE_rbx-headless"))
        .current_dir(cwd)
        .arg("--json")
        .args(args)
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(code), "{out:?}");
    serde_json::from_slice(&out.stdout).unwrap()
}

fn run(args: &[&str], code: i32) -> Value {
    invoke(Path::new("."), args, code)
}

#[test]
fn parallel_workers_have_private_state_and_stable_reports() {
    let r = run(
        &[
            "--empty",
            "-j",
            "8",
            "--seed",
            "42",
            "--repeat",
            "20",
            "--players",
            "3",
            "-e",
            r#"
        local store = game:GetService("DataStoreService"):GetDataStore("Profile")
        assert(store:GetAsync("user") == nil)
        local data = {coins={10}}
        store:SetAsync("user", data)
        data.coins[1] = 0
        assert(store:GetAsync("user").coins[1] == 10)
        assert(not workspace:GetAttribute("seen"))
        workspace:SetAttribute("seen",true)
        assert(#game:GetService("Players"):GetPlayers() == 3)
        print(headless.seed)
    "#,
        ],
        0,
    );
    assert_eq!(r["passed"], 20);
    for (i, row) in r["results"].as_array().unwrap().iter().enumerate() {
        assert_eq!(row["seed"], 42 + i);
        assert_eq!(row["log"].as_str().unwrap().trim(), (42 + i).to_string());
    }
}

#[test]
fn events_players_and_virtual_time() {
    run(
        &[
            "--empty",
            "--players",
            "0",
            "-e",
            r#"
        local players = game:GetService("Players")
        local remote = Instance.new("RemoteEvent")
        local count = 0
        players.PlayerAdded:Once(function(p) count += 1 end)
        local p = headless.join(42, "Tester")
        assert(count==1 and players:GetPlayerByUserId(42) == p)
        local event = Instance.new("BindableEvent")
        remote.OnServerEvent:Connect(function(from,x)
            task.delay(30, function()
                remote:FireClient(from, x+1)
                event:Fire(x)
            end)
        end)
        headless.send(p, remote, 41)
        assert(event.Event:Wait()==41 and os.clock()==30)
        assert(headless.messages[1].player == p and headless.messages[1].args[1] == 42)
        local h = game:GetService("RunService").Heartbeat
        assert(h:Wait() > 0)
        headless.leave(p)
        assert(#players:GetPlayers()==0)
        local timer = task.delay(1, function() error("cancelled") end)
        task.cancel(timer)
        task.wait(2)
    "#,
        ],
        0,
    );
}

#[test]
fn rejects_failures_and_stalls() {
    for (source, reason) in [
        (
            "task.spawn(function() task.wait(); error('delayed') end)",
            "delayed",
        ),
        ("task.defer(function() error('deferred') end)", "deferred"),
        ("task.delay(30,function() error('timer') end)", "timer"),
        ("return false", "Test must"),
        ("require('./absent')", "Cannot resolve"),
        ("Instance.new('BindableEvent').Event:Wait()", "stalled"),
        (
            "print('[AUTOTEST] SUMMARY passed=1 failed=1')",
            "AutoTest reported",
        ),
        ("print('[AUTOTEST] PASS money')", "Missing AutoTest"),
        ("workspace:WaitForChild('absent')", "Missing child"),
        ("local x = ", "syntax error"),
    ] {
        let r = run(&["--empty", "-e", source], 1);
        assert!(
            r["results"][0]["log"].as_str().unwrap().contains(reason),
            "{r}"
        );
    }
}

#[test]
fn hung_test_does_not_kill_its_neighbor() {
    let r = run(
        &[
            "--empty",
            "--timeout",
            "1",
            "--repeat",
            "2",
            "-e",
            "if headless.seed == 1 then while true do end end",
        ],
        1,
    );
    assert_eq!(r["passed"], 1);
    assert!(
        r["results"][0]["log"]
            .as_str()
            .unwrap()
            .contains("Timed out")
    );
}

#[test]
fn discovers_tests_and_relative_requires() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path();
    fs::create_dir_all(path.join("tests/headless/sub")).unwrap();
    invoke(path, &[], 2);
    fs::write(path.join("tests/headless/util.luau"), "return {}").unwrap();
    fs::write(
        path.join("tests/headless/sub/check.spec.luau"),
        "assert(require('../util') == require('../util'))",
    )
    .unwrap();
    fs::write(
        path.join("tests/headless/check_test.lua"),
        "return function() assert(true) end",
    )
    .unwrap();
    assert_eq!(invoke(path, &[], 0)["passed"], 2);
}

#[test]
fn loads_place_and_preserves_script_context() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path();
    fs::write(path.join("default.project.json"),r#"{"name":"Test","tree":{"$className":"DataModel","ReplicatedStorage":{"$className":"ReplicatedStorage","A":{"$path":"a.luau"},"B":{"$path":"b.luau"}}}}"#).unwrap();
    fs::write(
        path.join("a.luau"),
        "return {value=require(script.Parent.B)}",
    )
    .unwrap();
    fs::write(path.join("b.luau"), "return script.Name").unwrap();
    invoke(path, &["--check"], 0);
    invoke(
        path,
        &[
            "-e",
            r#"
        local root=game:GetService("ReplicatedStorage")
        local a=require(root:WaitForChild("A"))
        assert(a.value=="B" and a==require(root.A))
    "#,
        ],
        0,
    );
    fs::write(path.join("b.luau"), "local x =").unwrap();
    invoke(path, &["--check"], 1);
    fs::write(path.join("b.luau"), "return require(script.Parent.A)").unwrap();
    let r = invoke(path, &["-e", "require(game.ReplicatedStorage.A)"], 1);
    assert!(
        r["results"][0]["log"]
            .as_str()
            .unwrap()
            .contains("Circular require")
    );
}

#[test]
fn multiplayer_and_disaster_examples() {
    run(
        &[
            "--empty",
            "--clients",
            "12",
            "examples/multiplayer.test.luau",
            "examples/datastore.test.luau",
        ],
        0,
    );
}

#[test]
fn public_tree_and_client_lifetime() {
    run(
        &[
            "--empty",
            "--clients",
            "2",
            "-e",
            r#"
        local players=game:GetService("Players")
        local p=players.Player1
        local priv=Instance.new("Folder")
        priv.Name="Private"
        priv.Parent=game:GetService("ServerStorage")
        local rs=game:GetService("ReplicatedStorage")
        local val=Instance.new("IntValue")
        val.Name="Round"; val.Value=1; val.Parent=rs
        local script=Instance.new("LocalScript")
        script.Source="_G.ready=game.Players.LocalPlayer.UserId"
        script.Parent=game:GetService("StarterPlayer")
        headless.startClient(p,script)
        assert(headless.client(p,[[
            assert(not game:GetService("ServerStorage"):FindFirstChild("Private"))
            assert(not pcall(function() game:GetService("DataStoreService"):GetDataStore("test") end))
            assert(game.ReplicatedStorage.Round.Value==1)
            task.delay(1,function() error("stale client timer") end)
            return _G.ready
        ]])==1)
        val.Value=2
        workspace:SetAttribute("Round",2)
        headless.sync()
        assert(headless.client(p,[[return game.ReplicatedStorage.Round.Value+workspace:GetAttribute("Round")]])==4)
        headless.client(players.Player2, [[
            game.Players.PlayerRemoving:Connect(function(player) _G.left = player.UserId end)
            game.Players.PlayerAdded:Connect(function(player) _G.entered = player.UserId end)
        ]])
        headless.leave(p)
        assert(not pcall(headless.client,p,"return 1"))
        local p2=headless.join(1)
        headless.client(players.Player2,"assert(_G.left==1 and _G.entered==1)")
        headless.client(p2,"assert(_G.ready==nil)")
        task.wait(2)
    "#,
        ],
        0,
    );
}

#[test]
fn configurable_seeded_faults() {
    let options = [
        "--empty",
        "--seed",
        "17",
        "--simulate-outage",
        "1",
        "--datastore-latency",
        "5",
        "--datastore-error-rate",
        "0.25",
        "--datastore-budget",
        "20",
        "-e",
        r#"
        local db=game:GetService("DataStoreService"):GetDataStore("X")
        assert(not pcall(db.GetAsync,db,"a"))
        assert(math.abs(os.clock()-0.005)<1e-6)
        task.wait(1)
        for _=1,21 do print(pcall(db.IncrementAsync,db,"a")) end
        local s=headless.datastore.stats()
        assert(s.injected>0 and s.injected<20 and s.throttled==1 and s.outage==1)
        assert(s.succeeded+s.injected==20)
    "#,
    ];
    assert_eq!(
        run(&options, 0)["results"][0]["log"],
        run(&options, 0)["results"][0]["log"]
    );
    for p in ["NaN", "1.01", "infinity"] {
        assert!(
            !Command::new(env!("CARGO_BIN_EXE_rbx-headless"))
                .args(["--datastore-error-rate", p, "-e", "print(1)"])
                .output()
                .unwrap()
                .status
                .success()
        );
    }
}

#[test]
fn clients_run_concurrently_and_background_errors_fail() {
    run(
        &[
            "--empty",
            "--clients",
            "10",
            "-e",
            r#"
        headless.runClients("task.wait(5); assert(time()==5)")
    "#,
        ],
        0,
    );
    let report = run(
        &[
            "--empty",
            "--duration",
            "10",
            "-e",
            r#"
        headless.startClient(game.Players.Player1,"task.wait(5); error('background client failure')")
    "#,
        ],
        1,
    );
    assert!(
        report["results"][0]["log"]
            .as_str()
            .unwrap()
            .contains("background client failure")
    );
}

#[test]
fn bundled_shop_example() {
    let project = "examples/shop/default.project.json";
    run(&["--project", project, "--check"], 0);
    let result = run(
        &[
            "--project",
            project,
            "--clients",
            "4",
            "examples/shop/checkout.test.luau",
        ],
        0,
    );
    assert!(
        result["results"][0]["log"]
            .as_str()
            .unwrap()
            .contains("Checkout passed")
    );
}

#[test]
fn play_saved_places_and_rojo_with_isolated_clients() {
    let dir = tempfile::tempdir().unwrap();
    let test = Path::new("examples/play/round.test.luau")
        .canonicalize()
        .unwrap();
    for name in ["local.rbxl", "local.rbxlx"] {
        let path = dir.path().join(name);
        let built = Command::new("rojo")
            .args(["build", "examples/play", "-o"])
            .arg(&path)
            .output()
            .unwrap();
        assert!(built.status.success(), "{built:?}");
        let result = run(
            &[
                "--play",
                path.to_str().unwrap(),
                "--players",
                "3",
                test.to_str().unwrap(),
                "--fail-on-warn",
                "--repeat",
                "2",
            ],
            0,
        );
        for r in result["results"].as_array().unwrap() {
            assert_eq!(r["simulation"]["messages"], 3);
            assert_eq!(
                r["simulation"]["clientScripts"].as_array().unwrap().len(),
                13
            );
            assert_eq!(r["simulation"]["players"], 3);
        }
        if name == "local.rbxl" {
            let r = invoke(dir.path(), &["--play", "--duration", "1"], 0);
            assert_eq!(r["results"][0]["simulation"]["time"], 1);
        }
    }
    let result = invoke(dir.path(), &["--play"], 2);
    assert!(
        result["error"]
            .as_str()
            .unwrap()
            .contains("Multiple projects")
    );
    let r = run(
        &[
            "--play",
            "-p",
            "examples/play",
            "--server-only",
            "--players",
            "2",
            "-e",
            "assert(game.Players.Player2:GetAttribute('Joined') and game.Players.Player2.Character)",
        ],
        0,
    );
    assert_eq!(r["results"][0]["simulation"]["messages"], 0);
}

#[test]
fn play_preserves_diagnostics_on_failures() {
    let r = run(
        &[
            "--play",
            "-p",
            "examples/play",
            "--players",
            "1",
            "-e",
            "warn('[AUTOTEST] World module failed: missing dependency')",
        ],
        1,
    );
    assert_eq!(r["results"][0]["simulation"]["warnings"], 1);
    let r = run(
        &[
            "--play",
            "-p",
            "examples/play",
            "--players",
            "1",
            "-e",
            "headless.client(game.Players.Player1,[[error('client error')]])",
        ],
        1,
    );
    assert!(
        r["results"][0]["log"]
            .as_str()
            .unwrap()
            .contains("client error")
    );
    assert_eq!(r["results"][0]["simulation"]["players"], 1);
}

#[test]
fn play_accepts_only_local_numeric_model_fixtures_and_reports_missing_ones() {
    let models = tempfile::tempdir().unwrap();
    fs::write(models.path().join("42.rbxmx"),r#"<roblox version="4"><Item class="Part" referent="RBX1"><Properties><string name="Name">Example</string></Properties></Item></roblox>"#).unwrap();
    let fixture = models.path().to_str().unwrap();
    let src = r#"local service=game:GetService("InsertService")
        local a=service:LoadAsset(42)
        assert(a.Example:IsA("Part"))
        a:Destroy()
        assert(service:LoadAsset(42).Example:IsA("Part"))"#;
    run(
        &[
            "--play",
            "-p",
            "examples/play",
            "--strict",
            "--assets",
            fixture,
            "--duration",
            "1",
            "-e",
            src,
        ],
        0,
    );
    let r = run(
        &[
            "--play",
            "-p",
            "examples/play",
            "--strict",
            "--assets",
            fixture,
            "-e",
            "assert(not pcall(function() game:GetService('InsertService'):LoadAsset(43) end))",
        ],
        1,
    );
    assert_eq!(r["results"][0]["simulation"]["limits"]["missingAsset"], 1);
    let r = run(
        &[
            "--play",
            "-p",
            "examples/play",
            "--strict",
            "--duration",
            "0",
        ],
        1,
    );
    assert_eq!(
        r["results"][0]["simulation"]["waiting"][0],
        "Players.Player1.Score"
    );
}

#[test]
fn play_keyboard_and_character_are_local_to_the_recipient() {
    run(
        &[
            "--play",
            "-p",
            "examples/play",
            "--players",
            "2",
            "-e",
            r#"
        local p=game.Players.Player1
        local q=game.Players.Player2
        headless.client(p,[[game:GetService("UserInputService").InputBegan:Connect(function(input) _G.key=input.KeyCode end)]])
        headless.key(p,Enum.KeyCode.E,true)
        local check=[[return game:GetService("UserInputService"):IsKeyDown(Enum.KeyCode.E)]]
        assert(headless.client(p,check) and not headless.client(q,check))
        assert(headless.client(p,"return _G.key==Enum.KeyCode.E"))
        headless.key(p,Enum.KeyCode.E,false)
        assert(not headless.client(p,check))
    "#,
        ],
        0,
    );
}

#[test]
fn play_maps_fresh_remote_references_and_keeps_server_storage_private() {
    run(
        &[
            "--play",
            "-p",
            "examples/play",
            "--players",
            "1",
            "-e",
            r#"
        local p=game.Players.Player1
        local ready=game.ReplicatedStorage.Ready
        local remote=Instance.new("RemoteEvent")
        remote.Name="Check" remote.Parent=game.ReplicatedStorage
        task.wait(.1)
        headless.client(p,[[
            game.ReplicatedStorage.Check.OnClientEvent:Connect(function(data)
                assert(data.part.Parent==workspace.Build and data.part.Name=="Wheel")
                assert(data.secret==nil)
                _G.delivered=true
            end)
        ]])
        local m=Instance.new("Model") m.Name="Build" m.Parent=workspace
        local part=Instance.new("Part") part.Name="Wheel" part.Parent=m
        local private=Instance.new("Part") private.Parent=game:GetService("ServerStorage")
        remote:FireClient(p,{part=part,secret=private})
        assert(headless.client(p,"return _G.delivered"))
    "#,
        ],
        0,
    );
}

#[test]
fn play_handles_late_replication_and_distinguishes_unresolved_startup() {
    run(
        &[
            "--play",
            "-p",
            "examples/play",
            "--players",
            "1",
            "-e",
            r#"
        task.delay(6,function()
            local v=Instance.new("Folder")
            v.Name="Late"
            v.Parent=workspace
        end)
        assert(headless.client(game.Players.Player1,[[return workspace:WaitForChild("Late").Name]])=="Late")
    "#,
        ],
        0,
    );
    let r = run(
        &[
            "--play",
            "-p",
            "examples/play",
            "--players",
            "1",
            "-e",
            r#"
        headless.startClient(game.Players.Player1,[[workspace:WaitForChild("Never")]])
        task.wait(6)
    "#,
        ],
        1,
    );
    assert!(
        r["results"][0]["log"]
            .as_str()
            .unwrap()
            .contains("Workspace.Never")
    );
}

#[test]
fn play_control_adapter_tracks_pressed_keys() {
    run(
        &[
            "--play",
            "-p",
            "examples/play",
            "--players",
            "1",
            "-e",
            r#"
        local p=game.Players.Player1
        headless.key(p,Enum.KeyCode.W,true)
        assert(headless.client(p,[[
            local ctl=require(game.Players.LocalPlayer.PlayerScripts.PlayerModule):GetControls()
            assert(ctl:GetMoveVector()==-Vector3.zAxis)
            ctl:Disable()
            return ctl:GetMoveVector()==Vector3.zero
        ]]))
        assert(headless.status().limits.keyboardControls==1)
    "#,
        ],
        0,
    );
}

#[test]
fn input_priority_and_local_product_data() {
    run(
        &[
            "--play",
            "-p",
            "examples/play",
            "-e",
            r#"
        local p = game.Players.Player1
        headless.products={[17]={Name="Trial"}}
        headless.client(p,[[
            local m=game:GetService("MarketplaceService")
            assert(m:GetProductInfo(17).Name=="Trial")
            local c=game:GetService("ContextActionService")
            c:BindActionAtPriority("first",function() _G.winner=1 return Enum.ContextActionResult.Sink end,false,3000,Enum.KeyCode.E)
            c:BindAction("second",function() _G.winner=2 end,false,Enum.KeyCode.E)
        ]])
        headless.key(p,Enum.KeyCode.E,true)
        assert(headless.client(p,"return _G.winner")==1)
    "#,
        ],
        0,
    );
}

#[test]
fn play_clock_warmup_is_explicit_and_reported() {
    let report = run(
        &[
            "--play",
            "-p",
            "examples/play",
            "--warmup",
            "3",
            "--duration",
            "1",
            "-e",
            "assert(os.clock()==3)",
        ],
        0,
    );
    assert_eq!(report["results"][0]["simulation"]["warmup"], 3);
    assert_eq!(report["results"][0]["simulation"]["time"], 4);
}

#[cfg(unix)]
#[test]
fn rojo_gets_project_settings_without_credentials() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let rojo = dir.path().join("rojo");
    fs::write(
        &rojo,
        r#"#!/bin/sh
test "$RBX_TEST_SETTING" = keep || exit 1
test -z "${ROBLOX_OPENCLOUD_KEY+x}${GH_TOKEN+x}${GITHUB_TOKEN+x}" || exit 2
test -z "${ROBLOX_PUBLISH_KEY+x}${GH_ENTERPRISE_TOKEN+x}${GITHUB_ENTERPRISE_TOKEN+x}" || exit 2
echo clean > checked
exit 3
"#,
    )
    .unwrap();
    fs::set_permissions(&rojo, fs::Permissions::from_mode(0o755)).unwrap();
    fs::write(dir.path().join("default.project.json"), "{}").unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_rbx-headless"))
        .current_dir(dir.path())
        .env("PATH", dir.path())
        .env("RBX_TEST_SETTING", "keep")
        .env("ROBLOX_OPENCLOUD_KEY", "dummy")
        .env("ROBLOX_PUBLISH_KEY", "dummy")
        .env("GH_ENTERPRISE_TOKEN", "dummy")
        .env("GITHUB_ENTERPRISE_TOKEN", "dummy")
        .env("GH_TOKEN", "dummy")
        .env("GITHUB_TOKEN", "dummy")
        .arg("--check")
        .output()
        .unwrap();
    assert!(dir.path().join("checked").exists(), "{output:?}");
}

#[test]
fn encoding_and_editable_images_round_trip_pixels() {
    let src = r#"local encoding = game:GetService("EncodingService")
        local packed = encoding:Base64Decode(buffer.fromstring("KLUv/SBQjQAAUFNwcml0ZSBtYXABAFO0IAE="))
        local text = encoding:DecompressBuffer(packed, Enum.CompressionAlgorithm.Zstd)
        assert(buffer.tostring(text) == string.rep("Sprite map", 8))
        assert(buffer.tostring(encoding:Base64Encode(buffer.fromstring("sprites"))) == "c3ByaXRlcw==")
        assert(not pcall(function() encoding:Base64Decode(buffer.fromstring("not base64!")) end))
        assert(not pcall(function() encoding:DecompressBuffer(packed, Enum.CompressionAlgorithm.Zlib) end))
        local image = game:GetService("AssetService"):CreateEditableImage({ Size = Vector2.new(4, 3) })
        assert(image.Size == Vector2.new(4, 3))
        assert(Content.fromObject(image).Object == image)
        local label = Instance.new("ImageLabel")
        label.ImageContent = Content.fromObject(image)
        assert(label.ImageContent.Object == image)
        do
            local tile = game:GetService("AssetService"):CreateEditableImage({ Size = Vector2.new(1, 1) })
            local red = buffer.create(4)
            buffer.writeu32(red, 0, 0xff0000ff)
            tile:WritePixelsBuffer(Vector2.zero, Vector2.one, red)
            local unreferenced = Instance.new("ImageLabel")
            unreferenced.Name = "Unreferenced"
            unreferenced.ImageContent = Content.fromObject(tile)
            unreferenced.Parent = workspace
        end
        for _ = 1, 50 do
            buffer.create(1048576)
            task.wait()
        end
        assert(buffer.readu32(workspace.Unreferenced.ImageContent.Object:ReadPixelsBuffer(Vector2.zero, Vector2.one), 0) == 0xff0000ff)
        label.ImageContent = Content.fromUri("rbxassetid://1")
        assert(label.ImageContent.Uri == "rbxassetid://1")
        assert(buffer.len(image:ReadPixelsBuffer(Vector2.zero, image.Size)) == 48)
        local pixel = buffer.create(4)
        buffer.writeu32(pixel, 0, 0x11223344)
        image:WritePixelsBuffer(Vector2.new(2, 1), Vector2.one, pixel)
        assert(buffer.readu32(image:ReadPixelsBuffer(Vector2.new(2, 1), Vector2.one), 0) == 0x11223344)
        assert(buffer.readu32(image:ReadPixelsBuffer(Vector2.zero, image.Size), (1 * 4 + 2) * 4) == 0x11223344)
        assert(not pcall(function() image:WritePixelsBuffer(Vector2.zero, Vector2.new(2, 2), pixel) end))
        assert(not pcall(function() image:ReadPixelsBuffer(Vector2.new(3, 0), Vector2.new(2, 1)) end))
        image:Destroy()
        assert(not pcall(function() image:ReadPixelsBuffer(Vector2.zero, Vector2.one) end))
        assert(game:GetService("AssetService"):CreateEditableImage().Size == Vector2.new(512, 512))
        assert(not pcall(function() game:GetService("AssetService"):CreateEditableImage({ Size = Vector2.new(2048, 1) }) end))"#;
    run(&["--empty", "-e", src], 0);
}

#[test]
fn play_input_actions_follow_pressed_bindings_per_client() {
    run(
        &[
            "--play",
            "-p",
            "examples/play",
            "--players",
            "2",
            "-e",
            r#"
        local setup = [[
            local context = Instance.new("InputContext")
            local pan = Instance.new("InputAction")
            pan.Name = "Pan"
            pan.Type = Enum.InputActionType.Direction2D
            local keys = Instance.new("InputBinding")
            keys.Up, keys.Left, keys.Down, keys.Right = Enum.KeyCode.W, Enum.KeyCode.A, Enum.KeyCode.S, Enum.KeyCode.D
            keys.Parent = pan
            pan.Parent = context
            local jump = Instance.new("InputAction")
            jump.Name = "Jump"
            local space = Instance.new("InputBinding")
            space.KeyCode = Enum.KeyCode.Space
            space.Parent = jump
            jump.Parent = context
            context.Name = "Controls"
            context.Parent = game:GetService("ReplicatedStorage")
            jump:SetAttribute("Presses", 0)
            jump.Pressed:Connect(function() jump:SetAttribute("Presses", jump:GetAttribute("Presses") + 1) end)
            game:GetService("GuiService").MenuOpened:Connect(function() end)
            local audio = Instance.new("AudioPlayer")
            audio.Ended:Connect(function() end)
            audio:Play()
            assert(audio.IsPlaying)
            audio:Stop()
            assert(not audio.IsPlaying)
            return true
        ]]
        local a, b = game.Players.Player1, game.Players.Player2
        assert(headless.client(a, setup) and headless.client(b, setup))
        headless.key(a, Enum.KeyCode.W, true)
        headless.key(a, Enum.KeyCode.D, true)
        headless.key(a, Enum.KeyCode.Space, true)
        task.wait()
        assert(headless.client(a, [[
            local c = game:GetService("ReplicatedStorage").Controls
            return (c.Pan:GetState() - Vector2.new(1, 1).Unit).Magnitude < 1e-5 and c.Jump:GetState() == true and c.Jump:GetAttribute("Presses") == 1
        ]]))
        assert(headless.client(b, [[
            local c = game:GetService("ReplicatedStorage").Controls
            return c.Pan:GetState() == Vector2.zero and c.Jump:GetState() == false and c.Jump:GetAttribute("Presses") == 0
        ]]))
        assert(headless.client(a, [[
            local c = game:GetService("ReplicatedStorage").Controls
            c.Enabled = false
            return c.Pan:GetState() == Vector2.zero
        ]]))
    "#,
        ],
        0,
    );
}

#[test]
fn attachments_follow_their_part() {
    let src = r#"local part = Instance.new("Part")
        part.CFrame = CFrame.new(1, 2, 3) * CFrame.Angles(0, math.rad(90), 0)
        local point = Instance.new("Attachment")
        point.Parent = part
        local function near(a, b) return (a - b).Magnitude < 1e-4 end
        assert(near(point.WorldPosition, Vector3.new(1, 2, 3)))
        point.Position = Vector3.new(0, 0, -2)
        assert(near(point.WorldPosition, Vector3.new(-1, 2, 3)))
        point.WorldPosition = Vector3.new(5, 6, 7)
        assert(near(point.WorldPosition, Vector3.new(5, 6, 7)))
        part.CFrame += Vector3.new(0, 10, 0)
        assert(near(point.WorldPosition, Vector3.new(5, 16, 7)))
        assert(near(point.WorldCFrame.Position, Vector3.new(5, 16, 7)))"#;
    run(&["--empty", "-e", src], 0);
}

#[test]
fn input_action_events_keep_tree_order_and_survive_destroying_handlers() {
    let src = r#"local p = game.Players:GetPlayers()[1]
        headless.client(p, [[
            local context = Instance.new("InputContext")
            context.Parent = workspace
            workspace:SetAttribute("Order", "")
            for i = 1, 8 do
                local action, key = Instance.new("InputAction"), Instance.new("InputBinding")
                key.KeyCode, key.Parent, action.Parent = Enum.KeyCode.E, action, context
                action.Pressed:Connect(function()
                    workspace:SetAttribute("Order", workspace:GetAttribute("Order") .. i)
                    local fired = #workspace:GetAttribute("Order")
                    if fired == 6 then action:Destroy() end
                    if fired == 7 then context:Destroy() end
                end)
            end
        ]])
        headless.key(p, Enum.KeyCode.E, true)
        task.wait()
        local order = headless.client(p, 'return workspace:GetAttribute("Order")')
        assert(order == "1234567" or order == "8765432", order)"#;
    run(&["--empty", "-e", src], 0);
}

#[test]
fn image_content_follows_clones_aliases_and_destroy() {
    let src = r#"local assets = game:GetService("AssetService")
        local image = assets:CreateEditableImage({ Size = Vector2.one })
        local part, label = Instance.new("Part"), Instance.new("ImageLabel")
        label.ImageContent = Content.fromObject(image)
        label.Parent = part
        assert(label:Clone().ImageContent.Object == image)
        assert(part:Clone().ImageLabel.ImageContent.Object == image)
        label.Image = "rbxassetid://5"
        assert(label.ImageContent.Uri == "rbxassetid://5")
        for _ = 1, 100 do
            assets:CreateEditableImage({ Size = Vector2.new(1024, 1024) }):Destroy()
        end"#;
    run(&["--empty", "-e", src], 0);
}

#[test]
fn audio_keeps_playing_without_luau_references() {
    let src = r#"do
            local music = Instance.new("AudioPlayer")
            music.Name, music.Parent = "Music", workspace
            music:Play()
        end
        for _ = 1, 50 do
            buffer.create(1048576)
            task.wait()
        end
        assert(workspace.Music.IsPlaying)"#;
    run(&["--empty", "-e", src], 0);
}

#[test]
fn zstd_reads_every_frame_and_rejects_corrupt_data() {
    let src = r#"local encoding = game:GetService("EncodingService")
        local function unpack(text)
            return buffer.tostring(encoding:DecompressBuffer(
                encoding:Base64Decode(buffer.fromstring(text)), Enum.CompressionAlgorithm.Zstd))
        end
        assert(unpack("KLUv/SAGMQAAU0VDT05EKLUv/SAGMQAAU0VDT05E") == "SECONDSECOND")
        assert(unpack("UCpNGAIAAAAJCSi1L/0gBjEAAFNFQ09ORA==") == "SECOND")
        local body = "KLUv/WRsAT0CAGhoZWxsbyB3b3JsZCwgJyDw5Qd4cIAHB3hwgAcHePAADw7w4AAPDvDgAA8O6MEBHhzgwQEeHODBAR48wIMDPLADKj0AvPQFE4DG"
        for name, bad in { checksum = body .. "AQ==", truncated = string.sub(body, 1, 104), junk = "KLUv/SAGMQAAU0VDT05EanVua2p1bms=", empty = "" } do
            assert(not pcall(unpack, bad), name)
        end
        assert(#unpack(body .. "/g==") == 620)"#;
    run(&["--empty", "-e", src], 0);
}

#[test]
fn topbar_alias_repair_is_scoped_and_preserves_existing_methods() {
    run(
        &[
            "--empty",
            "-e",
            r#"
        local root=Instance.new("Folder")
        local packages=Instance.new("Folder",root)
        packages.Name="Packages"
        local module=Instance.new("ModuleScript",packages)
        module.Name="Janitor"
        module.Source=[[return {ClassName="Janitor",__index={Clean=function() end,Add=function() end,add=function() end}}]]
        root.Name="Other"
        assert(require(module).__index.clean==nil)
        root.Name="TopbarPlus"
        local copy=module:Clone()
        copy.Parent=packages
        local methods=require(copy).__index
        assert(methods.clean==methods.Clean and methods.add~=methods.Add)
        assert(headless.limits.topbarJanitorAlias==1)
    "#,
        ],
        0,
    );
}

#[test]
fn ui_and_service_shims_cover_success_and_failure() {
    run(
        &[
            "--empty",
            "-e",
            r#"
        local guiService = game:GetService("GuiService")
        local top, bottom = guiService:GetGuiInset()
        assert(top == Vector2.new(0, 58) and bottom == Vector2.zero)
        assert(guiService.TopbarInset == Rect.new(0, 0, 1280, 58))
        assert(guiService.PreferredTransparency == 1)
        headless.guiInset = Vector2.new(0, 36)
        headless.viewport = Vector2.new(800, 600)
        assert(guiService:GetGuiInset() == Vector2.new(0, 36))
        assert(guiService.TopbarInset == Rect.new(0, 0, 800, 36))

        assert(game:GetService("GamepadService").GamepadCursorEnabled == false)
        assert(game:GetService("Players"):GetPlayers()[1].LocaleId == "en-us")

        local ok, err = pcall(function()
            game:GetService("BadgeService"):UserHasBadgeAsync(1, 123)
        end)
        assert(not ok and tostring(err):find("Badge ownership is unavailable", 1, true))

        local cp = game:GetService("ContentProvider")
        assert(cp:GetAssetFetchStatus("rbxassetid://1") == Enum.AssetFetchStatus.None)
        headless.preloaded = { ["rbxassetid://1"] = true }
        local seen = {}
        cp:PreloadAsync({ "rbxassetid://1", "rbxassetid://2" }, function(id, status)
            seen[id] = status
        end)
        assert(seen["rbxassetid://1"] == Enum.AssetFetchStatus.Success)
        assert(seen["rbxassetid://2"] == Enum.AssetFetchStatus.Failure)
        assert(cp:GetAssetFetchStatus("rbxassetid://1") == Enum.AssetFetchStatus.Success)
        assert(cp:GetAssetFetchStatus("rbxassetid://2") == Enum.AssetFetchStatus.Failure)
        assert(headless.limits.unavailableContent == 1)

        local frame = Instance.new("Frame")
        local uis = game:GetService("UserInputService")
        local hits = 0
        local conn = frame.TouchTap:Connect(function()
            hits += 1
        end)
        local uisConn = uis.TouchEnded:Connect(function()
            hits += 10
        end)
        frame.TouchTap:fire()
        uis.TouchEnded:fire()
        assert(hits == 11 and conn.Connected and uisConn.Connected)
        conn:Destroy()
        uisConn:Destroy()
        assert(not conn.Connected and not uisConn.Connected)
        frame.TouchTap:fire()
        uis.TouchEnded:fire()
        assert(hits == 11)
    "#,
        ],
        0,
    );
}
