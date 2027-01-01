//! Methods, events and read-only members of every class, plus the Lua libraries and globals.
//! Lua lookups, editor autocomplete and the generated API reference use these tables.
use crate::schema::{schema, ClassDef};
use std::collections::HashMap;
use std::sync::OnceLock;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum K {
    Method,
    Event,
    ReadOnly,
}
use K::*;
pub struct Member {
    pub class: &'static str,
    pub kind: K,
    pub name: &'static str,
    /// Arguments and return type as shown in the docs.
    pub sig: &'static str,
    pub doc: &'static str,
}
macro_rules! members {
    ($($c:literal { $($k:ident $n:ident $s:literal $d:literal;)* })*) => {
        pub const MEMBERS: &[Member] = &[$($(Member { class: $c, kind: $k, name: stringify!($n), sig: $s, doc: $d },)*)*];
    };
}
members! {
    "Instance" {
        ReadOnly ClassName "string" "Name of the object's class.";
        Method Destroy "()" "Removes the object and everything inside it. Scripts inside stop.";
        Method Clone "() -> Instance" "Deep copy with Parent set to nil. Scripts inside run once the copy is in the active scene.";
        Method FindFirstChild "(name: string, recursive: boolean?) -> Instance?" "First child with that name, or nil.";
        Method FindFirstChildOfClass "(class: string) -> Instance?" "First child of exactly that class.";
        Method FindFirstChildWhichIsA "(class: string, recursive: boolean?) -> Instance?" "First child of that class or one derived from it.";
        Method FindFirstAncestor "(name: string) -> Instance?" "Closest ancestor with that name.";
        Method FindFirstAncestorOfClass "(class: string) -> Instance?" "Closest ancestor of that class.";
        Method WaitForChild "(name: string, timeout: number?) -> Instance?" "Waits until the child exists. Warns after 5 seconds when no timeout is given.";
        Method GetChildren "() -> {Instance}" "Array of direct children.";
        Method GetDescendants "() -> {Instance}" "Array of everything inside.";
        Method ClearAllChildren "()" "Destroys every child.";
        Method IsA "(class: string) -> boolean" "Whether the object is of that class or derived from it.";
        Method IsDescendantOf "(other: Instance) -> boolean" "Whether it is somewhere inside `other`.";
        Method IsAncestorOf "(other: Instance) -> boolean" "Whether `other` is somewhere inside it.";
        Method GetFullName "() -> string" "Path such as `Scenes.Scene1.Lamp`.";
        Method SetAttribute "(name: string, value: any)" "Stores a custom value on the object. nil removes it. Saved with the scene.";
        Method GetAttribute "(name: string) -> any" "Reads a custom value.";
        Method GetAttributes "() -> {[string]: any}" "All custom values.";
        Method AddTag "(tag: string)" "Adds a tag, see CollectionService.";
        Method RemoveTag "(tag: string)" "Removes a tag.";
        Method HasTag "(tag: string) -> boolean" "Whether it has the tag.";
        Method GetTags "() -> {string}" "All tags.";
        Method GetPropertyChangedSignal "(property: string) -> Signal" "Signal that fires when one property changes.";
        Method GetAttributeChangedSignal "(attribute: string) -> Signal" "Signal that fires when one attribute changes.";
        Event Changed "(property: string)" "A property changed. Value objects pass the new value instead. Physics movement does not fire it.";
        Event ChildAdded "(child: Instance)" "A child was added.";
        Event ChildRemoved "(child: Instance)" "A child was removed.";
        Event DescendantAdded "(descendant: Instance)" "Something was added anywhere inside.";
        Event AncestryChanged "(child: Instance, parent: Instance?)" "The object or one of its ancestors was moved.";
        Event Destroying "()" "The object is about to be destroyed.";
    }
    "DataModel" {
        Method GetService "(name: string) -> Service" "Same as using the service's global, for example `game:GetService(\"RunService\")`.";
        Method Quit "()" "Closes the game. In the editor it stops the play test.";
    }
    "Scenes" {
        Method Load "(name: string)" "Switches scene at the end of the frame. The scene you leave is reset to how it was designed.";
        Method Reload "()" "Restarts the active scene.";
        Method GetActive "() -> Scene" "Same as `Scenes.ActiveScene`.";
        Event SceneLoaded "(scene: Scene)" "A scene finished loading. Useful in Global scripts.";
    }
    "Scene" {
        ReadOnly CurrentCamera "Camera" "The scene's camera.";
        Method Raycast "(origin: Vector3, direction: Vector3, params: RaycastParams?) -> RaycastResult?" "First part hit by the ray. The direction's length is the range. The result has Instance, Position, Normal, Distance and Material.";
        Method GetPartsInBox "(cframe: CFrame, size: Vector3) -> {BasePart}" "Parts overlapping a box.";
        Method GetPartsInRadius "(position: Vector3, radius: number) -> {BasePart}" "Parts whose centre or surface is within the radius.";
    }
    "Model" {
        Method PivotTo "(cframe: CFrame)" "Moves every part so the model's pivot lands on the CFrame.";
        Method GetPivot "() -> CFrame" "PrimaryPart's CFrame, or the centre of the model.";
        Method MoveTo "(position: Vector3)" "Moves the model's pivot, keeping its rotation.";
        Method GetBoundingBox "() -> (CFrame, Vector3)" "Centre and size of the box around all parts.";
        Method GetExtentsSize "() -> Vector3" "Size of the box around all parts.";
    }
    "BasePart" {
        Method PivotTo "(cframe: CFrame)" "Same as setting CFrame.";
        Method GetPivot "() -> CFrame" "Same as reading CFrame.";
        Method GetMass "() -> number" "Mass computed from size, shape and Density.";
        Method ApplyImpulse "(impulse: Vector3)" "Instant push through the centre of mass.";
        Method ApplyAngularImpulse "(impulse: Vector3)" "Instant twist.";
        Method GetTouchingParts "() -> {BasePart}" "Parts overlapping this part's box right now.";
        Event Touched "(other: BasePart)" "Another part started touching. One of the two must be unanchored or moving.";
        Event TouchEnded "(other: BasePart)" "Another part stopped touching.";
    }
    "Camera" {
        Method WorldToScreenPoint "(position: Vector3) -> (Vector3, boolean)" "Screen position in UI pixels with depth in Z, and whether it is in view.";
        Method ScreenPointToRay "(x: number, y: number) -> Ray" "Ray with Origin and Direction through a UI pixel.";
    }
    "ParticleEmitter" {
        Method Emit "(count: number)" "Spawns particles right now, even while Enabled is false.";
        Method Clear "()" "Removes every live particle.";
    }
    "Sound" {
        ReadOnly TimeLength "number" "Length in seconds.";
        ReadOnly IsPlaying "boolean" "Same as Playing.";
        Method Play "()" "Plays from the start.";
        Method Stop "()" "Stops and rewinds.";
        Method Pause "()" "Stops without rewinding.";
        Method Resume "()" "Continues after Pause.";
        Event Ended "()" "Playback reached the end.";
    }
    "Animation" {
        ReadOnly IsPlaying "boolean" "Same as Playing.";
        Method Play "(fadeSeconds: number?)" "Plays from the start, blending in from the current look when given a time.";
        Method Stop "()" "Stops and goes back to the first moment.";
        Method Pause "()" "Stops where it is.";
        Method Resume "()" "Continues after Pause.";
        Event Ended "()" "Reached the end. Does not fire while Looped is on.";
        Event MarkerReached "(name: string)" "Playback passed a marker, set in the Animation tab.";
    }
    "ClickDetector" {
        Event MouseClick "(player: Player)" "The part was clicked.";
        Event RightMouseClick "(player: Player)" "The part was right-clicked.";
        Event MouseHoverEnter "(player: Player)" "The mouse moved onto the part.";
        Event MouseHoverLeave "(player: Player)" "The mouse left the part.";
    }
    "ProximityPrompt" {
        Event Triggered "(player: Player)" "The key was pressed (or held long enough).";
        Event PromptShown "()" "The player came into range.";
        Event PromptHidden "()" "The player left.";
    }
    "Humanoid" {
        ReadOnly MoveDirection "Vector3" "Direction the character is trying to walk.";
        ReadOnly State "Enum.HumanoidState" "Idle, Running, Jumping, Falling or Dead.";
        Method TakeDamage "(amount: number)" "Lowers Health.";
        Method Jump "()" "Jumps if on the ground.";
        Method MoveTo "(position: Vector3)" "Walks towards a position. Works for NPC models as well.";
        Method Move "(direction: Vector3)" "Walks in a direction until told otherwise.";
        Event Died "()" "Health reached 0.";
        Event HealthChanged "(health: number)" "Health changed.";
        Event StateChanged "(old: Enum.HumanoidState, new: Enum.HumanoidState)" "The movement state changed.";
        Event MoveToFinished "(reached: boolean)" "A MoveTo arrived or gave up.";
    }
    "Players" {
        Method GetPlayers "() -> {Player}" "Array holding the local player.";
        Method GetPlayerFromCharacter "(character: Model) -> Player?" "The player who owns a character model.";
        Event PlayerAdded "(player: Player)" "Runs once for the local player as soon as you connect.";
    }
    "Player" {
        Method LoadCharacter "()" "Respawns the character at a SpawnLocation.";
        Event CharacterAdded "(character: Model)" "A character spawned.";
        Event CharacterRemoving "(character: Model)" "The character is about to be removed.";
    }
    "GuiObject" {
        ReadOnly AbsolutePosition "Vector2" "Position on the screen in UI pixels.";
        ReadOnly AbsoluteSize "Vector2" "Size on the screen in UI pixels.";
        Event MouseEnter "()" "The mouse moved onto the element.";
        Event MouseLeave "()" "The mouse left the element.";
    }
    "TextButton" {
        Event Activated "()" "The button was clicked.";
        Event MouseButton1Click "()" "Same as Activated.";
        Event MouseButton1Down "()" "The left button went down on it.";
        Event MouseButton1Up "()" "The left button was released on it.";
        Event MouseButton2Click "()" "It was right-clicked.";
    }
    "ImageButton" {
        Event Activated "()" "The button was clicked.";
        Event MouseButton1Click "()" "Same as Activated.";
        Event MouseButton1Down "()" "The left button went down on it.";
        Event MouseButton1Up "()" "The left button was released on it.";
        Event MouseButton2Click "()" "It was right-clicked.";
    }
    "TextBox" {
        Method CaptureFocus "()" "Starts typing into the box.";
        Method ReleaseFocus "()" "Stops typing.";
        Method IsFocused "() -> boolean" "Whether the player is typing in it.";
        Event Focused "()" "The player clicked into the box.";
        Event FocusLost "(enterPressed: boolean)" "The player finished typing.";
    }
    "BindableEvent" {
        Method Fire "(...)" "Calls everything connected to Event with these arguments.";
        Event Event "(...)" "Fires when Fire is called.";
    }
}

