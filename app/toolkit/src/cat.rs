//! The cat of the crash screen (`agent/render.c`, `draw_sad_cat`), drawn with paths in its four states

use gpui::{
    Bounds, IntoElement, PathBuilder, Pixels, Point, Rgba, Styled, Window, canvas, point, px,
};

use crate::theme;

/// What the cat's face says about the console
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mood {
    /// Connected: closed curved eyes, a small smile
    Content,
    /// Connecting: round eyes, ears up
    Curious,
    /// Disconnected: closed eyes and a small "z"
    Asleep,
    /// The console crashed: as on the crash screen
    Sad,
}

/// Distances are in units of the head's radius. The picture runs from the tip of the raised ears to the whiskers
/// on the left, and leaves room for the "z" on the right.
const LEFT: f32 = 1.15;
const TOP: f32 = 1.3;
const WIDTH: f32 = 2.8;
const HEIGHT: f32 = 2.15;
/// The circle approximated by four cubic curves
const KAPPA: f32 = 0.552_284_7;

/// A cat `height` pixels tall
pub fn cat(mood: Mood, height: f32) -> impl IntoElement {
    let radius = height / HEIGHT;
    canvas(
        |_, _, _| (),
        move |bounds: Bounds<Pixels>, _, window, _| {
            let center = point(
                bounds.origin.x + px(LEFT * radius),
                bounds.origin.y + px(TOP * radius),
            );
            Painter {
                window,
                center,
                radius,
            }
            .draw(mood);
        },
    )
    .w(px(WIDTH * radius))
    .h(px(height))
}

struct Painter<'a> {
    window: &'a mut Window,
    center: Point<Pixels>,
    radius: f32,
}

