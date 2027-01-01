# Interface

Put a `ScreenGui` in a scene and build the interface inside it from `Frame`, `TextLabel`, `TextButton`, `TextBox`, `ImageLabel`, `ImageButton` and `ScrollingFrame`. A `ScreenGui` in Global stays on screen in every scene.

```lua
local button = script.Parent
button.Activated:Connect(function()
    Scenes:Load("Scene1")
end)
```

## Scale and Offset

Positions and sizes are `UDim2` values: a share of the parent (**scale**) plus pixels (**offset**).

```lua
frame.Size = UDim2.new(0.5, 0, 0, 80)      -- half the width, 80 pixels high
frame.Position = UDim2.fromScale(0.5, 0.5) -- the middle
frame.AnchorPoint = Vector2.new(0.5, 0.5)  -- measured from the frame's own middle
```

Scale follows the window size, offset stays the same size. Use scale for layout and offset for margins and text bars.

## Layout tools in the editor

Select an interface object to get handles in the viewport. Drag to move, drag the handles to resize, and it snaps to the edges and centres of its neighbours. The **UI: Scale / UI: Offset** switch in the toolbar decides which of the two a drag changes.

The Layout section of the Properties panel has:

- the nine-point pin, which sets anchor and position together
- **To scale** and **To offset**, which convert without moving anything
- **Keep ratio**, which adds a `UIAspectRatioConstraint`
- **Fill parent**

The screen button in the toolbar previews other screen shapes, so you can check a phone or an ultrawide monitor.

## Styling and arranging

Add these inside an object: `UICorner`, `UIStroke`, `UIGradient`, `UIPadding`, `UIListLayout`, `UIGridLayout`, `UIScale`, `UIAspectRatioConstraint`. See the [class reference](class-reference.md).

## Interface in the world

A `BillboardGui` inside a part floats above it, for name tags and markers.

## Images and decals

Drop a PNG or JPG on the editor window to import it into `assets/`. Use it in an `ImageLabel`, or put a `Decal` in a part:

```lua
local decal = Instance.new("Decal", part)
decal.Image = "assets/poster.png"
decal.Face = "Front"
```

`Texture` is a decal that repeats every `StudsPerTile`.
