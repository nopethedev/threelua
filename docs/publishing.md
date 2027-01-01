# Publishing and the command line

## Publish

Press **Publish** in the editor. You get one file that contains the engine and your whole project, and players only need that file. They do not see the editor.

From the command line:

```bash
threelua build MyGame --out MyGame.exe
```

This makes a game for the system you are on. For another system, point to that system's ThreeLua program:

```bash
threelua build MyGame --out MyGame.exe --runtime path/to/ThreeLua.exe
```

Notes:

- The exe is not code-signed, so Windows may show a SmartScreen warning.
- The project is packed, not encrypted. Do not put secrets in it.
- macOS has not been built or tested.

In a running game, F11 or Alt+Enter toggles fullscreen and F9 shows frame statistics in the title.

## Commands

| | |
|---|---|
| `threelua` | Open the editor's start screen |
| `threelua new <folder>` | Create a project |
| `threelua editor <folder>` | Edit a project |
| `threelua run <folder>` | Play it in a window |
| `threelua build <folder>` | Make a standalone game |
| `threelua check <folder>` | Find script and project mistakes |
| `threelua test <folder>` | Run every scene without a window and report errors |
| `threelua screenshot <folder>` | Render a picture without a window |
| `threelua docs <folder>` | Write the Lua reference |

`threelua help` lists the options. `check` and `test` return an error code, so they work in automated builds.
