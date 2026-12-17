use super::art::{self, Face, PASTELS};
use std::f32::consts::TAU;
use tiny_skia::{Pixmap, Transform};

// What the marker does over time, without any window: actions in, place
// and picture out. Times are seconds on the caller's clock.
// Soft on purpose: nothing flashes, and everything stops by itself (a
// still marker costs nothing and does not catch the eye).

pub const SIZE: i32 = 160; // picture, square
pub const TIP: i32 = SIZE / 2; // where the tip of the cursor is in it

const GLIDE: f64 = 42.; // stiffness: any distance takes about 0.2 s
const POP: f32 = 0.25;
const TAP: f32 = 0.6;
const HAPPY: f32 = 1.; // smile after a tap
const TYPING: f64 = 1.2;
const SLEEP_AFTER: f32 = 8.;
const GONE_AFTER: f32 = 60.;
const FADE: f32 = 0.5;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Effect {
    Glide,
    Tap,
    Type,
}

impl Effect {
    // From the action names of agent_state.
    pub fn of(action: &str) -> Effect {
        match action {
            "click" | "long_press" | "menu" => Effect::Tap,
            "type" | "key" | "set_text" | "insert_text" => Effect::Type,
            _ => Effect::Glide,
        }
    }
}

// A heart or a star flying away from (x, y) and fading.
struct Bit {
    heart: bool,
    from: (f32, f32),
    fly: (f32, f32),
    born: f64,
    life: f32,
    size: f32,
    rgb: u32,
}

pub struct Scene {
    now: f64,
    pos: (f64, f64),
    speed: (f64, f64),
    target: (f64, f64),
    next: Effect, // played on arrival
    acted: f64,
    shown: f64,
    tapped: f64,
    typing: (f64, f64), // start, end
    walked: f64,        // since the last star
    count: usize,       // bits made so far, spreads colors and angles
    bits: Vec<Bit>,
}

fn smooth(p: f32) -> f32 {
    let p = p.clamp(0., 1.);
    p * p * (3. - 2. * p)
}

// 0 to 1 with a small bounce over 1.
fn pop(p: f32) -> f32 {
    let q = p.clamp(0., 1.) - 1.;
    1. + 2.7 * q * q * q + 1.7 * q * q
}

// Critically damped spring, exact for any time step.
fn glide(pos: &mut f64, speed: &mut f64, target: f64, dt: f64) {
    let gap = *pos - target;
    let push = *speed + GLIDE * gap;
    let decay = (-GLIDE * dt).exp();
    *pos = target + (gap + push * dt) * decay;
    *speed = (*speed - GLIDE * push * dt) * decay;
}

impl Scene {
    pub fn new() -> Self {
        const NEVER: f64 = f64::NEG_INFINITY;
        Scene {
            now: 0.,
            pos: (0., 0.),
            speed: (0., 0.),
            target: (0., 0.),
            next: Effect::Glide,
            acted: NEVER,
            shown: NEVER,
            tapped: NEVER,
            typing: (NEVER, NEVER),
            walked: 0.,
            count: 0,
            bits: Vec::new(),
        }
    }

    fn since(&self, t: f64) -> f32 {
        (self.now - t) as f32
    }

    pub fn visible(&self) -> bool {
        self.since(self.acted) < GONE_AFTER + FADE
    }

    pub fn act(&mut self, x: i32, y: i32, effect: Effect, now: f64) {
        self.now = now;
        self.target = (x as f64, y as f64);
        if !self.visible() {
            self.pos = self.target;
            self.speed = (0., 0.);
            self.shown = now;
        }
        self.acted = now;
        self.next = effect;
    }

    pub fn advance(&mut self, now: f64) {
        let dt = (now - self.now).max(0.);
        self.now = now;
        let before = self.pos;
        glide(&mut self.pos.0, &mut self.speed.0, self.target.0, dt);
        glide(&mut self.pos.1, &mut self.speed.1, self.target.1, dt);
        let left = (self.target.0 - self.pos.0).hypot(self.target.1 - self.pos.1);
        if left < 0.5 && self.speed.0.hypot(self.speed.1) < 20. {
            self.pos = self.target;
            self.speed = (0., 0.);
        }
        self.bits.retain(|b| ((now - b.born) as f32) < b.life);
        self.leave_stars(before);
        if left < 10. {
            self.arrive();
        }
    }

