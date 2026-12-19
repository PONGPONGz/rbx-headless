# CLI and Luau API

[Project home](../README.md) · [Agent setup](mcp.md) · [Examples](../examples)

## Quick start for agents

From a game's checkout or worktree, run these commands as needed.

```sh
# Compile every script without starting the game
rbx-headless --check

# Inspect the Rojo build or run assertions directly
rbx-headless -e 'print(#game:GetDescendants())'

# Run your tests in parallel and collect one machine-readable report
rbx-headless tests/headless --jobs 8 --json
```

The current directory's `default.project.json` is built once per invocation with Rojo, into a private temporary directory. Use `-p test.project.json` to select a different project, `-p build/MyGame.rbxl` or `-p place.rbxlx` to reuse a place, or `--empty` to test standalone code. Without a project, tests get an empty DataModel. `--check` needs a place or project. It checks Luau compilation only, so type errors and missing runtime dependencies can still exist.

Run specific files by path, or pass directories to discover `*.test.luau`, `*.spec.luau`, and `*_test.luau` recursively. The same suffixes work for `.lua`. With no file arguments the directory defaults to `tests/headless`. Empty suites fail. A test is a standalone script using assertions, or a script returning one function to run. TestEZ suites require their own harness.

Each invocation uses four workers by default. `-j 8` allows eight. Independent commands with the same temporary directory share eight slots for workers and Rojo builds through OS file locks. Each worker has its own process, data model, Luau VM, module cache, in-memory stores, and log. There is no daemon or shared server port. The default wall timeout is 120 seconds for Play and MCP and 15 seconds for ordinary test workers. `--timeout 60` raises this to one minute. The default Luau heap limit is 256 MiB per worker. Set `--heap-mib` to a value between 32 and 2048. Place data and native allocations use additional memory. Use fewer jobs for large maps.

`--json` returns counts, elapsed milliseconds and an ordered array of results with the file, seed, duration, pass flag and log. Output is capped at 64 KiB per stream per worker. Exit 0 means all tests passed, 1 means a worker failed or timed out, and 2 indicates a setup or argument error. For setup errors the JSON report contains `error`. Invalid CLI syntax prints usage on stderr.

## Example test

Save as `tests/headless/profile.test.luau` or run as a standalone file.

```luau
local players = game:GetService("Players")
local store = game:GetService("DataStoreService"):GetDataStore("Profiles")
local p = assert(players:GetPlayers()[1])
local key = tostring(p.UserId)
assert(store:GetAsync(key) == nil, "worker should have a fresh store")
task.delay(30, function()
    store:SetAsync(key, {coins = 10})
end)
task.wait(31)
assert(store:GetAsync(key).coins == 10)
```

Use `--repeat 64 --seed 42` for 64 independent runs with seeds starting at 42. The seed controls `math.random` and the local `Random.new()` approximation. Read it from `headless.seed`. Wall-clock dates and Roblox's exact RNG sequence are outside this guarantee.

## Simulated multiplayer

`--clients N` is an alias of `--players N`. It creates the initial roster. Client environments start on demand. Pass Luau source text or a replicated LocalScript to the following helpers.

| Helper | Behavior |
| --- | --- |
| `headless.runClients(source, ...)` | Schedule the same program for every connected player. Each starts immediately and can yield. The test waits for their entry points to finish. |
| `headless.client(player, source, ...)` | Execute on one client and wait for its return values. |
| `headless.startClient(player, source, ...)` | Start a background program on one client. |
| `headless.clientGame(player)` | Inspect the client's DataModel from the test. |
| `headless.sync()` | Apply supported server changes to active clients. Pass a player to sync just that client. |

Each client has its own public instance tree, `LocalPlayer`, `_G`, `shared`, random stream and module cache. It sees public services such as ReplicatedStorage and Workspace. ServerStorage contents and server scripts stay on the server. Client code cannot use the simulated DataStore APIs. Joins and leaves sync the roster and fire player events. Disconnects retire scheduled client callbacks.