impl Painter<'_> {
    fn at(&self, x: f32, y: f32) -> Point<Pixels> {
        point(
            self.center.x + px(x * self.radius),
            self.center.y + px(y * self.radius),
        )
    }

    fn fill(&mut self, color: Rgba, build: impl FnOnce(&mut PathBuilder)) {
        let mut builder = PathBuilder::fill();
        build(&mut builder);
        if let Ok(path) = builder.build() {
            self.window.paint_path(path, color);
        }
    }

    fn stroke(&mut self, color: Rgba, width: f32, build: impl FnOnce(&mut PathBuilder)) {
        let mut builder = PathBuilder::stroke(px(width * self.radius));
        build(&mut builder);
        if let Ok(path) = builder.build() {
            self.window.paint_path(path, color);
        }
    }

    fn triangle(&mut self, color: Rgba, corners: [(f32, f32); 3]) {
        let points = corners.map(|(x, y)| self.at(x, y));
        self.fill(color, |path| path.add_polygon(&points, true));
    }

    fn rectangle(&mut self, color: Rgba, left: f32, top: f32, right: f32, bottom: f32) {
        let points = [
            self.at(left, top),
            self.at(right, top),
            self.at(right, bottom),
            self.at(left, bottom),
        ];
        self.fill(color, |path| path.add_polygon(&points, true));
    }

    fn ellipse(&mut self, color: Rgba, x: f32, y: f32, radius_x: f32, radius_y: f32) {
        let (right, left) = (self.at(x + radius_x, y), self.at(x - radius_x, y));
        let (bottom, top) = (self.at(x, y + radius_y), self.at(x, y - radius_y));
        let (kx, ky) = (KAPPA * radius_x, KAPPA * radius_y);
        let corners = [
            (
                bottom,
                self.at(x + radius_x, y + ky),
                self.at(x + kx, y + radius_y),
            ),
            (
                left,
                self.at(x - kx, y + radius_y),
                self.at(x - radius_x, y + ky),
            ),
            (
                top,
                self.at(x - radius_x, y - ky),
                self.at(x - kx, y - radius_y),
            ),
            (
                right,
                self.at(x + kx, y - radius_y),
                self.at(x + radius_x, y - ky),
            ),
        ];
        self.fill(color, |path| {
            path.move_to(right);
            for (to, control_a, control_b) in corners {
                path.cubic_bezier_to(to, control_a, control_b);
            }
            path.close();
        });
    }

    /// A line through `points` with round ends
    fn line(&mut self, color: Rgba, width: f32, points: &[(f32, f32)]) {
        let path: Vec<Point<Pixels>> = points.iter().map(|&(x, y)| self.at(x, y)).collect();
        self.stroke(color, width, |builder| {
            builder.move_to(path[0]);
            for &next in &path[1..] {
                builder.line_to(next);
            }
        });
        for &(x, y) in [points[0], points[points.len() - 1]].iter() {
            self.ellipse(color, x, y, width / 2., width / 2.);
        }
    }

    /// An arc of the circle around (`x`, `y`), from `from` to `to` degrees counterclockwise from the right
    fn arc(
        &mut self,
        color: Rgba,
        width: f32,
        center: (f32, f32),
        radius: f32,
        from: f32,
        to: f32,
    ) {
        const STEPS: usize = 16;
        let points: Vec<(f32, f32)> = (0..=STEPS)
            .map(|step| {
                let angle = (from + (to - from) * step as f32 / STEPS as f32).to_radians();
                (
                    center.0 + radius * angle.cos(),
                    center.1 - radius * angle.sin(),
                )
            })
            .collect();
        self.line(color, width, &points);
    }

    fn draw(&mut self, mood: Mood) {
        let ear_tip = if mood == Mood::Curious { 1.3 } else { 1.15 };
        for side in [-1., 1.] {
            self.triangle(
                theme::cat(),
                [
                    (side * 0.95, -0.2),
                    (side * 0.75, -ear_tip),
                    (side * 1. / 6., -0.75),
                ],
            );
        }
        self.ellipse(theme::cat(), 0., 0., 1., 0.85);
        self.whiskers();
        self.triangle(
            theme::nose(),
            [(-1. / 12., 1. / 6.), (1. / 12., 1. / 6.), (0., 0.25)],
        );
        match mood {
            Mood::Sad => self.sad_face(),
            Mood::Content => self.content_face(),
            Mood::Curious => self.curious_face(),
            Mood::Asleep => self.asleep_face(),
        }
    }

    fn whiskers(&mut self) {
        let thickness = (1_f32 / 32.).max(1. / self.radius);
        for side in [-1_f32, 1.] {
            for top in [0.25, 0.25 + 5. / 32.] {
                let (inner, outer) = (side * 0.55, side * 1.15);
                self.rectangle(
                    theme::ink(),
                    inner.min(outer),
                    top,
                    inner.max(outer),
                    top + thickness,
                );
            }
        }
    }

    fn sad_face(&mut self) {
        for side in [-1., 1.] {
            self.ellipse(theme::ink(), side * 0.4, -0.1, 1. / 12., 1. / 9.);
        }
        let reach = (1. / 12. / 0.2_f32).asin().to_degrees();
        self.arc(theme::ink(), 0.05, (0., 0.6), 0.2, reach, 180. - reach);
    }

    fn content_face(&mut self) {
        for side in [-1., 1.] {
            self.arc(theme::ink(), 0.045, (side * 0.4, -0.02), 0.1, 20., 160.);
        }
        self.arc(theme::ink(), 0.045, (0., 0.36), 0.16, 210., 330.);
    }

    fn curious_face(&mut self) {
        for side in [-1., 1.] {
            self.ellipse(theme::ink(), side * 0.4, -0.08, 0.11, 0.13);
            self.ellipse(theme::title(), side * 0.4 + 0.035, -0.12, 0.035, 0.035);
        }
        self.ellipse(theme::ink(), 0., 0.45, 0.045, 0.06);
    }

    fn asleep_face(&mut self) {
        for side in [-1., 1.] {
            self.arc(theme::ink(), 0.045, (side * 0.4, -0.1), 0.11, 205., 335.);
        }
        self.arc(theme::ink(), 0.04, (0., 0.38), 0.1, 215., 325.);
        self.line(
            theme::muted(),
            0.06,
            &[(1.1, -0.8), (1.5, -0.8), (1.1, -0.4), (1.5, -0.4)],
        );
        self.line(
            theme::muted(),
            0.045,
            &[(1.35, -1.15), (1.6, -1.15), (1.35, -0.9), (1.6, -0.9)],
        );
    }
}
