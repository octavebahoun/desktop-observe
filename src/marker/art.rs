use tiny_skia::*;

// Drawings of the marker: every function paints one thing on the pixmap,
// in pixels around the tip of the cursor, which is the origin of `t`.

const PINK: u32 = 0xff6fae;
const DARK: u32 = 0x4a1f3d;
const WHITE: u32 = 0xffffff;
pub const PASTELS: [u32; 4] = [PINK, 0xffc94d, 0xb58cf5, 0x6cc5ff];

#[derive(Clone, Copy, PartialEq)]
pub enum Face {
    Awake,
    Happy,
    Asleep,
}

fn paint(rgb: u32, alpha: f32) -> Paint<'static> {
    let mut p = Paint { anti_alias: true, ..Paint::default() };
    p.set_color_rgba8((rgb >> 16) as u8, (rgb >> 8) as u8, rgb as u8, (alpha.clamp(0., 1.) * 255.) as u8);
    p
}

fn path(draw: impl FnOnce(&mut PathBuilder)) -> Path {
    let mut b = PathBuilder::new();
    draw(&mut b);
    b.finish().expect("constant shape")
}

fn fill(px: &mut Pixmap, p: &Path, paint: &Paint, t: Transform) {
    px.fill_path(p, paint, FillRule::Winding, t, None);
}

// Round caps and joins everywhere: nothing on the marker is sharp.
fn stroke(px: &mut Pixmap, p: &Path, width: f32, paint: &Paint, t: Transform) {
    let s = Stroke { width, line_cap: LineCap::Round, line_join: LineJoin::Round, ..Stroke::default() };
    px.stroke_path(p, paint, &s, t, None);
}

fn oval(px: &mut Pixmap, (x, y): (f32, f32), (rx, ry): (f32, f32), paint: &Paint, t: Transform) {
    let r = Rect::from_ltrb(x - rx, y - ry, x + rx, y + ry).expect("constant shape");
    fill(px, &PathBuilder::from_oval(r).expect("constant shape"), paint, t);
}

// Chubby arrow: a small arrow head, inflated by a thick round stroke.
const AXIS: f32 = 36.; // degrees between the arrow and the vertical
const PUFF: f32 = 13.;

pub fn cursor(px: &mut Pixmap, t: Transform, face: Face) {
    let arrow = path(|b| {
        b.move_to(0., 6.);
        b.line_to(16., 38.);
        b.quad_to(0., 33., -16., 38.);
        b.close();
    });
    let a = t.pre_rotate(-AXIS);
    for i in 0..4 {
        stroke(px, &arrow, PUFF + 5. + i as f32 * 2.2, &paint(0x3b1030, 0.07), a.post_translate(1., 2.5));
    }
    stroke(px, &arrow, PUFF + 5., &paint(WHITE, 1.), a);
    let mut skin = paint(PINK, 1.);
    let stops = [(0., 0xff86bf), (0.55, 0xff9fcc), (1., 0xffc6e0)];
    skin.shader = LinearGradient::new(
        Point::from_xy(0., 0.),
        Point::from_xy(0., 44.),
        stops.map(|(at, c)| GradientStop::new(at, Color::from_rgba8((c >> 16) as u8, (c >> 8) as u8, c as u8, 255))).to_vec(),
        SpreadMode::Pad,
        Transform::identity(),
    )
    .expect("constant gradient");
    stroke(px, &arrow, PUFF, &skin, a);
    fill(px, &arrow, &skin, a);
    let shine = path(|b| {
        b.move_to(-6.5, 14.);
        b.line_to(-13., 27.);
    });
    stroke(px, &shine, 2.6, &paint(WHITE, 0.6), a);

    // The face stays upright, whatever the angle of the arrow.
    let (sin, cos) = AXIS.to_radians().sin_cos();
    draw_face(px, t.pre_translate(28.5 * sin, 28.5 * cos), face);
}

