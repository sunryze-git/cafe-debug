use gpui::{PathBuilder, Rgba, canvas, point, prelude::*, px, rgb};

const BACKDROP_BUCKET: u32 = 256;

#[derive(Default)]
pub struct Backdrop {
    dimensions: (u32, u32),
    scale: f32,
    image: Option<std::sync::Arc<gpui::RenderImage>>,
}

impl gpui::Render for Backdrop {
    fn render(
        &mut self,
        window: &mut gpui::Window,
        _: &mut gpui::Context<Self>,
    ) -> impl IntoElement {
        let viewport = window.viewport_size();
        let scale = window.scale_factor();
        let dimensions = (
            (f32::from(viewport.width) * scale).ceil().max(1.) as u32,
            (f32::from(viewport.height) * scale).ceil().max(1.) as u32,
        );

        if dimensions.0 > self.dimensions.0
            || dimensions.1 > self.dimensions.1
            || self.scale != scale
            || self.image.is_none()
        {
            self.dimensions = (
                dimensions.0.div_ceil(BACKDROP_BUCKET) * BACKDROP_BUCKET,
                dimensions.1.div_ceil(BACKDROP_BUCKET) * BACKDROP_BUCKET,
            );
            self.scale = scale;

            let mut pixels = image::RgbaImage::new(self.dimensions.0, self.dimensions.1);
            let step = 24. * scale;
            let radius = scale;

            for row in 0..(self.dimensions.1 as f32 / step).ceil() as u32 {
                for column in 0..(self.dimensions.0 as f32 / step).ceil() as u32 {
                    let left = column as f32 * step + if row % 2 == 0 { 0. } else { 12. * scale };
                    let top = row as f32 * step;
                    for y in top.floor() as u32
                        ..((top + 2. * radius).ceil() as u32).min(self.dimensions.1)
                    {
                        for x in left.floor() as u32
                            ..((left + 2. * radius).ceil() as u32).min(self.dimensions.0)
                        {
                            let dx = x as f32 + 0.5 - left - radius;
                            let dy = y as f32 + 0.5 - top - radius;
                            let coverage = (radius + 0.5 - dx.hypot(dy)).clamp(0., 1.);
                            // GPUI's image atlas expects straight-alpha BGRA pixels.
                            pixels.put_pixel(
                                x,
                                y,
                                image::Rgba([0xe0, 0xdd, 0xcb, (102. * coverage).round() as u8]),
                            );
                        }
                    }
                }
            }

            self.image = Some(std::sync::Arc::new(gpui::RenderImage::new(vec![
                image::Frame::new(pixels),
            ])));
        }

        gpui::div().absolute().size_full().overflow_hidden().child(
            gpui::img(self.image.as_ref().unwrap().clone())
                .absolute()
                .top_0()
                .left_0()
                .w(px(self.dimensions.0 as f32 / scale))
                .h(px(self.dimensions.1 as f32 / scale)),
        )
    }
}

pub fn channel_color(index: usize) -> Rgba {
    rgb(match index {
        0 => 0x009acb,
        1 => 0x45a665,
        2 => 0xe56d59,
        3 => 0x8675be,
        4 => 0xea9d32,
        5 => 0x45a7b0,
        6 => 0x169bd5,
        7 => 0xe4b834,
        _ => 0x708c9b,
    })
}

pub fn icon(index: usize, extent: f32) -> impl IntoElement {
    icon_tinted(index, extent, channel_color(index))
}

pub fn icon_tinted(index: usize, extent: f32, color: Rgba) -> impl IntoElement {
    canvas(
        |_, _, _| (),
        move |bounds, _, window, _| {
            let scale = f32::from(bounds.size.width) / 64.;
            let position =
                |x: f32, y: f32| point(bounds.left() + px(x * scale), bounds.top() + px(y * scale));
            let lines = icon_lines(index);

            for line in lines {
                let mut path = PathBuilder::stroke(px(3. * scale));
                for (i, &(x, y)) in line.iter().enumerate() {
                    if i == 0 {
                        path.move_to(position(x, y));
                    } else {
                        path.line_to(position(x, y));
                    }
                }

                if let Ok(path) = path.build() {
                    window.paint_path(path, color);
                }
            }
        },
    )
    .size(px(extent))
}

