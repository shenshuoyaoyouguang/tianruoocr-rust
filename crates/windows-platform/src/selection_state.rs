use super::ScreenBounds;
use tianruo_core::Point;
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Phase {
    Arming,
    Ready,
    Dragging,
    Draining,
    Finished,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Button {
    Left,
    Right,
    Middle,
    X1,
    X2,
}
impl Button {
    pub(super) fn bit(self) -> u8 {
        1 << self as u8
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Input {
    Move(Point),
    Down(Button, Point),
    Up(Button, Point),
    Wheel,
    Cancel,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct SelectionRect {
    pub origin: Point,
    pub width: u32,
    pub height: u32,
}
#[derive(Default)]
pub(crate) struct Decision {
    pub consume: bool,
    pub redraw: bool,
    pub hide: bool,
}
pub(crate) struct SelectionState {
    phase: Phase,
    bounds: ScreenBounds,
    initially_held: u8,
    consumed: u8,
    anchor: Option<Point>,
    pointer: Point,
    candidate: Option<SelectionRect>,
}
impl SelectionState {
    pub(crate) fn new(bounds: ScreenBounds, initially_held: u8) -> Self {
        Self {
            phase: if initially_held == 0 {
                Phase::Ready
            } else {
                Phase::Arming
            },
            bounds,
            initially_held,
            consumed: 0,
            anchor: None,
            pointer: Point::default(),
            candidate: None,
        }
    }
    pub(crate) fn phase(&self) -> Phase {
        self.phase
    }
    pub(crate) fn result(&self) -> Option<SelectionRect> {
        self.candidate
    }
    #[cfg(windows)]
    pub(crate) fn outline(&self) -> Option<SelectionRect> {
        if self.phase != Phase::Dragging {
            return None;
        }
        drag_rect(self.bounds, self.anchor?, self.pointer, 1)
    }
    pub(crate) fn step(&mut self, input: Input) -> Decision {
        let mut d = Decision::default();
        if input == Input::Cancel {
            self.candidate = None;
            self.phase = Phase::Draining;
            d.hide = true;
        } else {
            match input {
                Input::Move(p) => {
                    self.pointer = p;
                    d.redraw = self.phase == Phase::Dragging;
                }
                Input::Wheel => d.consume = self.phase != Phase::Finished,
                Input::Down(button, p) => {
                    if self.phase == Phase::Finished {
                        return d;
                    }
                    let bit = button.bit();
                    if self.initially_held & bit != 0 {
                        return d;
                    }
                    self.consumed |= bit;
                    d.consume = true;
                    if button == Button::Right {
                        self.candidate = None;
                        self.phase = Phase::Draining;
                        d.hide = true;
                    } else if button == Button::Left && self.phase == Phase::Ready {
                        self.anchor = Some(p);
                        self.pointer = p;
                        self.phase = Phase::Dragging;
                        d.redraw = true;
                    }
                }
                Input::Up(button, p) => {
                    let bit = button.bit();
                    if self.initially_held & bit != 0 {
                        self.initially_held &= !bit;
                        if self.initially_held == 0 && self.phase == Phase::Arming {
                            self.phase = Phase::Ready;
                        }
                        return d;
                    }
                    d.consume = self.consumed & bit != 0;
                    self.consumed &= !bit;
                    if button == Button::Left && self.phase == Phase::Dragging && d.consume {
                        self.pointer = p;
                        self.candidate =
                            self.anchor.and_then(|a| selection_rect(self.bounds, a, p));
                        self.phase = Phase::Draining;
                        d.hide = true;
                    }
                }
                Input::Cancel => {}
            }
        }
        if self.phase == Phase::Draining && self.consumed == 0 {
            self.phase = Phase::Finished;
        }
        d
    }
}
pub(crate) fn selection_rect(bounds: ScreenBounds, a: Point, b: Point) -> Option<SelectionRect> {
    drag_rect(bounds, a, b, 4)
}
fn drag_rect(bounds: ScreenBounds, a: Point, b: Point, min: u32) -> Option<SelectionRect> {
    if bounds.width <= 0 || bounds.height <= 0 {
        return None;
    }
    let left = i64::from(bounds.origin.x);
    let top = i64::from(bounds.origin.y);
    let right = left + i64::from(bounds.width);
    let bottom = top + i64::from(bounds.height);
    let ax = i64::from(a.x).clamp(left, right);
    let ay = i64::from(a.y).clamp(top, bottom);
    let bx = i64::from(b.x).clamp(left, right);
    let by = i64::from(b.y).clamp(top, bottom);
    let width = u32::try_from((ax - bx).abs()).ok()?;
    let height = u32::try_from((ay - by).abs()).ok()?;
    if width < min || height < min {
        return None;
    }
    Some(SelectionRect {
        origin: Point {
            x: i32::try_from(ax.min(bx)).ok()?,
            y: i32::try_from(ay.min(by)).ok()?,
        },
        width,
        height,
    })
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn reverse_drag_with_negative_origin_has_physical_coordinates() {
        let bounds = ScreenBounds {
            origin: Point { x: -1920, y: -200 },
            width: 3840,
            height: 1280,
        };
        let rect =
            selection_rect(bounds, Point { x: 100, y: 80 }, Point { x: -200, y: -100 }).unwrap();
        assert_eq!(rect.origin, Point { x: -200, y: -100 });
        assert_eq!((rect.width, rect.height), (300, 180));
    }
    fn bounds() -> ScreenBounds {
        ScreenBounds {
            origin: Point::default(),
            width: 800,
            height: 600,
        }
    }
    fn p(x: i32, y: i32) -> Point {
        Point { x, y }
    }
    #[test]
    fn three_pixels_cancel_but_four_pixels_select() {
        assert!(selection_rect(bounds(), p(0, 0), p(3, 40)).is_none());
        assert_eq!(
            selection_rect(bounds(), p(0, 0), p(4, 4)).map(|r| (r.width, r.height)),
            Some((4, 4))
        );
    }
    #[test]
    fn cancellation_hides_now_and_consumes_the_owed_release() {
        let mut state = SelectionState::new(bounds(), 0);
        assert!(state.step(Input::Down(Button::Left, p(20, 20))).consume);
        assert!(!state.step(Input::Move(p(80, 60))).consume);
        assert!(state.step(Input::Cancel).hide);
        assert_eq!(state.phase(), Phase::Draining);
        assert!(state.result().is_none());
        assert!(state.step(Input::Up(Button::Left, p(80, 60))).consume);
        assert_eq!(state.phase(), Phase::Finished);
        assert!(state.result().is_none());
    }
    #[test]
    fn out_of_bounds_endpoints_clamp_before_normalizing() {
        let r = selection_rect(bounds(), p(-5000, -5000), p(5000, 5000)).unwrap();
        assert_eq!(r.origin, p(0, 0));
        assert_eq!((r.width, r.height), (800, 600));
    }
    #[test]
    fn extreme_coordinates_do_not_overflow() {
        let b = ScreenBounds {
            origin: p(i32::MIN, i32::MIN),
            width: i32::MAX,
            height: i32::MAX,
        };
        let r = selection_rect(b, p(i32::MIN, i32::MIN), p(i32::MAX, i32::MAX)).unwrap();
        assert_eq!(r.origin, b.origin);
        assert_eq!(r.width, i32::MAX as u32);
    }
    #[test]
    fn initially_held_release_is_forwarded_before_ready() {
        let mut s = SelectionState::new(bounds(), 1);
        assert_eq!(s.phase(), Phase::Arming);
        assert!(!s.step(Input::Up(Button::Left, p(5, 5))).consume);
        assert_eq!(s.phase(), Phase::Ready);
        assert!(s.step(Input::Down(Button::Left, p(5, 5))).consume);
        assert_eq!(s.phase(), Phase::Dragging);
        assert!(s.result().is_none());
    }
    #[test]
    fn right_cancel_drains_both_left_and_right() {
        let mut s = SelectionState::new(bounds(), 0);
        s.step(Input::Down(Button::Left, p(5, 5)));
        assert!(s.step(Input::Down(Button::Right, p(6, 6))).consume);
        assert_eq!(s.phase(), Phase::Draining);
        assert!(s.step(Input::Up(Button::Left, p(50, 50))).consume);
        assert_eq!(s.phase(), Phase::Draining);
        assert!(s.step(Input::Up(Button::Right, p(50, 50))).consume);
        assert_eq!(s.phase(), Phase::Finished);
        assert!(s.result().is_none());
    }
    #[test]
    fn wheel_and_extra_buttons_are_swallowed() {
        for button in [
            Button::Left,
            Button::Right,
            Button::Middle,
            Button::X1,
            Button::X2,
        ] {
            let mut s = SelectionState::new(bounds(), 0);
            assert!(s.step(Input::Down(button, p(5, 5))).consume);
            assert!(s.step(Input::Wheel).consume);
            assert!(s.step(Input::Wheel).consume);
            assert!(!s.step(Input::Move(p(20, 20))).consume);
            assert!(s.step(Input::Up(button, p(20, 20))).consume);
            s.step(Input::Cancel);
            assert_eq!(s.phase(), Phase::Finished);
            assert!(s.result().is_none());
        }
    }
    #[test]
    fn cancel_after_candidate_clears_result() {
        let mut s = SelectionState::new(bounds(), 0);
        s.step(Input::Down(Button::Left, p(5, 5)));
        s.step(Input::Down(Button::Middle, p(5, 5)));
        s.step(Input::Up(Button::Left, p(50, 50)));
        assert_eq!(s.phase(), Phase::Draining);
        assert!(s.result().is_some());
        s.step(Input::Cancel);
        assert!(s.result().is_none());
        assert!(s.step(Input::Up(Button::Middle, p(50, 50))).consume);
        assert_eq!(s.phase(), Phase::Finished);
        assert!(s.result().is_none());
    }
    #[test]
    fn minimum_selection_is_same_in_reverse() {
        assert_eq!(
            selection_rect(bounds(), p(0, 0), p(4, 4)),
            selection_rect(bounds(), p(4, 4), p(0, 0))
        );
    }
}
