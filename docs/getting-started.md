# Getting started

## Windows

Unzip the download anywhere and double-click `ThreeLua.exe`. It opens the editor's start screen, where you choose what to start with. Nothing is installed.

![The start screen](images/home.png)

| | |
|---|---|
| **Blank** | A camera, the sun and the sky |
| **Base** | Ground and a few things, without a character |
| **Base with Player** | The same with a character that walks, jumps and has a camera behind it |
| **Demo** | Your own copy of Moonfall, the sample game |

ThreeLua needs a graphics driver with DirectX 12 or Vulkan.

## From source

Install [Rust](https://rustup.rs) and a C compiler, then:

```bash
cargo run --release -- editor samples/Moonfall
```

On Linux you also need the ALSA development package (`libasound2-dev` on Ubuntu).

## Your first script

1. Create a **Base with Player** project. It starts with a `Scene1` that holds a ground, a spawn point, `Object1` and a `Lamp`.
2. Select `Object1` in the Explorer, press the **+** next to it and choose **Script**. The script now lives inside the object.
3. Double-click the script and write:

```lua
local part = script.Parent

part.Touched:Connect(function(hit)
    part.Color = Color3.fromRGB(255, 180, 60)
    task.wait(1)
    part.Color = Color3.fromRGB(90, 140, 200)
end)
```

4. Press **F5** to play and walk into the box with WASD. Press **F5** again to stop. Stopping puts everything back the way it was.

Scripts can reach any object by its path, starting at the scene:

```lua
Scenes.Scene1.Object1.Transparency = 1
Scenes.Scene1.Lamp.Light.Brightness = 3
```

Next: [Scripting](scripting.md).
