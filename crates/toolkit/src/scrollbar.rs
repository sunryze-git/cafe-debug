//! A scrollbar over the right edge of a scrollable area: the thumb shows where the visible part is and how
//! much of the content it is, and can be dragged. GPUI has none; this one reads the area's scroll handle.

use std::cell::Cell;
use std::rc::Rc;

use gpui::{
    App, Bounds, DispatchPhase, HitboxBehavior, Hsla, IntoElement, MouseButton, MouseDownEvent,
    MouseMoveEvent, MouseUpEvent, Pixels, Point, ScrollHandle, Styled, UniformListScrollHandle,
    canvas, fill, point, px, size,
};

use crate::theme;

/// The strip along the edge that takes the pointer
const STRIP_WIDTH: f32 = 16.;
const THUMB_WIDTH: f32 = 6.;
const THUMB_WIDTH_HOVERED: f32 = 10.;
const THUMB_MARGIN: f32 = 3.;
const MIN_THUMB_HEIGHT: f32 = 28.;
const THUMB_OPACITY: f32 = 0.35;
const THUMB_OPACITY_HOVERED: f32 = 0.7;

/// What a scrollbar follows
#[derive(Clone)]
pub enum Scrolled {
    /// A div with `overflow_y_scroll` and `track_scroll`
    Area(ScrollHandle),
    /// A `uniform_list` with `track_scroll`
    List(UniformListScrollHandle),
}

/// Vertical extent of the content and of the part of it in view
#[derive(Debug, Clone, Copy)]
struct Extent {
    viewport: Pixels,
    content: Pixels,
    /// How far the content has moved up
    scrolled: Pixels,
}

impl Extent {
    fn scrollable(self) -> Pixels {
        (self.content - self.viewport).max(px(0.))
    }
}

impl Scrolled {
    fn extent(&self) -> Option<Extent> {
        match self {
            Scrolled::Area(handle) => Some(Extent {
                viewport: handle.bounds().size.height,
                content: handle.bounds().size.height + handle.max_offset().height,
                scrolled: -handle.offset().y,
            }),
            Scrolled::List(handle) => {
                let state = handle.0.borrow();
                let size = state.last_item_size?;
                Some(Extent {
                    viewport: size.item.height,
                    content: size.contents.height,
                    scrolled: -state.base_handle.offset().y,
                })
            }
        }
    }

    fn scroll_to(&self, scrolled: Pixels) {
        let handle = match self {
            Scrolled::Area(handle) => handle.clone(),
            Scrolled::List(handle) => handle.0.borrow().base_handle.clone(),
        };
        handle.set_offset(point(handle.offset().x, -scrolled));
    }
}

/// Where the thumb sits in a track
#[derive(Debug, Clone, Copy, PartialEq)]
struct Thumb {
    top: Pixels,
    height: Pixels,
}

impl Thumb {
    fn of(extent: Extent, track: Pixels) -> Thumb {
        let height = (track * (extent.viewport / extent.content))
            .max(px(MIN_THUMB_HEIGHT))
            .min(track);
        let travel = track - height;
        let top = if extent.scrollable() > px(0.) {
            travel * (extent.scrolled / extent.scrollable()).clamp(0., 1.)
        } else {
            px(0.)
        };

        Thumb { top, height }
    }
}

/// How far the content has moved when the thumb's top is at `thumb_top` in the track
fn scrolled_for(extent: Extent, track: Pixels, thumb_top: Pixels) -> Pixels {
    let travel = track - Thumb::of(extent, track).height;
    if travel <= px(0.) {
        return px(0.);
    }
    extent.scrollable() * (thumb_top / travel).clamp(0., 1.)
}

type DragHandler = Rc<dyn Fn(&mut App)>;

#[derive(Clone)]
pub struct Scrollbar {
    scrolled: Scrolled,
    /// While dragged: how far below the thumb's top the pointer took hold of it
    grip: Rc<Cell<Option<Pixels>>>,
    hovered: Rc<Cell<bool>>,
    on_drag: Option<DragHandler>,
}

impl Scrollbar {
    pub fn new(scrolled: Scrolled) -> Scrollbar {
        Scrollbar {
            scrolled,
            grip: Rc::default(),
            hovered: Rc::default(),
            on_drag: None,
        }
    }

    /// Called when the thumb is taken hold of
    pub fn on_drag(mut self, handler: impl Fn(&mut App) + 'static) -> Scrollbar {
        self.on_drag = Some(Rc::new(handler));
        self
    }