type IconLines = Vec<Vec<(f32, f32)>>;

fn icon_lines(index: usize) -> &'static [Vec<(f32, f32)>] {
    static LINES: std::sync::OnceLock<[IconLines; 10]> = std::sync::OnceLock::new();
    &LINES.get_or_init(|| std::array::from_fn(build_icon_lines))[index.min(9)]
}

fn build_icon_lines(index: usize) -> IconLines {
    match index {
        0 => vec![
            vec![(8., 12.), (56., 12.), (56., 45.), (8., 45.), (8., 12.)],
            vec![(22., 54.), (42., 54.)],
            vec![(32., 45.), (32., 54.)],
            vec![(18., 23.), (25., 29.), (18., 35.)],
            vec![(31., 35.), (44., 35.)],
        ],
        1 => vec![
            vec![(12., 10.), (52., 10.), (52., 54.), (12., 54.), (12., 10.)],
            vec![(21., 22.), (43., 22.)],
            vec![(21., 32.), (43., 32.)],
            vec![(21., 42.), (36., 42.)],
        ],
        2 => vec![
            vec![(32., 8.), (58., 54.), (6., 54.), (32., 8.)],
            vec![(32., 25.), (32., 37.)],
            vec![(32., 44.), (32., 46.)],
        ],
        3 => {
            let mut paths = vec![vec![
                (16., 16.),
                (48., 16.),
                (48., 48.),
                (16., 48.),
                (16., 16.),
            ]];
            for offset in [22., 32., 42.] {
                paths.extend([
                    vec![(offset, 8.), (offset, 16.)],
                    vec![(offset, 48.), (offset, 56.)],
                    vec![(8., offset), (16., offset)],
                    vec![(48., offset), (56., offset)],
                ]);
            }

            paths.push(vec![
                (25., 25.),
                (39., 25.),
                (39., 39.),
                (25., 39.),
                (25., 25.),
            ]);
            paths
        }
        4 => vec![
            (0..=24)
                .map(|i| {
                    let angle = i as f32 / 24. * std::f32::consts::TAU;
                    (32. + angle.cos() * 22., 32. + angle.sin() * 22.)
                })
                .collect(),
            vec![(32., 18.), (32., 32.), (42., 38.)],
        ],
        5 => vec![
            vec![(13., 10.), (51., 10.), (51., 54.), (13., 54.), (13., 10.)],
            vec![(21., 26.), (27., 32.), (41., 20.)],
            vec![(22., 42.), (42., 42.)],
        ],
        6 => vec![vec![
            (24., 53.),
            (24., 32.),
            (12., 32.),
            (32., 10.),
            (52., 32.),
            (40., 32.),
            (40., 53.),
        ]],
        7 => vec![
            vec![
                (7., 19.),
                (26., 19.),
                (31., 25.),
                (57., 25.),
                (53., 52.),
                (11., 52.),
                (7., 19.),
            ],
            vec![(11., 32.), (53., 32.)],
        ],
        9 => vec![
            (0..=32)
                .map(|step| {
                    let angle = step as f32 * std::f32::consts::TAU / 32.;
                    let radius = if matches!(step % 4, 1 | 2) { 25. } else { 19. };
                    (32. + angle.cos() * radius, 32. + angle.sin() * radius)
                })
                .collect(),
            (0..=24)
                .map(|step| {
                    let angle = step as f32 * std::f32::consts::TAU / 24.;
                    (32. + angle.cos() * 8., 32. + angle.sin() * 8.)
                })
                .collect(),
        ],
        _ => vec![
            vec![(8., 14.), (56., 14.), (56., 50.), (8., 50.), (8., 14.)],
            vec![
                (13., 34.),
                (22., 34.),
                (28., 23.),
                (36., 42.),
                (42., 30.),
                (51., 30.),
            ],
        ],
    }
}
