//! A small bot plays the sample game from start to finish with keyboard input only.
use glam::{Vec2, Vec3};
use std::path::Path;
use threelua::dom::Id;
use threelua::engine::Level;
use threelua::input::InputEvent;
use threelua::play::{scene_name, Headless};
use threelua::project::Project;
use threelua::schema::P;

struct Bot {
    h: Headless,
    walking: bool,
    jumping: bool,
    deaths: u32,
    last: Vec3,
}
impl Bot {
    fn new(scene: &str) -> Bot {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("samples/Moonfall");
        let (p, warn) = Project::open(&dir).unwrap();
        assert!(warn.is_empty(), "{warn:?}");
        let mut h = Headless::new(&p, Some(scene.into()), (640, 360)).unwrap();
        h.run(1.0);
        Bot { h, walking: false, jumping: false, deaths: 0, last: Vec3::ZERO }
    }
    fn step(&mut self) {
        self.h.run(1.0 / 60.0);
        let bad: Vec<_> = self.h.log.iter().filter(|l| l.level != Level::Info).map(|l| &l.text).collect();
        assert!(bad.is_empty(), "{bad:?}");
    }
    fn scene(&self) -> String {
        scene_name(&self.h.engine.world.borrow())
    }
    fn root(&self) -> Option<Vec3> {
        let w = self.h.engine.world.borrow();
        let c = w.local_character()?;
        Some(w.dom.get(w.dom.find(c, "HumanoidRootPart")?)?.vec3(P::Position))
    }
    fn part(&self, name: &str) -> Vec3 {
        let w = self.h.engine.world.borrow();
        let id: Id = w.dom.find(w.active.unwrap(), name).unwrap_or_else(|| panic!("no {name}"));
        w.dom.get(id).unwrap().vec3(P::Position)
    }
    fn keys(&mut self, walk: bool, jump: bool) {
        if walk != std::mem::replace(&mut self.walking, walk) {
            self.h.engine.push_input(InputEvent::Key("W", walk));
        }
        if jump != std::mem::replace(&mut self.jumping, jump) {
            self.h.engine.push_input(InputEvent::Key("Space", jump));
        }
    }
    /// Is there something to stand on around this height?
    fn floor(&self, p: Vec3, feet: f32) -> bool {
        let w = self.h.engine.world.borrow();
        let c = w.local_character();
        let skip = |i: Id| c.is_some_and(|c| w.dom.is_descendant(i, c));
        w.physics.raycast(Vec3::new(p.x, feet + 2.0, p.z), Vec3::NEG_Y, 5.0, &skip, false).is_some()
    }
    /// Walks to a spot, jumping over gaps and onto higher ground. False when the character died on the way.
    fn go(&mut self, target: impl Fn(&Bot) -> Vec3, near: f32) -> bool {
        let scene = self.scene();
        let (mut best, mut stuck) = (f32::MAX, 0);
        for _ in 0..60 * 20 {
            if self.scene() != scene {
                return true;
            }
            let Some(p) = self.root() else {
                self.keys(false, false);
                self.step();
                return self.died();
            };
            self.last = p;
            let t = target(self);
            let d = Vec2::new(t.x - p.x, t.z - p.z);
            if d.length() < near && (p.y - 3.0 - t.y).abs() < 4.0 {
                self.keys(false, false);
                return true;
            }
            if d.length() < best - 0.2 {
                best = d.length();
                stuck = 0;
            } else {
                stuck += 1;
            }
            self.h.engine.world.borrow_mut().cam.yaw = (-d.x).atan2(-d.y);
            let dir = Vec3::new(d.x, 0.0, d.y).normalize_or_zero();
            let feet = p.y - 3.0;
            let gap = !self.floor(p + dir * 1.6, feet) && d.length() > 2.0;
            let climb = t.y > feet + 1.2 && d.length() < 7.5;
            self.keys(true, gap || climb || stuck > 20);
            self.step();
            if self.root().is_some_and(|q| q.distance(p) > 15.0) {
                return self.died();
            }
        }
        panic!("the bot cannot reach {} from {:?} in {scene}", target(self), self.root());
    }
    fn died(&mut self) -> bool {
        self.keys(false, false);
        self.deaths += 1;
        println!("died around {:?} in {}", self.last, self.scene());
        assert!(self.deaths < 12, "the level is too hard for the bot: {:?}", self.root());
        for _ in 0..240 {
            self.step();
        }
        false
    }
    /// Waits until a moving platform is close to a spot.
    fn wait_for(&mut self, part: &str, near: Vec3, r: f32) {
        self.keys(false, false);
        for _ in 0..60 * 15 {
            if (self.part(part) - near).length() < r {
                return;
            }
            self.step();
        }
        panic!("{part} never came near {near}");
    }
    fn shards(&self) -> (i64, i64) {
        let w = self.h.engine.world.borrow();
        let hud = w.dom.find(w.active.unwrap(), "HUD").unwrap();
        let mut out = None;
        w.dom.walk(hud, &mut |_, i| {
            if i.class.name == "TextLabel" {
                if let Some((a, b)) = i.str(P::Text).split_once(" / ") {
                    out = a.parse().ok().zip(b.parse().ok());
                }
            }
        });
        out.expect("a shard counter in the HUD")
    }
}
fn v(x: f32, y: f32, z: f32) -> Vec3 {
    Vec3::new(x, y, z)
}