    // One star every few pixels, out of the body of the cursor.
    fn leave_stars(&mut self, before: (f64, f64)) {
        const EVERY: f64 = 15.;
        let step = (self.pos.0 - before.0, self.pos.1 - before.1);
        let len = step.0.hypot(step.1);
        let mut at = EVERY - self.walked;
        self.walked += len;
        while self.walked >= EVERY {
            self.walked -= EVERY;
            let (k, turn) = (at / len, self.count as f32 * 2.4);
            at += EVERY;
            self.bits.push(Bit {
                heart: false,
                from: (
                    (before.0 + step.0 * k) as f32 + 17. + 9. * turn.cos(),
                    (before.1 + step.1 * k) as f32 + 23. + 9. * turn.sin(),
                ),
                fly: (6. * turn.cos(), 10. + 4. * turn.sin()),
                born: self.now,
                life: 0.7,
                size: 0.65 + 0.2 * (self.count % 3) as f32,
                rgb: PASTELS[self.count % PASTELS.len()],
            });
            self.count += 1;
        }
    }

    fn arrive(&mut self) {
        match std::mem::replace(&mut self.next, Effect::Glide) {
            Effect::Glide => {}
            Effect::Tap => {
                self.tapped = self.now;
                // A fan of hearts around the tip, away from the body.
                for i in 0..7 {
                    let (sin, cos) = (2.1 + i as f32 * 0.68).sin_cos();
                    let reach = 34. + 8. * (i % 2) as f32;
                    self.bits.push(Bit {
                        heart: true,
                        from: (self.target.0 as f32 + 8. * cos, self.target.1 as f32 + 8. * sin),
                        fly: (reach * cos, reach * sin - 6.),
                        born: self.now,
                        life: 0.8,
                        size: 0.8 + 0.25 * (i % 3) as f32,
                        rgb: PASTELS[i % PASTELS.len()],
                    });
                }
            }
            Effect::Type => {
                let start = if self.now < self.typing.1 { self.typing.0 } else { self.now };
                self.typing = (start, self.now + TYPING);
            }
        }
    }

    // Seconds until the picture changes: 0 while something moves, None
    // once the marker is gone.
    pub fn still_for(&self) -> Option<f32> {
        let idle = self.since(self.acted);
        let moving = self.pos != self.target
            || !self.bits.is_empty()
            || self.since(self.shown) < POP
            || self.since(self.tapped) < HAPPY
            || self.now < self.typing.1
            || (SLEEP_AFTER..SLEEP_AFTER + FADE).contains(&idle)
            || (GONE_AFTER..GONE_AFTER + FADE).contains(&idle);
        if moving {
            return Some(0.);
        }
        [SLEEP_AFTER, GONE_AFTER].into_iter().find(|t| *t > idle).map(|t| t - idle)
    }

    // Top-left corner of the picture on the screen.
    pub fn corner(&self) -> (i32, i32) {
        (self.pos.0.round() as i32 - TIP, self.pos.1.round() as i32 - TIP)
    }

