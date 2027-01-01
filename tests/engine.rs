//! Runs real Lua scripts in the real engine, without a window.
use threelua::dom::Id;
use threelua::engine::{Engine, Level, Options};
use threelua::input::InputEvent;
use threelua::project::{Files, Project};
use threelua::schema::P;
use threelua::types::*;
use glam::{Vec2, Vec3};

struct Game {
    p: Project,
    scene: Id,
}
impl Game {
    fn new() -> Game {
        let mut p = Project::empty(Files::Dir(std::env::temp_dir()));
        let scene = p.dom.add("Scene", "Scene1", p.dom.scenes);
        Game { p, scene }
    }
    fn part(&mut self, name: &str, pos: [f32; 3], size: [f32; 3], anchored: bool) -> Id {
        let i = self.p.dom.add("Part", name, self.scene);
        self.p.dom.set(i, P::Position, Value::Vec3(pos.into())).unwrap();
        self.p.dom.set(i, P::Size, Value::Vec3(size.into())).unwrap();
        self.p.dom.set(i, P::Anchored, Value::Bool(anchored)).unwrap();
        i
    }
    fn script(&mut self, parent: Id, src: &str) -> Id {
        let s = self.p.dom.add("Script", "Script", parent);
        self.p.dom.set(s, P::Source, Value::str(src)).unwrap();
        s
    }
    fn start(&self) -> Run {
        Run { e: Engine::new(&self.p, Options::default()).unwrap(), log: vec![] }
    }
}
struct Run {
    e: Engine,
    log: Vec<(Level, String, Option<(String, u32)>)>,
}
impl Run {
    fn frames(&mut self, n: usize) -> &mut Self {
        for _ in 0..n {
            self.e.step(1.0 / 60.0);
        }
        self.log.extend(self.e.take_log().into_iter().map(|l| (l.level, l.text, l.script)));
        self
    }
    fn out(&self) -> Vec<&str> {
        self.log.iter().map(|l| l.1.as_str()).collect()
    }
    fn no_errors(&self) {
        let bad: Vec<_> = self.log.iter().filter(|l| l.0 != Level::Info).collect();
        assert!(bad.is_empty(), "{bad:#?}");
    }
    fn input(&mut self, e: InputEvent) {
        self.e.push_input(e);
    }
}
/// Runs one script in an otherwise empty scene and returns what it printed.
fn lua(src: &str) -> Vec<String> {
    let mut g = Game::new();
    let s = g.scene;
    g.script(s, src);
    let mut r = g.start();
    r.frames(30);
    r.no_errors();
    r.out().into_iter().map(String::from).collect()
}
fn lua_err(src: &str) -> String {
    let mut g = Game::new();
    g.part("Brick", [0.0; 3], [1.0; 3], true);
    let s = g.scene;
    g.script(s, src);
    let mut r = g.start();
    r.frames(5);
    r.log.iter().find(|l| l.0 == Level::Error).map(|l| l.1.clone()).unwrap_or_else(|| panic!("no error: {:?}", r.out()))
}