fn draw_face(px: &mut Pixmap, t: Transform, face: Face) {
    let ink = paint(DARK, 1.);
    for side in [-1., 1.] {
        let x = side * 5.8;
        match face {
            Face::Awake => {
                oval(px, (x, 0.), (2.2, 3.), &ink, t);
                oval(px, (x - 0.6, -1.2), (0.9, 1.), &paint(WHITE, 1.), t);
            }
            Face::Happy | Face::Asleep => {
                let bend = if face == Face::Happy { -3.4 } else { 2.6 };
                let lid = path(|b| {
                    b.move_to(x - 2.6, 0.8);
                    b.quad_to(x, 0.8 + bend, x + 2.6, 0.8);
                });
                stroke(px, &lid, 1.5, &ink, t);
            }
        }
        oval(px, (side * 9.8, 4.4), (2.5, 1.6), &paint(0xff3d7f, 0.5), t);
    }
    match face {
        Face::Awake => {
            let mouth = path(|b| {
                b.move_to(-2.4, 3.2);
                b.quad_to(-1.2, 5.4, 0., 3.4);
                b.quad_to(1.2, 5.4, 2.4, 3.2);
            });
            stroke(px, &mouth, 1.2, &ink, t);
        }
        Face::Happy => {
            let mouth = path(|b| {
                b.move_to(-2.5, 3.);
                b.quad_to(0., 8.6, 2.5, 3.);
                b.close();
            });
            fill(px, &mouth, &paint(0xc2255c, 1.), t);
            stroke(px, &mouth, 0.9, &ink, t);
        }
        Face::Asleep => oval(px, (0., 4.4), (1.1, 0.9), &ink, t),
    }
}

pub fn heart(px: &mut Pixmap, t: Transform, rgb: u32, alpha: f32) {
    let p = path(|b| {
        b.move_to(0., 5.);
        b.cubic_to(-7.5, -0.5, -4.6, -6., 0., -2.4);
        b.cubic_to(4.6, -6., 7.5, -0.5, 0., 5.);
        b.close();
    });
    sticker(px, &p, t, rgb, alpha);
}

pub fn star(px: &mut Pixmap, t: Transform, rgb: u32, alpha: f32) {
    let p = path(|b| {
        b.move_to(0., -6.);
        b.quad_to(0.9, -0.9, 6., 0.);
        b.quad_to(0.9, 0.9, 0., 6.);
        b.quad_to(-0.9, 0.9, -6., 0.);
        b.quad_to(-0.9, -0.9, 0., -6.);
        b.close();
    });
    sticker(px, &p, t, rgb, alpha);
}

// White rim, so that it shows on any background.
fn sticker(px: &mut Pixmap, p: &Path, t: Transform, rgb: u32, alpha: f32) {
    stroke(px, p, 2.4, &paint(WHITE, alpha), t);
    fill(px, p, &paint(rgb, alpha), t);
}

pub fn ring(px: &mut Pixmap, t: Transform, radius: f32, width: f32, alpha: f32) {
    let p = path(|b| b.push_circle(0., 0., radius));
    stroke(px, &p, width + 2., &paint(WHITE, alpha * 0.7), t);
    stroke(px, &p, width, &paint(PINK, alpha), t);
}

// Speech bubble with three dots, each raised by `lift(i)` pixels.
pub fn bubble(px: &mut Pixmap, t: Transform, lift: impl Fn(usize) -> f32) {
    let p = path(|b| {
        b.move_to(-9., 0.);
        b.line_to(9., 0.);
    });
    stroke(px, &p, 20., &paint(0xffa9d0, 1.), t);
    stroke(px, &p, 17., &paint(WHITE, 1.), t);
    for i in 0..3 {
        oval(px, (i as f32 * 6.5 - 6.5, 1. - lift(i)), (2., 2.), &paint(PINK, 1.), t);
    }
}

pub fn zzz(px: &mut Pixmap, t: Transform) {
    for (x, y, s) in [(0., 0., 1.), (9., -8., 0.7)] {
        let p = path(|b| {
            b.move_to(x, y);
            b.line_to(x + 6. * s, y);
            b.line_to(x, y + 6. * s);
            b.line_to(x + 6. * s, y + 6. * s);
        });
        stroke(px, &p, 4., &paint(WHITE, 1.), t);
        stroke(px, &p, 1.7, &paint(0x9a6fe0, 1.), t);
    }
}