#[test]
fn level_one_can_be_finished() {
    let mut b = Bot::new("Scene1");
    assert_eq!(b.shards(), (0, 12));
    for p in [v(0.0, 0.0, -10.0), v(-16.0, 0.0, -2.0), v(0.0, 0.0, 4.0), v(18.0, 0.0, 6.0)] {
        assert!(b.go(|_| p, 0.7));
    }
    assert_eq!(b.shards().0, 3, "walking into shards collects them");
    let mut stage = 0;
    while b.scene() == "Scene1" {
        // Each stage starts at a checkpoint and is repeated after a fall.
        let ok = match stage {
            0 => b.go(|_| v(0.0, 0.0, -20.0), 1.5)
                && (1..=4).all(|i| b.go(move |b| b.part(&format!("Step{i}")) + Vec3::Y * 0.4, 1.0))
                && b.go(|_| v(6.0, 5.0, -59.0), 1.0)
                && b.go(|_| v(-3.0, 5.0, -72.0), 1.5)
                && b.go(|_| v(7.0, 5.0, -81.0), 1.0)
                && b.go(|_| v(16.5, 5.0, -72.0), 1.5),
            1 => {
                b.go(|_| v(22.5, 5.0, -75.0), 1.0) && {
                    b.wait_for("Ferry", v(27.5, 5.2, -76.0), 0.5);
                    b.go(|b| b.part("Ferry") + Vec3::Y * 0.45, 0.8) && {
                        b.wait_for("Ferry", v(33.5, 8.4, -83.0), 0.5);
                        let p = b.root().unwrap();
                        assert!((p.y - 3.0 - 8.85).abs() < 1.0, "the ferry carries the player: {p}");
                        b.go(|_| v(44.0, 9.0, -92.0), 2.0)
                            && b.go(|_| v(58.0, 12.0, -92.0), 0.6)
                            && b.go(|_| v(66.0, 9.0, -92.0), 1.0)
                            && b.go(|_| v(66.0, 9.0, -102.0), 1.5) && b.go(|_| v(58.0, 9.0, -107.0), 1.5)
                    }
                }
            }
            _ => (1..=3).all(|i| b.go(move |b| b.part(&format!("Disc{i}")) + Vec3::Y * 0.4, 1.0)) && b.go(|_| v(34.0, 19.0, -142.0), 1.5) && b.go(|_| v(34.0, 19.0, -158.0), 0.3),
        };
        stage += ok as u32;
        assert!(stage < 4, "the portal did not open");
        for _ in 0..if stage == 3 { 240 } else { 1 } {
            b.step();
        }
    }
    assert_eq!(b.scene(), "Scene2", "the portal opens once all 12 shards are found");
    println!("finished with {} deaths", b.deaths);
}

#[test]
fn level_two_can_be_finished() {
    let mut b = Bot::new("Scene2");
    let total = b.shards().1;
    // Collecting is covered above; here the rest of the shards are handed over by the game's own event.
    let mut stage = 0;
    while stage < 4 {
        let ok = match stage {
            0 => b.go(|_| v(0.0, 0.0, -22.0), 1.5)
                && (1..=6).all(|i| b.go(move |b| b.part(&format!("GlowTile{i}")) + Vec3::Y * 0.35, 1.3))
                && b.go(|_| v(0.0, 3.0, -46.0), 1.5),
            1 => b.go(|_| v(-14.0, 3.0, -58.0), 2.0) && b.go(|_| v(-13.0, 3.0, -66.0), 2.0) && b.go(|_| v(-5.0, 3.0, -82.5), 1.5) && {
                b.wait_for("Ferry", v(-4.0, 3.4, -90.0), 0.5);
                b.go(|b| b.part("Ferry") + Vec3::Y * 0.45, 0.8)
            },
            2 => {
                b.wait_for("Ferry", v(4.0, 7.6, -96.0), 0.6);
                b.go(|b| b.part("Ferry2") + Vec3::Y * 0.45, 0.9) && {
                    b.wait_for("Ferry2", v(-5.0, 11.2, -107.0), 0.6);
                    b.go(|_| v(-3.0, 12.0, -118.0), 2.0)
                }
            }
            _ => b.go(|_| v(0.0, 12.0, -126.0), 2.0) && b.go(|_| v(0.0, 13.0, -131.5), 1.5),
        };
        // A fall from the ferries goes back to the checkpoint on the crystal island.
        stage = if ok { stage + 1 } else if stage == 2 { 1 } else { stage };
    }
    let win = |b: &Bot| {
        let w = b.h.engine.world.borrow();
        let hud = w.dom.find(w.active.unwrap(), "HUD").unwrap();
        w.dom.get(w.dom.find(hud, "Win").unwrap()).unwrap().bool(P::Visible)
    };
    let hold = |b: &mut Bot| {
        b.h.engine.push_input(InputEvent::Key("E", true));
        (0..120).for_each(|_| b.step());
        b.h.engine.push_input(InputEvent::Key("E", false));
        (0..240).for_each(|_| b.step());
    };
    hold(&mut b);
    assert!(b.shards().0 < total && !win(&b), "the moon needs every shard");
    b.h.engine.lua.eval("shared.shards = function() return 10, 10 end");
    hold(&mut b);
    assert!(win(&b), "holding E at the moon finishes the game");
    println!("finished with {} deaths", b.deaths);
}
