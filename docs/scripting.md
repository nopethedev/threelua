# Scripting

ThreeLua runs Lua 5.4. A script is an object in the tree, and its code is its `Source` property. It starts when the scene starts, or as soon as it is put into the running scene.

- [Finding objects](#finding-objects)
- [Creating, copying and removing](#creating-copying-and-removing)
- [Events](#events)
- [Time](#time)
- [Input](#input)
- [Moving things](#moving-things)
- [Physics](#physics)
- [The character](#the-character)
- [Tweens, sounds and particles](#tweens-sounds-and-particles)
- [Sharing code](#sharing-code)
- [Lua syntax and extras](#lua-syntax-and-extras)
- [When something goes wrong](#when-something-goes-wrong)

## Finding objects

```lua
script.Parent                            -- the object this script is in
workspace.Door                           -- an object in the active scene
Scenes.Scene1.Lamp.Light                 -- full path, starting at the scene
workspace:FindFirstChild("Door")         -- nil instead of an error when missing
workspace:FindFirstChild("Door", true)   -- searches everything inside
workspace:WaitForChild("Door")           -- waits until it exists
```

Use brackets for names with spaces: `workspace["Big Door"]`. Properties and methods win over children with the same name.

## Creating, copying and removing

```lua
local part = Instance.new("Part")
part.Size = Vector3.new(4, 1, 4)
part.Position = Vector3.new(0, 10, 0)
part.Material = "Metal"                  -- or Enum.Material.Metal
part.Anchored = true
part.Parent = workspace                  -- now it is in the world

local copy = part:Clone()
copy.Position += Vector3.new(6, 0, 0)
copy.Parent = workspace

part:Destroy()                           -- scripts inside stop too
```

Set `Parent` last. Until then the object is not part of the world.

Attributes store your own values on an object, are saved with the scene and show in the editor:

```lua
part:SetAttribute("Coins", 5)
print(part:GetAttribute("Coins"))
```

## Events

```lua
local connection = part.Touched:Connect(function(other) print(other.Name) end)
connection:Disconnect()

part.Touched:Once(function() end)        -- only the first time
local other = part.Touched:Wait()        -- pause this script until it happens

part:GetPropertyChangedSignal("Color"):Connect(function() end)
```

Every handler runs in its own thread, so it can wait without blocking anything. Use a `BindableEvent` object for your own events: `event:Fire(1, 2)` and `event.Event:Connect(...)`.

## Time

```lua
task.wait(1)                             -- seconds; without a number, one frame
task.spawn(function() end)               -- run something alongside
task.delay(3, function() end)            -- run it later

RunService.Heartbeat:Connect(function(dt)
    part.Rotation += Vector3.new(0, 90 * dt, 0)
end)
```

Multiply by `dt` (seconds since the last frame) so that speed does not depend on the frame rate. `RenderStepped` runs just before drawing and suits cameras.

A loop that never waits is stopped with an error instead of freezing the game.

## Input

```lua
RunService.Heartbeat:Connect(function()
    if Input.KeyPressed("E") then print("pressed") end       -- once
    if Input.KeyDown("LeftShift") then print("held") end     -- every frame
    if Input.MousePressed(1) then print(Input.MouseTarget) end
end)

-- or the Roblox way
UserInputService.InputBegan:Connect(function(input, gameProcessed)
    if gameProcessed then return end     -- the player clicked a button or is typing
    if input.KeyCode == Enum.KeyCode.F then print("F") end
end)
```

Put a `ClickDetector` in a part to make it clickable, or a `ProximityPrompt` for "press E" prompts.

## Moving things

`Rotation` is in degrees. `CFrame` combines position and rotation:

```lua
part.CFrame = CFrame.lookAt(part.Position, target.Position)
part.CFrame *= CFrame.fromDegrees(0, 45, 0)
model:PivotTo(CFrame.new(0, 5, 0))       -- moves a whole model
```

Anchored parts that a script or tween moves push unanchored parts and carry characters standing on them.

## Physics

Parts that are not `Anchored` fall and collide. `CanCollide = false` lets things pass through but still fires `Touched`.

```lua
part.Velocity = Vector3.new(0, 50, 0)
part:ApplyImpulse(Vector3.new(0, 20, 0) * part:GetMass())

local params = RaycastParams.new()
params.FilterDescendantsInstances = { script.Parent }
local hit = workspace:Raycast(origin, direction * 100, params)
if hit then print(hit.Instance, hit.Position, hit.Normal, hit.Distance) end

for _, p in workspace:GetPartsInRadius(Vector3.zero, 20) do print(p.Name) end
```

Connect parts with `WeldConstraint`, `HingeConstraint`, `RopeConstraint` and `SpringConstraint`. Change gravity with the scene's `Gravity`.

## The character

A scene with a `SpawnLocation` gets a player character that walks, jumps and has a camera. A scene without one, such as a menu, does not.

```lua
local player = Players.LocalPlayer
local character = player.Character or player.CharacterAdded:Wait()
local humanoid = character:WaitForChild("Humanoid")
humanoid.WalkSpeed = 24
humanoid.JumpPower = 60
humanoid:TakeDamage(25)
humanoid.Died:Connect(function() print("ouch") end)
```

To check whether the player touched something:

```lua
part.Touched:Connect(function(hit)
    if Players:GetPlayerFromCharacter(hit.Parent) then print("player!") end
end)
```

For your own camera, set `workspace.CurrentCamera.CameraType = "Scriptable"` and change its `CFrame` in `RenderStepped`.

Every scene always has a `Camera` and a `Lighting` object. Use `workspace.CurrentCamera` and `Lighting` instead of creating more; only the first one of each is used.

## Tweens, sounds and particles

```lua
TweenService:Create(door, { Position = door.Position + Vector3.new(0, 8, 0) }, 1):Play()

local info = TweenInfo.new(2, "Sine", "InOut", -1, true)   -- forever, back and forth
TweenService:Create(door, info, { Transparency = 0.5 }):Play()

SoundService:Play("threelua://coin", 0.5)                  -- built in
SoundService:Play("assets/door.ogg")                       -- your own file
script.Parent.Sound:Play()                                 -- a Sound inside a part is positional

script.Parent.ParticleEmitter:Emit(30)
```

Built-in sounds: `click hover coin jump land step hit explosion powerup win lose laser door wind blip whoosh`.

## Sharing code

A `ModuleScript` returns a value, usually a table. Keep modules in `Storage`:

```lua
-- Storage.Shop (ModuleScript)
local Shop = {}
function Shop.price(level) return level * 10 end
return Shop
```

```lua
local Shop = require(Storage.Shop)
print(Shop.price(3))
```

`shared` and `_G` are tables that every script sees and that survive scene changes.

## Lua syntax and extras

All of Lua 5.4 works. These Luau habits work too:

| Write | Meaning |
|---|---|
| `x += 1` (also `-= *= /= //= %= ^= ..=`) | `x = x + 1` |
| `continue` | Skip to the next round of a loop |
| `a != b` | Same as `a ~= b` |
| `` `Score: {score}` `` | Text with values in it |
| `for k, v in list do` | Loop over a table without `pairs` |

**Not supported:** type annotations (`local x: number`) and `if` used as a value (`local a = if b then 1 else 2`). Write `local a = b and 1 or 2` for the second one.

`unpack` from older Lua is called `table.unpack`.

Scripts cannot read files, start programs or use the network. Use `SaveService` to store data.

## When something goes wrong

Errors name the script and line, and the Output panel jumps there when you click them. Misspelled names get a suggestion. An error stops only the thread it happened in.

Check a whole project without opening it:

```bash
threelua check MyGame
```
