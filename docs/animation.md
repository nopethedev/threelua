# Animation

An `Animation` moves the object it is in, and anything inside that object, along keyframes. It can also change other properties: colors, light brightness, transparency, interface positions.

![The Animation tab](images/editor-animation.png)

For a single movement from a script, a [tween](scripting.md#tweens-sounds-and-particles) is shorter. Use an animation when several things move together or you want to see what you are doing.

## Making one

1. Select an object, open the **Animation** tab at the bottom and press **New animation**. For a door made of several parts, select their Model.
2. Drag the playhead to another moment, for example 1 second.
3. Move, turn or change the object. While the red button is on, each change becomes a key at the playhead. A new track also gets a key at the start with the old value.
4. Press the play button to watch it.

The scene itself does not change. Saving and playing always start from the design, whatever the playhead shows. With the red button off, edits change the design as usual.

| | |
|---|---|
| Drag on the ruler | Move the playhead |
| Click, Ctrl+click, drag a box | Select keys |
| Drag a key | Move it in time. It sticks to 0.05 s unless Alt is held |
| Double-click a track | Add a key without changing the movement |
| Double-click the Markers row | Add a marker |
| K | Add a key for the selected object at the playhead |
| Space | Preview |
| Delete, Ctrl+C, Ctrl+V | Delete, copy and paste keys |
| Ctrl+wheel, Shift+wheel | Zoom, scroll |

With keys selected, the corner above the track names sets their easing: how the value travels to the next key. `Hold` keeps the value and then jumps.

These shortcuts work while the mouse is over the timeline.

## Turning around a hinge

`PivotOffset` on a part moves the point it turns around. For a door 4 studs wide, set it to `-2, 0, 0`. The rotate tool and the animation then swing the door around its edge.

The **Character** in the insert menu is a figure whose arms and legs already turn at the shoulders and hips.

## Playing it

Turn on **Autoplay** to start with the scene, or use a script:

```lua
local door = script.Parent
local open = door.Open -- the Animation

door.ClickDetector.MouseClick:Connect(function()
    open:Play()
    open.Ended:Wait()
    print("The door is open")
end)

open.MarkerReached:Connect(function(name)
    if name == "Slam" then
        door.SlamSound:Play()
    end
end)
```

`PlaybackSpeed = -1` plays backwards, and `TimePosition` jumps to a moment. All members are in the [class reference](class-reference.md#animation).

## Good to know

- Positions are stored relative to where the object stood when the first key was made. Move or copy the object and the animation goes along.
- Tracks find objects by name. Two objects with the same name in the same place cannot both be animated, and renaming an object breaks its tracks (the row turns red).
- Animated parts push physics objects, but they should be anchored themselves.
- There is no mesh skinning. Characters are made of parts.
