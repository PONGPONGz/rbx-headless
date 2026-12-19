# Test replays and offscreen video

Capture is **off by default**. Normal runs do not scan the scene, create recording directories or start FFmpeg. You can add `--capture off` explicitly. Each test and each repeat chooses one mode and gets its own output folder.

For actual Roblox visuals, use the separate [native Studio recorder](native.md) on macOS or Windows.

## Try the example

Run these commands from the repository root. The conveyor test moves a parcel through a gate and checks that the sensor counted it once.

```sh
rbx-headless --empty examples/conveyor.test.luau
rbx-headless --empty --capture replay examples/conveyor.test.luau
rbx-headless --empty --capture render examples/conveyor.test.luau
```

**Replay** writes a scene recording to `replay.jsonl`. This requires no video encoder. To make a movie later, pass the printed path to the replay command. The original test, place and Studio are unnecessary.

```sh
rbx-headless replay .rbx-headless/run-EXAMPLE/replay.jsonl -o conveyor.mp4
rbx-headless replay .rbx-headless/run-EXAMPLE/replay.jsonl --yaw -40 -o side.mp4
```

**Render** draws the scene in software as the test runs and pipes RGB frames to FFmpeg. The result is a silent 1280 × 720 H.264 MP4. It writes no separate replay.

**Image** saves only the final frame as `render.png`. It samples the scene once, so it is the fastest way to look at a result.

```sh
rbx-headless -p game.rbxl --play --capture image --capture-player 1 -e "task.wait(3)"
```

Without `--capture-player`, capture records the server Workspace. With it, or with `headless.capturePlayer = player` in a test, capture records that client's Workspace and PlayerGui and looks through its `CurrentCamera` in perspective. Setting `headless.camera` keeps the orthographic view. The recording stays on that player after they leave, and fails if they never join. In MCP, set `headless.capturePlayer`. Both video paths need `ffmpeg` with the libx264 encoder on PATH. On macOS, `brew install ffmpeg` is one way to install it. Offline export refuses to overwrite files.

## Timing and outputs

- Use `--capture-dir clips` to change the output root from `.rbx-headless`. The runner allocates a unique directory per worker run. Keep the directory out of source control. Replays can reveal private object names and layout.
- The CLI prints the completed path. In `--json` mode read `results[i].capture.path` and `results[i].capture.mode`. A normal assertion failure still saves the last pose. Timeouts and encoder errors can leave no recording. A requested capture that fails makes that worker fail.
- Use `--fps 30` to sample 30 times per **virtual** second. The range is 1–60. The scheduler samples the current state before advancing time. It adds one final frame on completion, so a four-second test at 30 fps gives 121 frames. A zero-duration test has one frame. Use `task.wait()` or `--duration` to let scheduled work progress.
- Rendering counts toward the default 15-second worker timeout. Use `--timeout 120` for longer clips, or capture a replay and render later. Start with one worker for large scenes. Limits per recording are 36,000 frames, 10,000 visible parts and 512 MiB of replay data with at most 16 MiB per record. Each new or changed image is stored uncompressed in its own record, so use render for scenes that redraw large images every frame.
- The first JSON line gives the format, frame rate and seed. Each subsequent line contains either an image or a scene and the number of frames to hold it. Scenes include virtual time, player and message counts, DataStore counters, camera settings and visible parts with local IDs, names, shapes, transforms, dimensions, opacity and color. A scene recording cannot restore executable state. Use MCP snapshots for that.

## Frame the scene

The orthographic camera fits the first nonempty scene and holds that framing. In a test you can set the center, vertical span in studs and angles in degrees. Update these fields as the test runs to move the camera.

```luau
headless.camera = {
    center = Vector3.new(0, 2, 0),
    height = 15,
    yaw = 30,
    pitch = 25,
}
```

The renderer draws blocks, wedges, cylinders and balls with directional shading and approximate transparency. It uses boxes for meshes and other unsupported shapes. It also draws:

- `Decal` and `Texture` images on box faces, including on invisible parts. Textures tile by `StudsPerTileU` and `StudsPerTileV`. Side-face image orientation is approximate.
- `BillboardGui` frames and images, with nested scale and offset layout, `ZIndex`, `AnchorPoint`, rotation, tint, transparency, `ImageRectOffset`, mirrored `ImageRectSize` and `AlwaysOnTop`. Images use nearest-neighbour sampling.

Images must be `EditableImage` objects. Asset IDs are not downloaded and draw nothing. Set a part's CFrame to move and rotate it. If you set Position separately, it takes precedence over CFrame translation in the recording.

- `SurfaceGui` frames, labels and images on box faces use the same drawing code as screen UI. Set the parent or Adornee to a part. Both fixed CanvasSize and PixelsPerStud are supported. The longest rasterized side is capped at 2048 pixels. Surfaces use decal lighting and depth testing, including when AlwaysOnTop is set.

The simulator does not generate avatars for connected players. A script has to create their visible parts. Terrain, billboard text, particles, Lighting settings, shadows, materials and Studio physics are outside this renderer.

## Screen UI

Render the [sample menu](../examples/ui.test.luau) without Studio or a place file.

```sh
rbx-headless --empty --capture image --capture-player 1 examples/ui.test.luau
```

![Daily missions menu rendered by the headless CLI](ui-example.png)

The selected client's enabled `ScreenGui` trees under `PlayerGui` draw over the 3D scene in PNGs, videos and replays. An empty Workspace is fine. In a test, create the UI in `headless.runClients` or `headless.client`. With `--play`, clients also receive the initial contents of StarterGui.

- Frames, buttons, labels and text boxes support visibility, DisplayOrder, sibling or global ZIndex, anchors, rotation, transparency, rectangular clipping, rounded corners, strokes and gradients.
- Layout uses the same geometry as AbsolutePosition and AbsoluteSize. It approximates list and grid placement, padding, scale, aspect and size constraints, scrolling offsets and automatic text sizing. The logical viewport defaults to 1280 × 720. Setting `headless.viewport` changes layout, which is stretched to the fixed 1280 × 720 output.
- Text supports alignment, wrapping, scaling and outlines. TextBounds uses the renderer's font metrics. Gotham, Montserrat, Arcade and FredokaOne use locally installed Studio fonts when available. System font substitutions can change line breaks on other machines. RichText styling is stripped.
- ImageLabel and ImageButton support EditableImage content, sprite rectangles, tint, Stretch, Fit and Crop. Remote asset IDs, nine-slice and tile rendering are unsupported.

The default desktop top inset is 58 logical pixels, measured in a Studio playtest. Set `headless.guiInset = Vector2.zero` for a different environment or set `IgnoreGuiInset` on individual screens. Device cutouts, flex layout, automatic container sizing, native scrollbars and CoreGui are unsupported. Use the [Studio recorder](native.md) to check exact appearance.

See [MCP capture](mcp.md#record-a-session) to change mode mid-session. The [agent skill](../skills/rbx-headless/SKILL.md) uses these same controls.