RemoteEvents support FireServer, FireClient and FireAllClients. RemoteFunctions support InvokeServer and InvokeClient, including yielding handlers. Tables cross the boundary by value and replicated instances are mapped to the recipient's copy. Create remotes before starting clients or call `headless.sync()` after adding them. Sync handles descendants, names, attributes and simple ValueBase changes. A client-side change stays local. General property replication, streaming, physics ownership and transport delays are outside this model.

Clients interleave cooperatively in one Luau VM per test. Use parallel workers for independent simulations. All clients share one virtual clock. Use `task.wait()` before checking a delayed result, or `--duration 600` to run background tasks for another 600 virtual seconds after the main test body returns. See [the multiplayer example](../examples/multiplayer.test.luau) for a complete inventory round trip.

## DataStore fault testing

```sh
rbx-headless --datastore-error-rate 0.15 --datastore-latency 500 --simulate-outage 30 --datastore-budget 60 --seed 17 tests/headless
```

All settings default to zero. Each store is private to its worker. Calls consume one simulated request each, including UpdateAsync. Outage and throttle checks happen at request start. An accepted request consumes a budget slot even if an injected fault follows. The configured delay applies before a call succeeds or throws. Injected failures leave stored values unchanged.

| CLI flag | Luau configuration key | Units |
| --- | --- | --- |
| `--datastore-error-rate` | `errorRate` | Seeded probability from 0 to 1, independent of game randomness |
| `--datastore-latency` | `latencyMs` | Virtual milliseconds per request |
| `--simulate-outage` | `outage` | Seconds from start or reconfiguration |
| `--datastore-budget` | `budget` | Shared rolling 60-second limit, zero for unlimited |

Use the [recovery example](../examples/datastore.test.luau) to exercise deterministic retries.

```luau
local faults = headless.datastore
faults.configure({latencyMs=100, outage=2})
faults.failNext("UpdateAsync", 2) -- fail the next two eligible updates
-- Run your game's retry logic here, then inspect the counts.
print(faults.stats().injected)
```

The simulator uses one simplified budget across all operation types and stores. It does not connect to a live experience or reproduce Roblox's per-operation quotas.

## Runtime behavior

See [server boot and spatial simulation](simulation.md) for `--boot`, `--plain`, `--fail-on-warn`, HTTP fixtures, pathfinding and character movement.

- Load game modules with `require(game:GetService("ReplicatedStorage").Shared.Config)`. Within a ModuleScript, `script` refers to the original instance. Test files can also require relative files such as `require("../src/shared/Util")`. Inline snippets resolve paths from the current directory.
- Without `--play` or `--boot`, loading a place leaves scripts stopped. See [Play](play.md) for automatic startup. Use `headless.start(serverScript)` for a specific server Script. It runs as a background task. Test code should wait for and assert the observable result.
- Each test starts with one simulated player by default. Use `--players 0` and call `headless.join(42, "River")` after wiring PlayerAdded handlers. Use `headless.leave(player)` to trigger PlayerRemoving and `headless.close()` to fire BindToClose callbacks.
- Use `headless.send(player, remote, ...)` to fire a RemoteEvent's server handlers. Inspect `headless.messages` for outgoing events. Each entry has `remote`, `player`, and packed `args`. Simulated clients run in the same worker.
- `task.wait`, delayed callbacks, `os.clock`, and Heartbeat use virtual time. The scheduler waits for tasks launched directly through the test file's task API. Background jobs started by modules or signal handlers only run while the test is active. Wait explicitly for their effects. Uncaught task errors fail the test. Outside Play a missing WaitForChild without a timeout raises after five simulated seconds. See [Play timing](play.md#diagnose-timing-and-client-input) for client startup.
- Legacy `[AUTOTEST] FAIL` output fails the run. A driver printing `[AUTOTEST] PASS` must finish with an `[AUTOTEST] SUMMARY` containing `failed=0`.
- Sprite code that unpacks images at runtime works. `EncodingService` supports `Base64Encode`, `Base64Decode` and Zstd `DecompressBuffer`, with output capped at 64 MiB. `AssetService:CreateEditableImage` returns an image that `Content.fromObject` accepts, with `Size`, `WritePixelsBuffer` and `ReadPixelsBuffer` limited to 1024 x 1024 pixels. Scene capture draws these images. Pixels stay in memory until you call `Destroy` on the image.
- TopbarPlus 3.5 can skip method aliases when Janitor inserts keys into the same table it iterates. The loader restores missing lowercase method aliases on the exported `TopbarPlus.Packages.Janitor` table and reports the count as `topbarJanitorAlias` in simulation limits. It leaves existing aliases and project source unchanged.
- `InputAction:GetState()` reads the keys pressed with `headless.key` through the action's `InputBinding` children, for `Bool`, `Direction1D` and `Direction2D` actions. A disabled action or `InputContext` returns the idle state. Key changes fire `Pressed`, `Released` and `StateChanged` on the client that pressed them. Context priority and sinking are not simulated.
- The server shims model selected Roblox APIs for logic tests. Unsupported members can raise errors. Exact physics, terrain simulation, native rendering, real purchases, device input and full network replication require engine testing. No automatic Studio fallback occurs. Run trusted projects and tests only.