pub fn members_of(class: &ClassDef) -> impl Iterator<Item = &'static Member> + '_ {
    MEMBERS.iter().filter(|m| class.is_a(m.class))
}
pub fn find(class: &ClassDef, name: &str) -> Option<&'static Member> {
    static M: OnceLock<HashMap<&'static str, HashMap<&'static str, &'static Member>>> = OnceLock::new();
    let m = M.get_or_init(|| {
        schema().classes.iter().map(|c| (c.name, members_of(c).map(|m| (m.name, m)).collect())).collect()
    });
    m.get(class.name)?.get(name).copied()
}

/// Libraries and services that are not instances: (name, description, [(member, description)]).
pub type Lib = (&'static str, &'static str, &'static [(&'static str, &'static str)]);
pub const LIBS: &[Lib] = &[
    ("task", "Scheduling. Every script and event handler runs in its own thread, so waiting never freezes the game.", &[
        ("task.wait(seconds: number?) -> number", "Pauses this thread. Returns the time that really passed. Without an argument it waits one frame."),
        ("task.spawn(fn, ...) -> thread", "Runs a function in a new thread immediately."),
        ("task.defer(fn, ...) -> thread", "Runs a function at the end of the current step."),
        ("task.delay(seconds, fn, ...) -> thread", "Runs a function later."),
        ("task.cancel(thread)", "Stops a thread made by the functions above."),
    ]),
    ("RunService", "Per-frame events.", &[
        ("RunService.Heartbeat(dt: number)", "Event. Every frame, after physics."),
        ("RunService.Stepped(time: number, dt: number)", "Event. Every frame, before physics."),
        ("RunService.RenderStepped(dt: number)", "Event. Every frame, before drawing. Best for cameras."),
        ("RunService:IsStudio() -> boolean", "Whether the game is being tested in the editor."),
    ]),
    ("Input", "Keyboard and mouse. `UserInputService` is the same object.", &[
        ("Input.KeyDown(key) -> boolean", "Whether a key is held. Accepts \"W\" or Enum.KeyCode.W."),
        ("Input.KeyPressed(key) -> boolean", "Whether the key went down this frame."),
        ("Input.KeyReleased(key) -> boolean", "Whether the key went up this frame."),
        ("Input.MouseDown(button: number?) -> boolean", "Whether a mouse button is held. 1 left, 2 right, 3 middle."),
        ("Input.MousePressed(button: number?) -> boolean", "Whether the button went down this frame."),
        ("Input.MouseReleased(button: number?) -> boolean", "Whether the button went up this frame."),
        ("Input.MousePosition: Vector2", "Mouse position in UI pixels."),
        ("Input.MouseDelta: Vector2", "Mouse movement this frame."),
        ("Input.MouseWheel: number", "Wheel movement this frame."),
        ("Input.MoveVector: Vector2", "WASD and arrow keys as a direction. Y is forward."),
        ("Input.MouseBehavior: Enum.MouseBehavior", "Set to LockCenter to capture the mouse for first-person games."),
        ("Input.MouseIconEnabled: boolean", "Shows or hides the cursor."),
        ("Input.MouseTarget: BasePart?", "The part under the mouse."),
        ("Input.MouseHit: Vector3?", "The world position under the mouse."),
        ("Input.InputBegan(input, gameProcessed)", "Event. input has KeyCode, UserInputType and Position. gameProcessed is true when the UI used the click or the player is typing."),
        ("Input.InputEnded(input, gameProcessed)", "Event. A key or button was released."),
        ("Input.InputChanged(input, gameProcessed)", "Event. The mouse moved or the wheel turned (Position.Z holds the wheel)."),
        ("Input:IsKeyDown(Enum.KeyCode) -> boolean", "Roblox spelling of KeyDown."),
        ("Input:IsMouseButtonPressed(Enum.UserInputType) -> boolean", "Roblox spelling of MouseDown."),
        ("Input:GetMouseLocation() -> Vector2", "Roblox spelling of MousePosition."),
    ]),
    ("TweenService", "Smoothly animates properties.", &[
        ("TweenService:Create(object, goals, seconds, style?, direction?) -> Tween", "Short form. Example: `TweenService:Create(part, {Transparency = 1}, 0.5):Play()`."),
        ("TweenService:Create(object, TweenInfo, goals) -> Tween", "Roblox form."),
        ("TweenInfo.new(time, style?, direction?, repeatCount?, reverses?, delay?)", "Animation settings. repeatCount -1 repeats forever."),
        ("Tween:Play() / :Pause() / :Cancel()", "Controls the tween."),
        ("Tween.Completed(state: Enum.PlaybackState)", "Event. The tween finished or was cancelled."),
        ("Tween.PlaybackState", "Begin, Playing, Paused, Completed or Cancelled."),
    ]),
    ("SaveService", "Saves data on the player's computer, per game.", &[
        ("SaveService:Set(key: string, value: any)", "Stores a string, number, boolean or table."),
        ("SaveService:Get(key: string, default: any?) -> any", "Reads a stored value."),
        ("SaveService:Delete(key: string)", "Removes a stored value."),
    ]),
    ("SoundService", "Quick sound effects.", &[
        ("SoundService:Play(soundId: string, volume: number?, speed: number?)", "Plays a sound once without creating a Sound object."),
    ]),
    ("GameSettings", "The settings of the running game, for options menus. They start as the project settings and changes last until the game closes, so keep the player's choice with SaveService.", &[
        ("GameSettings.Volume: number", "Loudness of everything, 0 to 1."),
        ("GameSettings.MouseSpeed: number", "How far the mouse turns the camera. 1 is normal."),
        ("GameSettings.InvertY: boolean", "Moving the mouse up looks down."),
        ("GameSettings.Fullscreen: boolean", "Fullscreen or a window."),
        ("GameSettings.VSync: boolean", "Waits for the screen, which prevents tearing."),
        ("GameSettings.MaxFps: number", "Frame rate limit. 0 means none."),
        ("GameSettings.ShowFps: boolean", "Shows the frame rate in a corner."),
        ("GameSettings.Quality: string", "\"Low\", \"Medium\", \"High\" or \"Ultra\"."),
        ("GameSettings.RenderScale: number", "Resolution of the 3D picture, 0.25 to 2. 1 matches the window."),
        ("GameSettings.Shadows / AmbientOcclusion / Antialiasing: boolean", "Switches single effects off for slow computers."),
    ]),
    ("CollectionService", "Finds objects by tag.", &[
        ("CollectionService:GetTagged(tag: string) -> {Instance}", "Every tagged object in the active scene."),
        ("CollectionService:AddTag / RemoveTag / HasTag(object, tag)", "Same as the methods on Instance."),
    ]),
    ("Debris", "Cleans up temporary objects.", &[
        ("Debris:AddItem(object: Instance, seconds: number?)", "Destroys the object later. 10 seconds by default."),
    ]),
    ("HttpService", "JSON helpers. There is no network access.", &[
        ("HttpService:JSONEncode(value) -> string", "Table to JSON text."),
        ("HttpService:JSONDecode(text: string) -> any", "JSON text to table."),
        ("HttpService:GenerateGUID() -> string", "Random unique id."),
    ]),
];
pub const TYPES: &[Lib] = &[
    ("Vector3", "A 3D position, direction or size.", &[
        ("Vector3.new(x, y, z)", "Missing numbers are 0."),
        ("Vector3.zero, .one, .xAxis, .yAxis, .zAxis", "Constants."),
        (".X .Y .Z .Magnitude .Unit", "Fields. They are read only: build a new Vector3 to change one."),
        (":Dot(v) :Cross(v) :Lerp(v, t) :Angle(v) :Abs() :Min(v) :Max(v)", "Maths."),
        ("+ - * / == and unary -", "Work with Vector3, and with a number for * and /."),
    ]),
    ("Vector2", "A 2D position or size.", &[
        ("Vector2.new(x, y)", "Also Vector2.zero and Vector2.one."),
        (".X .Y .Magnitude .Unit :Dot(v) :Lerp(v, t)", "Same meaning as on Vector3."),
    ]),
    ("Color3", "A colour.", &[
        ("Color3.fromRGB(r, g, b)", "0 to 255."),
        ("Color3.new(r, g, b)", "0 to 1."),
        ("Color3.fromHSV(h, s, v)", "0 to 1."),
        ("Color3.fromHex(\"#FFAA00\")", "From text."),
        (".R .G .B :Lerp(c, t) :ToHex() :ToHSV()", "Fields and conversions."),
    ]),
    ("CFrame", "A position with a rotation.", &[
        ("CFrame.new(x, y, z) / CFrame.new(position, lookAt?)", "Creates one."),
        ("CFrame.lookAt(eye, target)", "Positioned at eye, facing target."),
        ("CFrame.Angles(rx, ry, rz)", "Rotation in radians."),
        ("CFrame.fromDegrees(rx, ry, rz)", "Rotation in degrees, same order as the Rotation property."),
        (".Position .LookVector .RightVector .UpVector .X .Y .Z .Rotation", "Fields."),
        (":Inverse() :Lerp(cf, t) :ToWorldSpace(cf) :ToObjectSpace(cf) :PointToWorldSpace(v) :PointToObjectSpace(v) :ToDegrees()", "Maths."),
        ("cf * cf, cf * v3, cf + v3, cf - v3", "Combine, transform a point, move."),
    ]),
    ("UDim2", "UI position or size: a share of the parent (scale) plus pixels (offset).", &[
        ("UDim2.new(xScale, xOffset, yScale, yOffset)", "Creates one."),
        ("UDim2.fromScale(x, y) / UDim2.fromOffset(x, y)", "Shortcuts."),
        (".X.Scale .X.Offset .Y.Scale .Y.Offset :Lerp(u, t)", "Fields."),
    ]),
    ("UDim", "One axis of a UDim2.", &[("UDim.new(scale, offset)", "Has .Scale and .Offset.")]),
    ("NumberRange", "A minimum and maximum.", &[("NumberRange.new(min, max?)", "Has .Min and .Max.")]),
    ("NumberSequence", "Number that changes over time.", &[
        ("NumberSequence.new(value) / new(from, to)", "Constant or simple ramp."),
        ("NumberSequence.new({{0, 1}, {0.5, 3}, {1, 0}})", "List of {time, value}."),
    ]),
    ("ColorSequence", "Colour that changes over time.", &[
        ("ColorSequence.new(color) / new(from, to)", "Constant or simple ramp."),
        ("ColorSequence.new({{0, c1}, {1, c2}})", "List of {time, colour}."),
    ]),
    ("RaycastParams", "Options for Raycast.", &[
        ("RaycastParams.new()", "Has FilterDescendantsInstances (array), FilterType (Exclude or Include) and HitTriggers (also hit CanCollide = false parts)."),
    ]),
    ("Random", "Random numbers with a seed.", &[
        ("Random.new(seed?)", ":NextNumber(min?, max?), :NextInteger(min, max), :NextUnitVector()."),
    ]),
];
pub const GLOBALS: &[(&str, &str)] = &[
    ("game", "Root of everything. `game:GetService(name)` works."),
    ("Scenes", "All scenes of the project, by name."),
    ("workspace / Workspace", "The active scene."),
    ("script", "The Script object this code lives in."),
    ("Storage", "Prefabs and modules."),
    ("Players", "Player service."),
    ("Lighting", "Lighting object of the active scene."),
    ("Instance.new(class, parent?)", "Creates an object."),
    ("Enum", "All enums, such as Enum.Material.Metal. Strings work too: part.Material = \"Metal\"."),
    ("require(module)", "Runs a ModuleScript once and returns its value."),
    ("print(...) / warn(...)", "Write to the Output panel."),
    ("typeof(value)", "Like type(), but knows Vector3, Instance and so on."),
    ("tick() / time()", "Unix time, and seconds since the game started."),
    ("wait / spawn / delay", "Old Roblox names for the task functions."),
    ("shared, _G", "Tables shared by all scripts. They survive scene changes."),
    ("math.clamp / round / sign / lerp / noise / map", "Additions to math."),
    ("table.find / clone / clear / create / freeze", "Additions to table."),
    ("string.split / trim / startsWith / endsWith", "Additions to string."),
];

#[cfg(test)]
mod tests {
    use super::*;
    use crate::schema::P;
    #[test]
    fn no_member_shadows_a_property() {
        for c in &schema().classes {
            for m in members_of(c) {
                assert!(!P::from_name(m.name).is_some_and(|p| c.slot(p).is_some()), "{}.{}", c.name, m.name);
            }
        }
        for m in MEMBERS {
            assert!(schema().get(m.class).is_some(), "{}", m.class);
        }
    }
}