    pub fn draw(&self) -> Pixmap {
        let mut px = Pixmap::new(SIZE as u32, SIZE as u32).expect("constant size");
        let corner = self.corner();
        let local = |x: f32, y: f32| (x - corner.0 as f32, y - corner.1 as f32);
        let (x, y) = local(self.pos.0 as f32, self.pos.1 as f32);
        let idle = self.since(self.acted);
        let (tap, asleep) = (self.since(self.tapped), idle >= SLEEP_AFTER);

        if tap < TAP {
            let p = tap / TAP;
            let out = 1. - (1. - p) * (1. - p);
            art::ring(&mut px, Transform::from_translate(x, y), 5. + 25. * out, 3.5 * (1. - p) + 0.5, 1. - smooth(p));
        }
        self.draw_bits(&mut px, false, local);

        // Squashed like jelly by a tap, leaning into the glide.
        let squash = if tap < TAP { 0.22 * (-6. * tap).exp() * (20. * tap).sin() } else { 0. };
        let lean = 18. * (self.speed.0 as f32 / 4000.).tanh();
        let size = pop(self.since(self.shown) / POP);
        let body = Transform::from_translate(x, y)
            .pre_rotate(lean)
            .pre_scale(size * (1. + squash), size * (1. - squash));
        let face = if asleep {
            Face::Asleep
        } else if tap < HAPPY {
            Face::Happy
        } else {
            Face::Awake
        };
        art::cursor(&mut px, body, face);
        self.draw_bits(&mut px, true, local);

        if self.now < self.typing.1 {
            let t = self.since(self.typing.0);
            let size = pop(t / POP) * smooth(-self.since(self.typing.1) / 0.15);
            let at = Transform::from_translate(x + 46., y + 2.).pre_scale(size, size);
            art::bubble(&mut px, at, |i| 3.2 * (TAU * 1.5 * t - i as f32 * 0.9).sin().max(0.));
        }
        if asleep {
            art::zzz(&mut px, Transform::from_translate(x + 40., y + 2.));
        }

        let opacity = (1. - 0.4 * smooth((idle - SLEEP_AFTER) / FADE)) * (1. - smooth((idle - GONE_AFTER) / FADE));
        if opacity < 1. {
            for c in px.data_mut() {
                *c = (*c as f32 * opacity) as u8;
            }
        }
        px
    }

    fn draw_bits(&self, px: &mut Pixmap, heart: bool, local: impl Fn(f32, f32) -> (f32, f32)) {
        for b in self.bits.iter().filter(|b| b.heart == heart) {
            let p = self.since(b.born) / b.life;
            let out = 1. - (1. - p).powi(3);
            let (x, y) = local(b.from.0 + b.fly.0 * out, b.from.1 + b.fly.1 * out);
            // Gone before the edge of the picture, which would cut it.
            let edge = x.min(y).min(SIZE as f32 - x).min(SIZE as f32 - y);
            let alpha = (1. - smooth(p * 2. - 1.)) * smooth((edge - 6.) / 14.);
            let size = b.size * smooth(p * 6.) * (1. - 0.5 * smooth(p * 2. - 1.));
            if alpha <= 0. || size <= 0. {
                continue;
            }
            let t = Transform::from_translate(x, y).pre_scale(size, size);
            if heart {
                art::heart(px, t, b.rgb, alpha);
            } else {
                art::star(px, t, b.rgb, alpha);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Plays the scene frame by frame until it stands still.
    fn settle(s: &mut Scene, mut now: f64) -> f64 {
        s.advance(now);
        while s.still_for() == Some(0.) {
            now += 0.016;
            s.advance(now);
        }
        now
    }

    #[test]
    fn tip_ends_on_the_target_then_stops_sleeps_and_goes() {
        let mut s = Scene::new();
        assert_eq!(s.still_for(), None);
        s.act(100, 100, Effect::Glide, 5.);
        let start = settle(&mut s, 5.);
        s.act(1200, 640, Effect::Tap, start);
        let end = settle(&mut s, start);
        assert!(end - start < 1.5, "still moving after {:.1} s", end - start);
        assert_eq!(s.corner(), (1200 - TIP, 640 - TIP));

        let nap = end + s.still_for().unwrap() as f64;
        assert!((nap - start - SLEEP_AFTER as f64).abs() < 0.1);
        let asleep = settle(&mut s, nap + 0.001);
        let leave = asleep + s.still_for().unwrap() as f64;
        settle(&mut s, leave + 0.001);
        assert!(!s.visible() && s.still_for().is_none());
    }

    #[test]
    fn eyes_open_again_after_a_tap() {
        let mut s = Scene::new();
        s.act(300, 300, Effect::Glide, 0.);
        settle(&mut s, 0.);
        let before = s.draw();
        s.act(300, 300, Effect::Tap, 2.);
        settle(&mut s, 2.);
        assert!(s.draw() == before);
    }

    #[test]
    fn painted_under_the_tip_not_over_it() {
        let mut s = Scene::new();
        s.act(300, 300, Effect::Glide, 0.);
        settle(&mut s, 0.);
        let px = s.draw();
        let alpha = |dx: i32, dy: i32| px.pixel((TIP + dx) as u32, (TIP + dy) as u32).unwrap().alpha();
        assert_eq!(alpha(2, 5), 255);
        assert_eq!(alpha(-6, -6), 0);
    }
}
