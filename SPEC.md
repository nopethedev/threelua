# ThreeLua engine spec

ThreeLua is a 3D game engine written in Rust, scripted in Lua (Lua 5.4). It is meant to feel like Roblox but with real scenes and better graphics.

## Core rules

- A project has several scenes. Each scene has a tree of objects (Instances).
- Objects are reached by path, starting from the global `Scenes` table:
  ```lua
  Scenes.Scene1.Object1.Transparency = 1
  Scenes.Scene1.Lamp.Light.Brightness = 3
  Scenes.Menu.Title.Text = "ThreeLua"
  ```
- Scripts are coded inside the objects they belong to. You do not drag scripts onto objects. A Script object holds its own source code (`Source`), and inside that script `script.Parent` is the object the script lives in.
- Dragging a script onto an object may still work as an extra, but it is never the only way.
- Scripting should otherwise feel like Roblox: properties, methods, events (`Changed`, `Touched`, `Activated`), `task.wait`, `game`-like globals, services such as `Players`, `RunService`, `Input`, `TweenService`, `Lighting`.

## Graphics

Better than Roblox defaults: physically based materials (albedo, roughness, metallic), directional and point lights, real-time shadows, bloom, tone mapping, anti-aliasing, skybox, fog, particles.

## Rendering stack

Rust + wgpu for the GPU layer, winit for windows. Lua through mlua (Lua 5.4, LuaJIT-style speed not required). The engine must run headless in tests, with offscreen rendering on a software adapter when no GPU is present.

## Script API draft

- `Instance.new("Part")`, `:Destroy()`, `:FindFirstChild(name)`, `:GetChildren()`, `:Clone()`.
- Common properties: `Name`, `Parent`, `Transparency`, `Color` / `Color3`, `Position`, `Rotation`, `Size`, `Material`, `CanCollide`, `Anchored`.
- 3D object types: `Part`, `Model`, `Camera`, `PointLight`, `SpotLight`, `Sky`, `ParticleEmitter`, `TextLabel` (billboard or UI), `Script`, `LocalScript`.
- Events: `part.Touched:Connect(function(other) end)`, `script.Changed`, `button.Activated`.
- Loop hooks: `task.wait(seconds)`, `RunService.Heartbeat:Connect(function(dt) end)`.
- Input: `Input.KeyDown("W")`, `Input.MouseDelta`.
- Tweening: `TweenService:Create(obj, {Transparency = 1}, 0.5):Play()`.

## Deliverables

- `cargo build`, `cargo test` pass.
- CLI that runs a project folder (`threelua run path/to/project`) and opens a window with the scene running.
- Sample project with multiple scenes and scripts inside objects.
- README covering the API.
