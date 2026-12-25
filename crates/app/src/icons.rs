//! Original stroke icons in a 24-unit coordinate system.
use super::{tokens as t, Message};
use iced::{
    widget::canvas::{self, Path, Stroke},
    Color, Element, Point, Rectangle, Size,
};
#[derive(Clone, Copy)]
pub(super) enum Icon {
    Home,
    Monitor,
    Keyboard,
    Mouse,
    Clipboard,
    Audio,
    Chart,
    Settings,
    Plus,
    Full,
    Network,
    Minimize,
    Maximize,
    Restore,
    Close,
    Back,
    Next,
}
pub(super) fn icon(i: Icon, c: Color) -> Element<'static, Message> {
    canvas::Canvas::new(Glyph(i, c, canvas::Cache::new()))
        .width(t::ICON_SIZE)
        .height(t::ICON_SIZE)
        .into()
}
struct Glyph(Icon, Color, canvas::Cache);
impl canvas::Program<Message> for Glyph {
    type State = ();
    fn draw(
        &self,
        _: &(),
        renderer: &iced::Renderer,
        _: &iced::Theme,
        bounds: Rectangle,
        _: iced::mouse::Cursor,
    ) -> Vec<canvas::Geometry> {
        vec![self.2.draw(renderer, bounds.size(), |f| {
            f.scale(bounds.width / 24.);
            let stroke = Stroke::default()
                .with_color(self.1)
                .with_width(t::ICON_STROKE)
                .with_line_cap(canvas::LineCap::Round)
                .with_line_join(canvas::LineJoin::Round);
            let mut draw = |path| f.stroke(&path, stroke);
            let rect = |x, y, w, h, r: f32| {
                Path::rounded_rectangle(Point::new(x, y), Size::new(w, h), r.into())
            };
            let circle = |x, y, r| Path::circle(Point::new(x, y), r);
            let line = |pts: &[(f32, f32)]| {
                Path::new(|p| {
                    p.move_to(Point::new(pts[0].0, pts[0].1));
                    for &(x, y) in &pts[1..] {
                        p.line_to(Point::new(x, y));
                    }
                })
            };
            match self.0 {
                Icon::Monitor => {
                    draw(rect(2., 3., 20., 14., 2.));
                    draw(line(&[(12., 17.), (12., 21.)]));
                    draw(line(&[(8., 21.), (16., 21.)]));
                }
                Icon::Keyboard => {
                    draw(rect(1., 5., 22., 14., 2.));
                    for y in [9., 12.] {
                        for x in [5., 8.5, 12., 15.5, 19.] {
                            draw(line(&[(x, y), (x + 0.1, y)]));
                        }
                    }
                    draw(line(&[(8., 15.5), (16., 15.5)]));
                }
                Icon::Mouse => {
                    draw(rect(5., 2., 14., 20., 7.));
                    draw(line(&[(12., 6.), (12., 10.)]));
                }
                Icon::Clipboard => {
                    draw(rect(4., 4., 16., 18., 2.));
                    draw(rect(9., 2., 6., 4., 1.));
                    for y in [11., 15.] {
                        draw(line(&[(8., y), (16., y)]));
                    }
                }
                Icon::Home => draw(line(&[
                    (3., 10.),
                    (12., 2.),
                    (21., 10.),
                    (21., 21.),
                    (15., 21.),
                    (15., 14.),
                    (9., 14.),
                    (9., 21.),
                    (3., 21.),
                    (3., 10.),
                ])),
                Icon::Chart => draw(line(&[
                    (1., 13.),
                    (6., 13.),
                    (10., 3.),
                    (14., 21.),
                    (18., 10.),
                    (20., 13.),
                    (23., 13.),
                ])),
                Icon::Network => {
                    for i in 0..4 {
                        let x = 4. + 5. * i as f32;
                        draw(line(&[(x, 20.), (x, 17. - 4. * i as f32)]));
                    }
                }
                Icon::Settings => {
                    draw(circle(12., 12., 7.5));
                    draw(circle(12., 12., 3.));
                    for i in 0..8 {
                        let (x, y) = (i as f32 * std::f32::consts::FRAC_PI_4).sin_cos();
                        draw(line(&[
                            (12. + 8. * x, 12. + 8. * y),
                            (12. + 10. * x, 12. + 10. * y),
                        ]));
                    }
                }
                Icon::Audio => {
                    draw(line(&[
                        (2., 9.),
                        (6., 9.),
                        (12., 4.),
                        (12., 20.),
                        (6., 15.),
                        (2., 15.),
                        (2., 9.),
                    ]));
                    draw(line(&[(16., 9.), (22., 15.)]));
                    draw(line(&[(22., 9.), (16., 15.)]));
                }
                Icon::Plus => {
                    draw(line(&[(4., 12.), (20., 12.)]));
                    draw(line(&[(12., 4.), (12., 20.)]));
                }
                Icon::Full => {
                    for x in [3., 21.] {
                        for y in [3., 21.] {
                            draw(line(&[((12. + x) / 2., y), (x, y), (x, (12. + y) / 2.)]));
                        }
                    }
                }
                Icon::Minimize => draw(line(&[(5., 12.), (19., 12.)])),
                Icon::Maximize => draw(line(&[
                    (5., 5.),
                    (19., 5.),
                    (19., 19.),
                    (5., 19.),
                    (5., 5.),
                ])),
                Icon::Restore => {
                    draw(line(&[
                        (4., 8.),
                        (16., 8.),
                        (16., 20.),
                        (4., 20.),
                        (4., 8.),
                    ]));
                    draw(line(&[
                        (8., 8.),
                        (8., 4.),
                        (20., 4.),
                        (20., 16.),
                        (16., 16.),
                    ]));
                }
                Icon::Close => {
                    draw(line(&[(5., 5.), (19., 19.)]));
                    draw(line(&[(19., 5.), (5., 19.)]));
                }
                Icon::Back => draw(line(&[(15., 6.), (9., 12.), (15., 18.)])),
                Icon::Next => draw(line(&[(9., 6.), (15., 12.), (9., 18.)])),
            }
        })]
    }
}
