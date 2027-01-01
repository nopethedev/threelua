# Scenes

A project is a list of scenes. Each scene is its own tree of objects with its own lighting, camera and interface. One scene runs at a time, and `workspace` is always that scene.

```lua
Scenes:Load("Level2")       -- switch scene
Scenes:Reload()             -- restart this one
print(Scenes.ActiveScene.Name)
```

Leaving a scene stops its scripts and resets it, so it is fresh the next time. You can read and change objects of a scene that is not running, but loading it starts from its design again.

The start scene is set in **File > Project settings**. **F5** plays the scene you are editing, **Shift+F5** starts from the start scene.

## Things that outlive a scene

- **Global** holds scripts, sounds and interface that keep running while scenes change, such as music.
- **Storage** holds prefabs and modules. Nothing in it is visible or runs.
- `shared` keeps values between scenes.
- `SaveService` keeps values after the game is closed.

```lua
-- spawn a prefab
local coin = Storage.Coin:Clone()
coin.Position = Vector3.new(0, 5, 0)
coin.Parent = workspace

-- saving
SaveService:Set("best", 120)
print(SaveService:Get("best", 0))
```

## Files

```text
MyGame/
  project.json        name, start scene, window and graphics settings
  scenes/Scene1.json  one file per scene, scripts included
  storage.json        Storage
  global.json         Global
  assets/             images, meshes and sounds
```

Everything is plain text, so projects work well with git.
