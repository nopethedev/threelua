<p align="center"><img src="assets/logo.png" width="140" alt="ThreeLua logo: a moon with a 3"></p>

# ThreeLua

A 3D game engine scripted in Lua, with its own editor. It feels like Roblox Studio, but games have real scenes, modern graphics, and publish to a standalone exe. AI programs can build in it too, through MCP.

![The day level of the Moonfall sample](docs/images/scene1.png)

```lua
-- Scripts live inside objects, and every object has a path.
Scenes.Scene1.Object1.Transparency = 1
Scenes.Scene1.Lamp.Light.Brightness = 3

script.Parent.Touched:Connect(function(hit)
    TweenService:Create(script.Parent, { Position = Vector3.new(0, 10, 0) }, 1):Play()
    task.wait(1)
    Scenes:Load("Scene2")
end)
```

## Start

**Windows:** unzip the [download](https://github.com/nopethedev/threelua/releases/latest) and double-click `ThreeLua.exe`.

**From source** (needs [Rust](https://rustup.rs) and a C compiler):

```bash
cargo run --release -- editor samples/Moonfall
```

| Command | |
|---|---|
| `threelua new <folder>` | Create a project |
| `threelua editor <folder>` | Open the editor |
| `threelua run <folder>` | Play in a window |
| `threelua build <folder> --out Game.exe` | Publish a standalone game |
| `threelua mcp` | Let an AI program work in the editor |
| `threelua check` / `test` / `screenshot` | Check, test and picture a project without a window |

## What is in it

- **Scenes**: several per project, plus prefabs in `Storage` and always-running scripts in `Global`
- **Graphics**: PBR materials, sun, point and spot lights with real-time shadows, ambient occlusion, bloom, fog, atmosphere and clouds, particles, decals, MSAA and FXAA, 4K, HDR output
- **Gameplay**: physics, constraints, a ready-made character and camera, tweens, sound, click detectors and prompts, saving
- **Interface**: Scale and Offset, lists, grids, corners, gradients, scrolling, text boxes, billboards
- **Animation**: a timeline with recording, easing and markers that can move and change any object
- **AI**: an [MCP server](docs/mcp.md), so you can watch an AI build, script and test in your open project
- **Editor**: object tree, properties, move, rotate and scale tools, interface layout tools, a script editor that knows your objects, instant play testing, one-click publishing as a single exe or an exe with its files beside it

![The editor](docs/images/editor.png)

## The Lua API in short

| | |
|---|---|
| Objects | `Instance.new`, `:Clone`, `:Destroy`, `:FindFirstChild`, `:WaitForChild`, `:GetChildren`, attributes, tags |
| Parts | `Position`, `Rotation`, `CFrame`, `Size`, `Color`, `Material`, `Roughness`, `Metallic`, `Emissive`, `Transparency`, `Anchored`, `CanCollide`, `Velocity` |
| Events | `Touched`, `Changed`, `Activated`, `MouseClick`, `Triggered`, `Died`, with `:Connect`, `:Once`, `:Wait` |
| Time | `task.wait`, `task.spawn`, `task.delay`, `RunService.Heartbeat`, `RunService.RenderStepped` |
| Input | `Input.KeyDown("W")`, `Input.MouseTarget`, `UserInputService.InputBegan` |
| Services | `Scenes`, `Players`, `Lighting`, `TweenService`, `SoundService`, `GameSettings`, `SaveService`, `CollectionService`, `Debris` |
| Extras | `+=`, `continue`, `` `text {value}` ``, `for k, v in list do` |

Full documentation: [docs](docs/README.md), starting with [Getting started](docs/getting-started.md) and [Scripting](docs/scripting.md). Coming from Roblox? See [what is different](docs/roblox.md).

## Not there yet

Multiplayer, terrain, skinned meshes and macOS builds.

## License notes

The bundled fonts keep their own licenses, see `assets/fonts`.
