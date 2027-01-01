# Publishing and the command line

## Publish

Press **Publish** in the editor and choose how the game is packed:

| | |
|---|---|
| **One file** | The engine and the whole project in one exe. Players only need that file. |
| **Program and game files** | A folder with the exe and a `data` folder next to it that holds the scenes, models and sounds. Better for big games: an update only replaces the files that changed. Keep the exe and `data` together. |

Players never see the editor.

From the command line:

```bash
threelua build MyGame --out MyGame.exe
```

This makes a game for the system you are on. Add `--separate` for the exe with a `data` folder. For another system, point to that system's ThreeLua program:

```bash
threelua build MyGame --out MyGame.exe --runtime path/to/ThreeLua.exe
```

Notes:

- The exe is not code-signed, so Windows may show a SmartScreen warning.
- Neither way encrypts the project. Do not put secrets in it.
- macOS has not been built or tested.

In a running game, F11 or Alt+Enter toggles fullscreen (this can be turned off in the project settings) and F9 shows frame statistics in the title.

## Commands

| | |
|---|---|
| `threelua` | Open the editor's start screen |
| `threelua new <folder> --template player` | Create a project: `blank`, `base`, `player` or `demo` |
| `threelua editor <folder>` | Edit a project |
| `threelua run <folder>` | Play it in a window |
| `threelua build <folder>` | Make a standalone game |
| `threelua check <folder>` | Find script and project mistakes |
| `threelua test <folder>` | Run every scene without a window and report errors |
| `threelua screenshot <folder>` | Render a picture without a window |
| `threelua mcp [folder]` | Let an [AI program](mcp.md) work in the editor |
| `threelua docs <folder>` | Write the Lua reference |

`threelua help` lists the options. `check` and `test` return an error code, so they work in automated builds.
