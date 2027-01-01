# The editor

![The editor](images/editor.png)

- **Explorer** (left): all scenes, Storage and Global. Drag to move objects into each other, double-click a script to open it, right-click for more. The **+** on a row adds something inside it.
- **Viewport** (middle): click to select, drag the arrows to move. Dragging the object itself slides it along surfaces.
- **Properties** (right): everything about the selection. With several objects selected, a change applies to all of them.
- **Output, Assets and Animation** (bottom): messages from scripts, the project's files, and the [timeline](animation.md). Drop files on the window to import them, and drag assets into the scene.

## Testing

**F5** plays the current scene inside the editor. While it runs you can select objects, read and change their properties, and run Lua in the command bar under the Output. **F8** frees the mouse. **Stop** restores the scene exactly as it was before.

![Playing in the editor](images/editor-play.png)

## Scripts

![The script editor](images/editor-script.png)

The script editor knows your project: after `Scenes.Scene1.` it offers the objects in that scene, and after an object it offers its properties, methods and events. Mistakes are underlined while you type.

## Interface tools

![Editing the interface](images/editor-ui.png)

See [Interface](ui.md).

## Shortcuts

| Keys | |
|---|---|
| F5, Shift+F5 | Play or stop, play from the start scene |
| F6 | Pause |
| F8 | Free the mouse while playing |
| Right mouse + WASD, Q, E | Fly (Shift is slower, holding a key speeds up) |
| F | Frame the selection |
| 1, 2, 3, 4 | Select, move, rotate, scale |
| Ctrl+Z, Ctrl+Y | Undo, redo |
| Ctrl+S | Save |
| Ctrl+D | Duplicate |
| Ctrl+C, X, V | Copy, cut, paste |
| Ctrl+G, Ctrl+Shift+G | Group, ungroup |
| F2, Delete | Rename, delete |
| Ctrl+F, Ctrl+/ | In scripts: find, toggle comment |

## Settings

**File > Project settings** belong to the game: name and icon, window, frame rate limit, graphics, volume, mouse, character. Scripts can change most of them while the game runs through [`GameSettings`](libraries.md#gamesettings), which is how you build an options menu.

**File > Editor settings** are your own: theme, interface size, script text size, camera speed, autosave, AI connections.