See [optional scene capture](capture.md) for replay recording and offscreen video.

## Pointer input

Send input to a connected player from a test. Use a button from that player's client tree when the test should fail if another control covers its center.

```luau
local p = game.Players.Player1
local root = headless.clientGame(p).Players.LocalPlayer.PlayerGui
headless.tap(p, root.Shop.Buy)
headless.tap(p, Vector2.new(120, 98), "touch")
headless.pointer(p, "down", Vector2.new(400, 300))
headless.pointer(p, "move", Vector2.new(440, 320))
headless.pointer(p, "up", Vector2.new(440, 320))
headless.scroll(p, Vector2.new(440, 320), -1)
```

Positions use pixels from the top left of the capture, like `GetMouseLocation()`. For a default ScreenGui, a point 40 pixels below the top of the GUI is at capture Y 98. The input's `Position.Y` is 40. Pass its X and Y to `ScreenPointToRay`, or pass capture coordinates to `ViewportPointToRay`. The default inset is 58 pixels. Set `headless.guiInset` and `headless.viewport` with Vector2 values to change the layout.

The top visible, active, interactable control takes the input even when fully transparent. Passive overlays can observe input without consuming it. A button activates only if both press and release land on it. A tap by button reports a hidden, clipped, off-screen or covered center. Input that reaches the world runs matching context actions in priority order. `gameProcessedEvent` is true when a control or action consumes the input. Each client tracks its last input type across keyboard, mouse and touch events.

Mouse is the default. Pass `"touch"` to every step of a touch drag. Each client supports one press at a time. Touch retains the same InputObject across moves. A mouse press and release share an object, with separate MouseMovement events in between. Mouse delta is the displacement since the previous simulated mouse sample. Scroll sends a MouseWheel change with the signed amount in `Position.Z`.

In [MCP](mcp.md), call `simulate_pointer` with `{"session":"server-1","userId":1,"action":"tap","x":120,"y":98}`.

## Troubleshooting

| Symptom | What to check |
| --- | --- |
| The terminal cannot find `rbx-headless` | Add Cargo’s bin directory to PATH and reopen the terminal. |
| The build cannot start Rojo | Check `rojo --version`, use a prebuilt place with `-p`, or use `--empty`. |
| No tests found | Pass the file directly or name it `*.test.luau` under `tests/headless`. |
| A script never runs | Start it with `headless.start` or `headless.startClient`. Loading a place alone runs no game scripts. |
| A client cannot see a remote | Create it before connecting clients, or call `headless.sync()` after parenting it. |
| A test stalls | Check for an event with no sender or an unbounded foreground task. Repeat the failed file with its reported `--seed`. |