    /// The scrollbar as a child of a `relative` container that holds the scrollable area, after it
    pub fn element(&self) -> impl IntoElement {
        let (scrolled, grip, hovered, on_drag) = (
            self.scrolled.clone(),
            self.grip.clone(),
            self.hovered.clone(),
            self.on_drag.clone(),
        );

        canvas(
            |bounds, window, _| window.insert_hitbox(bounds, HitboxBehavior::Normal),
            move |bounds, hitbox, window, _| {
                let extent = scrolled
                    .extent()
                    .filter(|extent| extent.scrollable() > px(1.));
                let Some(extent) = extent else {
                    grip.set(None);
                    return;
                };

                let track_top = bounds.top() + px(THUMB_MARGIN);
                let track = bounds.size.height - px(2. * THUMB_MARGIN);
                let thumb = Thumb::of(extent, track);
                let lit = hitbox.is_hovered(window) || grip.get().is_some();
                let width = px(if lit {
                    THUMB_WIDTH_HOVERED
                } else {
                    THUMB_WIDTH
                });

                let color = Hsla::from(theme::muted()).opacity(if lit {
                    THUMB_OPACITY_HOVERED
                } else {
                    THUMB_OPACITY
                });

                window.paint_quad(
                    fill(
                        Bounds::new(
                            point(
                                bounds.right() - px(THUMB_MARGIN) - width,
                                track_top + thumb.top,
                            ),
                            size(width, thumb.height),
                        ),
                        color,
                    )
                    .corner_radii(width / 2.),
                );

                let drag_to = {
                    let (scrolled, grip) = (scrolled.clone(), grip.clone());
                    move |pointer: Point<Pixels>| {
                        let Some(extent) = scrolled.extent() else {
                            return;
                        };
                        let Some(grip) = grip.get() else { return };
                        let thumb_top = pointer.y - track_top - grip;
                        scrolled.scroll_to(scrolled_for(extent, track, thumb_top));
                    }
                };

                window.on_mouse_event({
                    let (grip, hitbox, drag_to, on_drag) = (
                        grip.clone(),
                        hitbox.clone(),
                        drag_to.clone(),
                        on_drag.clone(),
                    );
                    move |event: &MouseDownEvent, phase, window, cx| {
                        if phase != DispatchPhase::Bubble
                            || event.button != MouseButton::Left
                            || !hitbox.is_hovered(window)
                        {
                            return;
                        }

                        let thumb_top = track_top + thumb.top;
                        let on_thumb = event.position.y >= thumb_top
                            && event.position.y <= thumb_top + thumb.height;
                        grip.set(Some(if on_thumb {
                            event.position.y - thumb_top
                        } else {
                            thumb.height / 2.
                        }));

                        if let Some(on_drag) = &on_drag {
                            on_drag(cx);
                        }

                        drag_to(event.position);
                        cx.stop_propagation();
                        window.refresh();
                    }
                });

                window.on_mouse_event({
                    let (grip, hovered, hitbox) = (grip.clone(), hovered.clone(), hitbox.clone());
                    move |event: &MouseMoveEvent, _, window, _| {
                        if grip.get().is_some() {
                            drag_to(event.position);
                            window.refresh();
                        } else if hitbox.is_hovered(window) != hovered.get() {
                            hovered.set(!hovered.get());
                            window.refresh();
                        }
                    }
                });

                window.on_mouse_event({
                    let grip = grip.clone();
                    move |_: &MouseUpEvent, _, window, _| {
                        if grip.take().is_some() {
                            window.refresh();
                        }
                    }
                });
            },
        )
        .absolute()
        .top_0()
        .bottom_0()
        .right_0()
        .w(px(STRIP_WIDTH))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn extent(viewport: f32, content: f32, scrolled: f32) -> Extent {
        Extent {
            viewport: px(viewport),
            content: px(content),
            scrolled: px(scrolled),
        }
    }

    #[test]
    fn the_thumb_is_the_share_of_the_content_in_view() {
        let thumb = Thumb::of(extent(100., 400., 0.), px(100.));
        assert_eq!(thumb.height, px(28.));
        let thumb = Thumb::of(extent(300., 400., 0.), px(300.));
        assert_eq!(thumb.height, px(225.));
        assert_eq!(thumb.top, px(0.));
    }

    #[test]
    fn the_thumb_reaches_the_end_of_the_track_at_the_end_of_the_content() {
        let thumb = Thumb::of(extent(300., 400., 100.), px(300.));
        assert_eq!(thumb.top + thumb.height, px(300.));
        let halfway = Thumb::of(extent(300., 400., 50.), px(300.));
        assert_eq!(halfway.top, px(37.5));
    }

    #[test]
    fn a_thumb_never_passes_the_track() {
        let thumb = Thumb::of(extent(300., 400., 900.), px(300.));
        assert_eq!(thumb.top + thumb.height, px(300.));
        let whole = Thumb::of(extent(300., 300., 0.), px(300.));
        assert_eq!(whole.height, px(300.));
    }

    #[test]
    fn dragging_the_thumb_moves_the_content_in_proportion() {
        let extent = extent(300., 400., 0.);
        let track = px(300.);
        let travel = track - Thumb::of(extent, track).height;
        assert_eq!(scrolled_for(extent, track, px(0.)), px(0.));
        assert_eq!(scrolled_for(extent, track, travel), px(100.));
        assert_eq!(scrolled_for(extent, track, travel / 2.), px(50.));
        assert_eq!(scrolled_for(extent, track, px(-20.)), px(0.));
        assert_eq!(scrolled_for(extent, track, px(900.)), px(100.));
    }
}