#[test]
fn scene_paths_from_the_spec() {
    let mut g = Game::new();
    let scene = g.scene;
    g.part("Object1", [0.0; 3], [1.0; 3], true);
    let lamp = g.part("Lamp", [0.0; 3], [1.0; 3], true);
    g.p.dom.add("PointLight", "Light", lamp);
    let menu = g.p.dom.add("Scene", "Menu", g.p.dom.scenes);
    g.p.dom.add("TextLabel", "Title", menu);
    g.script(lamp, "print(script.Parent.Name, script:GetFullName())");
    g.script(scene, r#"
        Scenes.Scene1.Object1.Transparency = 1
        Scenes.Scene1.Lamp.Light.Brightness = 3
        Scenes.Menu.Title.Text = "ThreeLua"
        print(Scenes.Scene1.Object1.Transparency, Scenes.Scene1.Lamp.Light.Brightness, Scenes.Menu.Title.Text)
        print(Scenes.Scene1 == workspace, game.Scenes == Scenes, Lighting.Parent == workspace)
    "#);
    let mut r = g.start();
    r.frames(2).no_errors();
    assert_eq!(r.out(), ["Lamp Scenes.Scene1.Lamp.Script", "1 3 ThreeLua", "true true true"]);
}

#[test]
fn instances_and_values() {
    let o = lua(r##"
        local p = Instance.new("Part")
        p.Name = "Box"
        p.Color3 = Color3.fromRGB(255, 0, 0)
        p.Material = "Metal"
        p.Position = Vector3.new(1, 2, 3)
        p.Parent = workspace
        print(p.Material, p.Material == Enum.Material.Metal, p.Color:ToHex())
        print(p.Position, p.Position.X + 1, p.Position * 2 - Vector3.one, 2 * p.Position)
        local c = p:Clone()
        print(c.Parent, c.Name, c == p, workspace.Box == p)
        c.Parent = p
        print(#p:GetChildren(), p:FindFirstChild("Box") == c, c:IsA("BasePart"), c:IsDescendantOf(workspace))
        local seen = { [p] = "found" }
        print(seen[workspace.Box])
        p:Destroy()
        print(workspace:FindFirstChild("Box"), p.Parent)
        print(typeof(Vector3.new()), typeof(Instance.new("Part")), typeof(Enum.KeyCode.W), typeof(1))
        local cf = CFrame.new(0, 5, 0) * CFrame.fromDegrees(0, 90, 0)
        print(cf * Vector3.new(0, 0, -1), cf.LookVector)
        print(UDim2.fromScale(0.5, 1) + UDim2.new(0, 10, 0, -5))
        p = Instance.new("Part", workspace)
        p.Rotation = Vector3.new(0, 45, 0)
        p:SetAttribute("Coins", 5)
        print(p:GetAttribute("Coins"), p.CFrame:ToDegrees(), p.Roughness, 10 / 2)
    "##);
    assert_eq!(o, [
        "Enum.Material.Metal true #FF0000",
        "1, 2, 3 2 1, 3, 5 2, 4, 6",
        "nil Box false true",
        "1 true true true",
        "found",
        "nil nil",
        "Vector3 Instance EnumItem number",
        "-1, 5, 0 -1, 0, 0",
        "{0.5, 10}, {1, -5}",
        "5 0, 45, 0 nil 5",
    ]);
}

#[test]
fn errors_name_the_script_line_and_suggest() {
    let e = lua_err("local b = workspace.Brick\n\nb.Transparancy = 1");
    assert_eq!(e, "Scenes.Scene1.Script:3: Transparancy is not a valid member of Part \"Scenes.Scene1.Brick\" (did you mean Transparency?)");
    assert!(lua_err("\nlocal x = nil\nx.y = 1").starts_with("Scenes.Scene1.Script:3: attempt to index a nil value"));
    assert!(lua_err("workspace.Brick.Position.X = 5").contains("Create a new Vector3"));
    assert!(lua_err("workspace.Brick.Size = 5").contains("Part.Size expects Vector3, got number"));
    assert!(lua_err("workspace.Brick.Material = 'Mettal'").contains("got \"Mettal\""));
    assert!(lua_err("x = = 1").starts_with("Scenes.Scene1.Script:1:"));
    assert!(lua_err("Instance.new('Prat')").contains("did you mean Part?"));
    assert!(lua_err("error('boom')").ends_with(":1: boom"));
    assert!(lua_err("task.wait('x')").contains("task.wait expects a number"));
    assert!(lua_err("workspace:Destroy()").contains("cannot be destroyed"));
}

#[test]
fn runaway_loops_are_stopped() {
    let mut g = Game::new();
    let s = g.scene;
    g.script(s, "task.wait() while true do end");
    g.script(s, "while true do task.wait(0.01) n = (n or 0) + 1 _G.n = n end");
    let mut r = g.start();
    r.frames(30);
    assert!(r.out()[0].contains("without waiting"), "{:?}", r.out());
    assert_eq!(r.log.len(), 1, "the other script keeps running");
}

#[test]
fn task_scheduler() {
    let o = lua(r#"
        local t0 = time()
        task.delay(0.2, function(x) print("late", x) end, 7)
        task.defer(print, "deferred")
        task.spawn(function() print("now") task.wait(0.05) print("soon") end)
        local dead = task.delay(0.1, print, "never")
        task.cancel(dead)
        print("main")
        local dt = task.wait(0.1)
        print(dt >= 0.1 and dt < 0.13)
        local co = coroutine.wrap(function() task.wait(0.05) print("wrapped") end)
        co()
    "#);
    assert_eq!(o, ["now", "main", "deferred", "soon", "true", "wrapped", "late 7"]);
}

#[test]
fn signals() {
    let o = lua(r#"
        local p = Instance.new("Part", workspace)
        p.Changed:Connect(function(prop) print("changed", prop) end)
        p:GetPropertyChangedSignal("Size"):Connect(function() print("size", p.Size) end)
        p:GetAttributeChangedSignal("A"):Once(function() print("attr") end)
        workspace.ChildAdded:Connect(function(c) print("added", c.Name) end)
        p.Size = Vector3.one
        p.Size = Vector3.one
        p:SetAttribute("A", 1)
        task.wait()
        p:SetAttribute("A", 2)
        local f = Instance.new("Folder", workspace)
        local e = Instance.new("BindableEvent")
        local c = e.Event:Connect(function(a, b) print("event", a, b) end)
        e:Fire(1, "two")
        c:Disconnect()
        e:Fire(3)
        task.spawn(function() print("waited", e.Event:Wait()) end)
        e:Fire("x")
        p.Destroying:Connect(function() print("bye", p.Name) end)
        p:Destroy()
        local v = Instance.new("NumberValue", workspace)
        v.Changed:Connect(function(n) print("value", n) end)
        v.Value = 4
    "#);
    assert_eq!(o, ["added Part", "changed Size", "size 1, 1, 1", "attr", "event 1 two", "waited x", "bye Part", "added Folder", "added NumberValue", "value 4"]);
}

#[test]
fn physics_touched_and_raycast() {
    let mut g = Game::new();
    let s = g.scene;
    g.part("Floor", [0.0, -0.5, 0.0], [50.0, 1.0, 50.0], true);
    let b = g.part("Ball", [0.0, 6.0, 0.0], [2.0, 2.0, 2.0], false);
    g.p.dom.set(b, P::Shape, Value::str("Ball")).unwrap();
    let t = g.part("Trigger", [0.0, 3.0, 0.0], [4.0, 1.0, 4.0], true);
    g.p.dom.set(t, P::CanCollide, Value::Bool(false)).unwrap();
    g.script(b, "script.Parent.Touched:Connect(function(o) print(script.Parent.Name, 'hit', o.Name) end)");
    g.script(s, r#"
        local r = workspace:Raycast(Vector3.new(10, 5, 0), Vector3.new(0, -20, 0))
        print(r.Instance.Name, r.Position, r.Normal, r.Distance, r.Material.Name)
        local params = RaycastParams.new()
        params.FilterDescendantsInstances = { workspace.Floor }
        print(workspace:Raycast(Vector3.new(10, 5, 0), Vector3.new(0, -20, 0), params))
        print(#workspace:GetPartsInBox(CFrame.new(0, 0, 0), Vector3.new(4, 8, 4)))
    "#);
    let mut r = g.start();
    r.frames(120).no_errors();
    assert_eq!(r.out(), ["Floor 10, 0, 0 0, 1, 0 5 Plastic", "nil", "2", "Ball hit Trigger", "Ball hit Floor"]);
    let w = r.e.world.borrow();
    let ball = w.dom.find(w.active.unwrap(), "Ball").unwrap();
    let y = w.dom.get(ball).unwrap().vec3(P::Position).y;
    assert!((y - 1.0).abs() < 0.1, "ball rests on the floor, y = {y}");
}

#[test]
fn constraints_hold() {
    let mut g = Game::new();
    let a = g.part("A", [0.0, 20.0, 0.0], [1.0, 1.0, 1.0], true);
    let b = g.part("B", [3.0, 20.0, 0.0], [1.0, 1.0, 1.0], false);
    let c = g.part("C", [0.0, 15.0, 10.0], [1.0, 1.0, 1.0], false);
    let top = g.part("Top", [0.0, 20.0, 10.0], [1.0, 1.0, 1.0], true);
    let w = g.p.dom.add("WeldConstraint", "W", a);
    g.p.dom.set(w, P::Part0, Value::Ref(Some(a))).unwrap();
    g.p.dom.set(w, P::Part1, Value::Ref(Some(b))).unwrap();
    let rope = g.p.dom.add("RopeConstraint", "R", top);
    g.p.dom.set(rope, P::Part1, Value::Ref(Some(c))).unwrap();
    g.p.dom.set(rope, P::Length, Value::Num(8.0)).unwrap();
    let mut r = g.start();
    r.frames(180).no_errors();
    let w = r.e.world.borrow();
    let pos = |n: &str| w.dom.get(w.dom.find(w.active.unwrap(), n).unwrap()).unwrap().vec3(P::Position);
    assert!((pos("B") - Vec3::new(3.0, 20.0, 0.0)).length() < 0.3, "weld: {}", pos("B"));
    assert!((pos("C").y - 12.0).abs() < 0.4, "rope: {}", pos("C"));
}

#[test]
fn tweens() {
    let o = lua(r#"
        local p = Instance.new("Part", workspace)
        p.Anchored = true
        local t = TweenService:Create(p, {Transparency = 1, Position = Vector3.new(0, 10, 0)}, 0.2, "Linear")
        t.Completed:Connect(function(s) print("done", s.Name, p.Transparency, p.Position) end)
        t:Play()
        task.wait(0.1)
        print(p.Transparency > 0.3 and p.Transparency < 0.7)
        t.Completed:Wait()
        local i = TweenInfo.new(0.05, Enum.EasingStyle.Sine, Enum.EasingDirection.InOut, 0, true)
        local u = TweenService:Create(p, i, {Size = Vector3.new(9, 9, 9)})
        local before = p.Size
        u:Play()
        u.Completed:Wait()
        print(p.Size == before)
        print(pcall(function() TweenService:Create(p, {Nope = 1}, 1) end))
    "#);
    assert_eq!(o[0], "true");
    assert_eq!(o[1], "done Completed 1 0, 10, 0");
    assert_eq!(o[2], "true");
    assert!(o[3].contains("Nope is not a valid member of Part"));
}

#[test]
fn modules_json_saves_and_helpers() {
    let mut g = Game::new();
    let m = g.p.dom.add("ModuleScript", "Lib", g.p.dom.storage);
    g.p.dom.set(m, P::Source, Value::str("print('loaded') local M = {n = 0} function M.add(x) M.n += x return M.n end return M")).unwrap();
    let s = g.scene;
    g.script(s, r#"
        local lib = require(Storage.Lib)
        lib.add(2)
        print(require(Storage.Lib).add(3))
        print(HttpService:JSONEncode({a = {1, 2.5, "x"}}))
        print(HttpService:JSONDecode('{"k":[true,null,3]}').k[3])
        SaveService:Set("best", {score = 12})
        print(SaveService:Get("best").score, SaveService:Get("none", 7))
        print(math.clamp(5, 0, 3), math.round(2.5), table.find({"a", "b"}, "b"), ("a,b"):split(",")[2])
        local r1, r2 = Random.new(5), Random.new(5)
        print(r1:NextInteger(1, 100) == r2:NextInteger(1, 100), math.abs(math.noise(0.5, 1.2)) <= 1)
        local total = 0
        for i = 1, 5 do
            if i == 3 then continue end
            total += i
        end
        print(`total {total}`)
        print(io, os.execute, package, load("return 1 + 1")())
        for _, c in ipairs(Enum.PartType:GetEnumItems()) do total += c.Value end
        game:GetService("CollectionService"):AddTag(workspace, "t")
        Debris:AddItem(Instance.new("Part", workspace), 0.1)
        task.wait(0.2)
        print(workspace:FindFirstChild("Part"))
    "#);
    let mut r = g.start();
    r.frames(20).no_errors();
    assert_eq!(r.out(), [
        "loaded", "5", "{\"a\":[1,2.5,\"x\"]}", "3", "12 7", "3 3 2 b", "true true", "total 12", "nil nil nil 2", "nil",
    ]);
}

#[test]
fn scene_switching_resets_and_stops_scripts() {
    let mut g = Game::new();
    let s = g.scene;
    let p = g.part("Box", [0.0, 5.0, 0.0], [1.0; 3], true);
    let _ = p;
    g.script(s, r#"
        shared.visits = (shared.visits or 0) + 1
        print("scene1", shared.visits, workspace.Box.Transparency)
        workspace.Box.Transparency = 0.5
        RunService.Heartbeat:Connect(function() shared.beats = (shared.beats or 0) + 1 end)
        task.delay(0.05, function() Scenes:Load("Menu") end)
        task.delay(1, print, "must not print")
    "#);
    let menu = g.p.dom.add("Scene", "Menu", g.p.dom.scenes);
    g.script(menu, r#"
        local b = shared.beats
        task.wait(0.1)
        print("menu", b == shared.beats, Scenes.ActiveScene.Name, Scenes.Scene1.Box.Transparency)
        if shared.visits < 2 then Scenes:Load("Scene1") end
    "#);
    let gl = g.p.dom.global;
    g.script(gl, "Scenes.SceneLoaded:Connect(function(s) print('loaded', s.Name) end)");
    let mut r = g.start();
    r.frames(120).no_errors();
    assert_eq!(r.out(), [
        "scene1 1 0", "loaded Scene1", "loaded Menu", "menu true Menu 0", "scene1 2 0", "loaded Scene1", "loaded Menu",
        "menu true Menu 0",
    ]);
}

#[test]
fn scripts_follow_their_object() {
    let mut g = Game::new();
    let prefab = g.p.dom.add("Part", "Coin", g.p.dom.storage);
    g.script(prefab, "print('hi from', script.Parent:GetFullName()) while true do task.wait() shared.n = (shared.n or 0) + 1 end");
    let s = g.scene;
    g.script(s, r#"
        local c = Storage.Coin:Clone()
        c.Parent = workspace
        task.wait(0.1)
        c:Destroy()
        task.wait()
        local n = shared.n
        task.wait(0.1)
        print(n > 2, n == shared.n)
        local d = Storage.Coin:Clone()
        d.Script.Enabled = false
        d.Parent = workspace
        task.wait(0.05)
        print("disabled", n == shared.n)
        d.Script.Enabled = true
    "#);
    let mut r = g.start();
    r.frames(40).no_errors();
    assert_eq!(r.out(), ["hi from Scenes.Scene1.Coin", "true true", "disabled true", "hi from Scenes.Scene1.Coin"]);
}

#[test]
fn character_walks_jumps_dies_and_respawns() {
    let mut g = Game::new();
    g.part("Floor", [0.0, -0.5, 0.0], [200.0, 1.0, 200.0], true);
    let sp = g.p.dom.add("SpawnLocation", "Spawn", g.scene);
    g.p.dom.set(sp, P::Position, Value::Vec3(Vec3::new(0.0, 0.25, 0.0))).unwrap();
    let players = g.p.dom.players;
    g.p.dom.set(players, P::RespawnTime, Value::Num(0.5)).unwrap();
    let s = g.scene;
    g.script(s, r#"
        Players.PlayerAdded:Connect(function(p)
            print("player", p == Players.LocalPlayer)
            p.CharacterAdded:Connect(function(c)
                print("spawned", c.HumanoidRootPart.Name, c.Humanoid.Health)
                c.Humanoid.Died:Connect(function() print("died") end)
            end)
        end)
    "#);
    let mut r = g.start();
    r.frames(60).no_errors();
    let pos = |r: &Run| {
        let w = r.e.world.borrow();
        let c = w.local_character().unwrap();
        w.dom.get(w.dom.find(c, "HumanoidRootPart").unwrap()).unwrap().vec3(P::Position)
    };
    let a = pos(&r);
    assert!((a.y - 3.0).abs() < 0.3, "standing on the spawn pad: {a}");
    r.input(InputEvent::Key("W", true));
    r.frames(60);
    let b = pos(&r);
    let d = (b - a).length();
    assert!(b.z < a.z - 10.0 && d < 18.0, "walked {d} studs in a second: {a} -> {b}");
    r.input(InputEvent::Key("W", false));
    r.input(InputEvent::Key("Space", true));
    r.frames(12);
    assert!(pos(&r).y > b.y + 3.0, "jumped: {}", pos(&r));
    r.input(InputEvent::Key("Space", false));
    r.frames(60);
    r.e.lua.eval("Players.LocalPlayer.Character.Humanoid:TakeDamage(500)");
    r.frames(60);
    r.no_errors();
    assert_eq!(r.out(), ["player true", "spawned HumanoidRootPart 100", "died", "spawned HumanoidRootPart 100"]);
    assert!((pos(&r) - a).length() < 1.0, "back at the spawn");
}

#[test]
fn ui_clicks_and_typing() {
    let mut g = Game::new();
    let gui = g.p.dom.add("ScreenGui", "Gui", g.scene);
    let b = g.p.dom.add("TextButton", "Play", gui);
    g.p.dom.set(b, P::Position, Value::UDim2(UDim2::new(0.5, 0.0, 0.5, 0.0))).unwrap();
    g.p.dom.set(b, P::AnchorPoint, Value::Vec2(Vec2::splat(0.5))).unwrap();
    g.script(b, r#"
        script.Parent.Activated:Connect(function() print("clicked") end)
        script.Parent.MouseEnter:Connect(function() print("enter") end)
        Input.InputBegan:Connect(function(i, used) print(i.UserInputType.Name, i.KeyCode.Name, used) end)
        print(script.Parent.AbsolutePosition, script.Parent.AbsoluteSize)
    "#);
    let t = g.p.dom.add("TextBox", "Box", gui);
    g.script(t, "script.Parent.FocusLost:Connect(function(enter) print(script.Parent.Text, enter) end)");
    let mut r = g.start();
    r.frames(1);
    r.input(InputEvent::Move(Vec2::new(960.0, 540.0)));
    r.input(InputEvent::Mouse(1, true));
    r.input(InputEvent::Mouse(1, false));
    r.input(InputEvent::Move(Vec2::new(20.0, 20.0)));
    r.input(InputEvent::Mouse(1, true));
    r.input(InputEvent::Mouse(1, false));
    r.input(InputEvent::Text("hé!".into()));
    r.input(InputEvent::Key("Backspace", true));
    r.input(InputEvent::Key("Return", true));
    r.input(InputEvent::Key("E", true));
    r.frames(1);
    r.no_errors();
    assert_eq!(r.out(), [
        "860, 515 200, 50", "MouseButton1 Unknown true", "clicked", "MouseButton1 Unknown true",
        "Keyboard Backspace true", "hé true", "Keyboard Return true", "Keyboard E false",
    ]);
}

#[test]
fn click_detectors_and_prompts() {
    let mut g = Game::new();
    g.part("Floor", [0.0, -0.5, 0.0], [200.0, 1.0, 200.0], true);
    let sp = g.p.dom.add("SpawnLocation", "Spawn", g.scene);
    g.p.dom.set(sp, P::Position, Value::Vec3(Vec3::new(0.0, 0.25, 0.0))).unwrap();
    let door = g.part("Door", [0.0, 3.0, -5.0], [6.0, 6.0, 1.0], true);
    g.p.dom.add("ClickDetector", "Click", door);
    let pr = g.p.dom.add("ProximityPrompt", "Prompt", door);
    g.p.dom.set(pr, P::HoldDuration, Value::Num(0.2)).unwrap();
    g.script(door, r#"
        script.Parent.Click.MouseClick:Connect(function(p) print("click", p.Name) end)
        script.Parent.Prompt.Triggered:Connect(function(p) print("prompt") end)
    "#);
    let mut r = g.start();
    r.frames(60);
    // Aim at the top of the door, above the character's head.
    let at = {
        let w = r.e.world.borrow();
        let v = w.view().unwrap();
        let c = v.view_proj.project_point3(Vec3::new(2.5, 5.5, -4.5));
        Vec2::new(c.x * 0.5 + 0.5, 0.5 - c.y * 0.5) * w.canvas()
    };
    r.input(InputEvent::Move(at));
    r.input(InputEvent::Mouse(1, true));
    r.input(InputEvent::Mouse(1, false));
    r.input(InputEvent::Key("E", true));
    r.frames(30);
    r.no_errors();
    assert_eq!(r.out(), ["click LocalPlayer", "prompt"]);
}

#[test]
fn syntax_check_reports_lines() {
    assert_eq!(threelua::lua::check_syntax("local a = 1\na += 2\nprint(a)"), None);
    assert_eq!(threelua::lua::check_syntax("local a = 1\n\nif a then").unwrap().0, 3);
}

/// A few hundred falling parts plus scripts must stay far from the frame budget.
#[test]
fn many_parts_step_quickly() {
    let mut g = Game::new();
    g.part("Floor", [0.0, -0.5, 0.0], [200.0, 1.0, 200.0], true);
    for i in 0..400 {
        let (x, y, z) = (i % 10, i / 100, i / 10 % 10);
        g.part("P", [x as f32 * 3.0, 3.0 + y as f32 * 3.0, z as f32 * 3.0], [2.0; 3], false);
    }
    for i in 0..3000 {
        g.part("Static", [i as f32 % 60.0 * 3.0, -20.0, (i / 60) as f32 * 3.0], [2.0; 3], true);
    }
    let mut r = g.start();
    r.frames(10);
    let t = std::time::Instant::now();
    r.frames(60).no_errors();
    let ms = t.elapsed().as_secs_f32() * 1000.0 / 60.0;
    println!("400 dynamic + 3000 static parts: {ms:.2} ms per step");
    assert!(ms < 60.0, "{ms} ms per step");
}

/// Scripts of a downloaded game must not reach files, programs or native code.
#[test]
fn scripts_are_sandboxed() {
    let out = lua(
        r#"
        print(io, loadfile, dofile, package, debug and debug.getregistry, os and os.execute, os and os.remove, os and os.getenv)
        print(10 / 2, 10 // 2)
        print(pcall(load or error, "\27Lua"))
        "#,
    );
    assert_eq!(out[0], "nil nil nil nil nil nil nil nil");
    assert_eq!(out[1], "5 5");
    assert!(!out[2].starts_with("true function"), "{}", out[2]);
}

/// Every example in the guides compiles.
#[test]
fn examples_in_the_docs_compile() {
    let docs = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("docs");
    let mut files: Vec<_> = std::fs::read_dir(docs).unwrap().map(|f| f.unwrap().path()).collect();
    files.push(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("README.md"));
    let mut n = 0;
    for f in files.iter().filter(|f| f.extension().is_some_and(|e| e == "md")) {
        let text = std::fs::read_to_string(f).unwrap();
        for block in text.split("```lua\n").skip(1) {
            let code = block.split("```").next().unwrap();
            // Lines that only show an expression are not statements.
            let code: Vec<_> = code.lines().map(|l| if l.contains(" -- ") && !l.contains(['=', '(']) { "" } else { l }).collect();
            let code: Vec<_> = code.iter().map(|l| if l.starts_with("workspace:") { format!("local _ = {l}") } else { l.to_string() }).collect();
            assert_eq!(threelua::lua::check_syntax(&code.join("\n")), None, "{}:\n{}", f.display(), code.join("\n"));
            n += 1;
        }
    }
    assert!(n > 15, "only {n} examples found");
}

// ---- walking ----

/// A floor with a spawn pad, plus whatever the script adds.
fn walker(script: &str) -> Run {
    let mut g = Game::new();
    g.part("Floor", [0.0, -0.5, 0.0], [300.0, 1.0, 300.0], true);
    let sp = g.p.dom.add("SpawnLocation", "Spawn", g.scene);
    g.p.dom.set(sp, P::Position, Value::Vec3(Vec3::new(0.0, -0.2, 0.0))).unwrap();
    let s = g.scene;
    g.script(
        s,
        &format!(
            r#"
            function block(pos, size, rot)
                local p = Instance.new("Part")
                p.Anchored, p.Position, p.Size, p.Rotation = true, pos, size, rot or Vector3.zero
                p.Parent = workspace
                return p
            end
            {script}
            local c = Players.LocalPlayer.Character or Players.LocalPlayer.CharacterAdded:Wait()
            c.Humanoid.StateChanged:Connect(function(a, b) print(b.Name) end)
            "#
        ),
    );
    let mut r = g.start();
    r.frames(60).no_errors();
    r.log.clear();
    r
}
fn root(r: &Run) -> Vec3 {
    let w = r.e.world.borrow();
    let c = w.local_character().unwrap();
    w.dom.get(w.dom.find(c, "HumanoidRootPart").unwrap()).unwrap().vec3(P::Position)
}
/// Walks forward and returns how often the character left the ground.
fn walk(r: &mut Run, frames: usize) -> usize {
    r.log.clear();
    r.input(InputEvent::Key("W", true));
    r.frames(frames);
    r.input(InputEvent::Key("W", false));
    r.frames(1).no_errors();
    r.out().iter().filter(|s| matches!(**s, "Jumping" | "Falling")).count()
}

#[test]
fn climbs_stairs_without_hopping() {
    let mut r = walker("for i = 1, 8 do block(Vector3.new(0, i * 0.5, -6 - i * 2 - 20), Vector3.new(8, i, 42)) end");
    // Steps of one stud, two studs deep, starting at z = -7.
    let air = walk(&mut r, 120);
    let p = root(&r);
    assert!(p.y > 9.5, "reached the top of the stairs: {p}");
    assert_eq!(air, 0, "stayed on the ground the whole way: {:?}", r.out());
}
#[test]
fn walks_down_slopes_and_steps_without_flying() {
    let mut r = walker("block(Vector3.new(0, 0, -20), Vector3.new(10, 1, 24), Vector3.new(30, 0, 0))");
    // Up the far side is not needed: start at the top.
    r.e.lua.eval("Players.LocalPlayer.Character:PivotTo(CFrame.new(0, 10, -27))");
    r.frames(60);
    let top = root(&r);
    assert!(top.y > 5.0, "stands on the slope: {top}");
    r.frames(60);
    assert!((root(&r) - top).length() < 0.15, "does not slide while standing: {top} to {}", root(&r));
    r.log.clear();
    r.input(InputEvent::Key("S", true));
    r.frames(70);
    assert!(root(&r).z > -12.0, "walked down: {}", root(&r));
    assert!(!r.out().contains(&"Falling"), "stayed on the slope: {:?}", r.out());
}
#[test]
fn slopes_are_walked_up_smoothly() {
    let mut r = walker("block(Vector3.new(0, 0, -20), Vector3.new(10, 1, 24), Vector3.new(-30, 0, 0)) block(Vector3.new(0, 0, -20), Vector3.new(10, 1, 24), Vector3.new(30, 0, 0)).Parent = nil");
    let air = walk(&mut r, 80);
    assert!(air <= 1, "{:?} at {}", r.out(), root(&r));
}
#[test]
fn a_quick_tap_of_space_jumps() {
    let mut r = walker("");
    let y = root(&r).y;
    r.input(InputEvent::Key("Space", true));
    r.input(InputEvent::Key("Space", false));
    r.frames(10);
    assert!(root(&r).y > y + 3.0, "jumped from {y} to {}", root(&r).y);
    // Pressing just before landing counts too.
    let mut landed = false;
    for _ in 0..60 {
        r.frames(1);
        let w = root(&r).y - y;
        if !landed && w < 2.5 && r.e.world.borrow().chars.values().any(|c| c.state == "Falling") {
            landed = true;
            r.input(InputEvent::Key("Space", true));
            r.input(InputEvent::Key("Space", false));
            r.frames(14);
            break;
        }
    }
    assert!(landed && root(&r).y > y + 2.0, "jumped again: {}", root(&r).y);
}
#[test]
fn walls_do_not_hold_or_lift() {
    let mut r = walker("block(Vector3.new(0, 10, -8), Vector3.new(20, 20, 2))");
    let y = root(&r).y;
    walk(&mut r, 60);
    assert!((root(&r).y - y).abs() < 0.1, "walking into a wall stays down: {}", root(&r));
    r.input(InputEvent::Key("W", true));
    r.input(InputEvent::Key("Space", true));
    r.frames(2);
    r.input(InputEvent::Key("Space", false));
    r.frames(60);
    assert!((root(&r).y - y).abs() < 0.2, "a jump against a wall comes back down: {}", root(&r));
}

// ---------------------------------------------------------------- animation

fn animate(g: &mut Game, parent: Id, name: &str, tracks: &str, more: &[(P, Value)]) -> Id {
    let a = g.p.dom.add("Animation", name, parent);
    g.p.dom.set(a, P::Tracks, Value::str(tracks)).unwrap();
    for (p, v) in more {
        g.p.dom.set(a, *p, v.clone()).unwrap();
    }
    a
}
fn slide(from: [f32; 3], to: [f32; 3], origin: [f32; 3]) -> String {
    format!(
        r#"{{"origin":[{},{},{},0,0,0,1],"tracks":[{{"target":"","property":"Position","type":"Vector3","keys":[{{"time":0,"value":{from:?},"style":"Linear"}},{{"time":1,"value":{to:?}}}]}}]}}"#,
        origin[0], origin[1], origin[2]
    )
}
fn pos(r: &Run, id: Id) -> Vec3 {
    r.e.world.borrow().dom.get(id).unwrap().vec3(P::Position)
}
fn close(a: Vec3, b: Vec3) -> bool {
    a.distance(b) < 0.06
}
#[test]
fn a_door_opens_closes_and_opens_again() {
    let mut g = Game::new();
    let door = g.part("Door", [5.0, 3.0, 0.0], [4.0, 6.0, 1.0], true);
    let (shut, open) = ([5.0, 3.0, 0.0], [5.0, 9.0, 0.0]);
    for (n, a, b) in [("Open", shut, open), ("Close", open, shut)] {
        animate(&mut g, door, n, &slide(a, b, shut), &[(P::Length, Value::Num(1.0))]);
    }
    g.script(
        door,
        "local d = script.Parent
        d.Open.Ended:Connect(function() print('open') end)
        d.Close.Ended:Connect(function() print('shut') end)
        for i = 1, 2 do
            d.Open:Play() assert(d.Open.IsPlaying)
            d.Open.Ended:Wait()
            d.Close:Play()
            d.Close.Ended:Wait()
        end
        d.Position += Vector3.new(0, 0, 20)
        d.Open:Play()",
    );
    let mut r = g.start();
    r.frames(32);
    assert!((pos(&r, door).y - 6.0).abs() < 0.3, "halfway: {}", pos(&r, door));
    r.frames(36);
    assert!(pos(&r, door).y < 9.0, "on its way down again");
    r.frames(300);
    assert_eq!(r.out(), ["open", "shut", "open", "shut", "open"]);
    assert!(close(pos(&r, door), Vec3::new(5.0, 9.0, 20.0)), "opens from where a script put it: {}", pos(&r, door));
}
#[test]
fn a_spinning_part_still_travels_straight() {
    let mut g = Game::new();
    let p = g.part("P", [0.0, 5.0, 0.0], [1.0, 1.0, 1.0], true);
    animate(&mut g, p, "A", &slide([0.0, 5.0, 0.0], [10.0, 5.0, 0.0], [0.0, 5.0, 0.0]), &[(P::Length, Value::Num(1.0)), (P::Playing, Value::Bool(true))]);
    g.script(p, "while true do task.wait() script.Parent.Rotation += Vector3.new(0, 7, 0) end");
    let mut r = g.start();
    for _ in 0..70 {
        r.frames(1);
        let at = pos(&r, p);
        assert!(at.z.abs() < 1e-3 && at.y == 5.0, "{at}");
    }
    assert!(close(pos(&r, p), Vec3::new(10.0, 5.0, 0.0)));
}
#[test]
fn copies_play_from_their_own_place() {
    let mut g = Game::new();
    let m = g.p.dom.add("Model", "Lift", g.scene);
    let base = g.part("Base", [0.0, 1.0, 0.0], [4.0, 1.0, 4.0], true);
    let top = g.part("Top", [0.0, 2.0, 3.0], [4.0, 1.0, 4.0], true);
    for p in [base, top] {
        g.p.dom.set_parent(p, Some(m)).unwrap();
    }
    g.p.dom.set(m, P::PrimaryPart, Value::Ref(Some(base))).unwrap();
    let t = slide([0.0, 2.0, 3.0], [0.0, 6.0, 3.0], [0.0, 1.0, 0.0]).replace(r#""target":"""#, r#""target":"Top""#);
    animate(&mut g, m, "Up", &t, &[(P::Length, Value::Num(1.0)), (P::Playing, Value::Bool(true))]);
    let s = g.scene;
    g.script(
        s,
        "local c = workspace.Lift:Clone()
        c.Name = 'Copy'
        c.Parent = workspace
        c:PivotTo(CFrame.new(50, 1, 0) * CFrame.Angles(0, math.rad(90), 0))",
    );
    let mut r = g.start();
    r.frames(80);
    assert!(close(pos(&r, top), Vec3::new(0.0, 6.0, 3.0)), "{}", pos(&r, top));
    let c = {
        let w = r.e.world.borrow();
        let m = w.dom.find(w.active.unwrap(), "Copy").unwrap();
        w.dom.find(m, "Top").unwrap()
    };
    assert!(close(pos(&r, c), Vec3::new(53.0, 6.0, 0.0)), "the turned copy: {}", pos(&r, c));
    assert!(r.log.is_empty(), "{:?}", r.out());
}
#[test]
fn animations_loop_mark_and_scrub() {
    let mut g = Game::new();
    let p = g.part("P", [0.0, 5.0, 0.0], [1.0, 1.0, 1.0], true);
    let t = r#"{"tracks":[{"target":"","property":"Transparency","type":"number","keys":[{"time":0,"value":0,"style":"Linear"},{"time":1,"value":1}]}],"markers":[{"time":0,"name":"start"},{"time":0.5,"name":"half"}]}"#;
    animate(&mut g, p, "A", t, &[(P::Length, Value::Num(1.0)), (P::Looped, Value::Bool(true))]);
    g.script(
        p,
        "local a = script.Parent.A
        a.MarkerReached:Connect(function(n) print(n) end)
        a.Ended:Connect(function() print('never') end)
        a:Play()
        task.wait(2.25)
        a:Pause()
        task.wait(0.1)
        a.TimePosition = 0.75
        task.wait(0.1)
        print(math.round(script.Parent.Transparency * 100))
        a.Looped = false
        a.PlaybackSpeed = -1
        a:Resume()
        task.wait(1)
        print(script.Parent.Transparency, a.Playing)",
    );
    let mut r = g.start();
    r.frames(240);
    assert_eq!(r.out(), ["start", "half", "start", "half", "start", "75", "never", "0 false"]);
}
#[test]
fn a_character_waves_while_it_walks() {
    let mut r = walker("");
    r.e.lua.eval(
        r#"local c = Players.LocalPlayer.Character
        local a = Instance.new("Animation")
        a.Name = "Wave"
        a.Length, a.Looped = 1, true
        a.Tracks = [[{"origin":[0,0,0,0,0,0,1],"tracks":[
            {"target":"RightArm","property":"Position","type":"Vector3","keys":[{"time":0,"value":[1.3,3,0]}]},
            {"target":"RightArm","property":"Rotation","type":"Vector3","keys":[{"time":0,"value":[0,0,170]}]}]}]]
        a.Parent = c
        a:Play()"#,
    );
    let hand = |r: &Run| {
        let w = r.e.world.borrow();
        let a = w.dom.find(w.local_character().unwrap(), "RightArm").unwrap();
        w.dom.get(a).unwrap().vec3(P::Position)
    };
    r.input(InputEvent::Key("W", true));
    r.frames(40);
    let up = hand(&r) - root(&r);
    assert!(up.distance(Vec3::new(1.3, 3.0, 0.0)) < 0.05, "the hand stays up on the moving body: {up}");
    r.e.lua.eval("Players.LocalPlayer.Character.Wave:Stop()");
    r.frames(3);
    assert!((hand(&r) - root(&r)).y < 1.0, "the walk takes over again");
    assert!(r.log.iter().all(|l| l.0 == Level::Info), "{:?}", r.out());
}
#[test]
fn scripts_change_game_settings() {
    let mut g = Game::new();
    let s = g.scene;
    g.script(
        s,
        "assert(GameSettings.Volume == 1)
        GameSettings.Volume = 0.25
        GameSettings.Quality = 'Low'
        GameSettings.Shadows = false
        print(GameSettings.Volume, GameSettings.Quality, GameSettings.Shadows, GameSettings.MaxFps)
        print(pcall(function() GameSettings.Quality = 'Nice' end))
        print(pcall(function() return GameSettings.Nope end))",
    );
    let mut r = g.start();
    r.frames(2);
    let o = r.out().join("\n");
    assert!(o.starts_with("0.25 Low false 0\nfalse"), "{o}");
    assert!(o.contains("expects \"Low\"") && o.contains("Nope is not a valid member"), "{o}");
    let w = r.e.world.borrow();
    assert!(threelua::render::Quality::of(&w.settings) == threelua::render::Quality { shadows: false, ..threelua::render::Quality::named("Low") });
}
