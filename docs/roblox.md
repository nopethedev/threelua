# Coming from Roblox

Most of what you know works: `Instance.new`, `Touched:Connect`, `task.wait`, `TweenService`, `RunService`, `UserInputService`, `Humanoid`, `ProximityPrompt`, `UDim2`, attributes, tags, `game:GetService(...)`.

| Roblox | ThreeLua |
|---|---|
| One Workspace per place | Several scenes; `workspace` is the active one |
| Switching places with TeleportService | `Scenes:Load("Name")` |
| ReplicatedStorage, ServerStorage | `Storage` |
| ServerScriptService | `Global`, or a script inside any object |
| Server and client | One machine, one player |
| StarterGui | A `ScreenGui` in the scene, or in Global |
| DataStoreService | `SaveService` (on the player's computer) |
| `rbxassetid://123` | Files: `assets/image.png` |
| Neon material | `Material = "Neon"`, and `Emissive` on any part |
| Luau | Lua 5.4 with [extras](scripting.md#lua-syntax-and-extras) |

Not in ThreeLua yet: multiplayer, terrain, animated characters from files, animation editor, and type annotations.
