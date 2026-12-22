// Modified by Longbridge for gpui-fast.
//! Sends the window one `MouseExited` when the pointer leaves it, as macOS and Wayland do, so
//! hover styles, tooltips and hover cards clear.
//!
//! Upstream only clears `hovered` on `WM_MOUSELEAVE` and `WM_NCMOUSELEAVE`. Those messages end
//! `TrackMouseEvent`'s tracking, which covers either the client area or the non-client area
//! (title bar, caption buttons, resize border), so a move between the two inside the window
//! ends one tracking just like leaving the window does. A leave is the pointer leaving the
//! window only when the window is no longer under the pointer; otherwise the tracking is armed
//! again for the area the pointer is in now, and the window stays hovered. Over one of the
//! window's popups the pointer is still in the window too.
//!
//! While a button is held the window has capture, and Windows posts the leave only once the
//! capture is released, so a drag out of the window gets its `MouseExited` on release, as on
//! macOS. The capture goes with the last button's release, not the first: pressing and
//! releasing another button during a drag would otherwise end it there.
//!
//! Where the pointer is comes from the leave message itself (`GetMessagePos`), not from where it
//! is by the time the message is handled: a leave handled late, after the pointer went on over
//! one of the window's popups and off it again, would otherwise be an exit too, besides the
//! popup's own.

use std::{cell::Cell, rc::Rc};

use gpui::{FileDropEvent, MouseButton, NavigationDirection, PlatformInput};
use gpui_util::ResultExt;
use windows::Win32::{
    Foundation::{HWND, LPARAM, POINT, WPARAM},
    UI::{
        Controls::{HOVER_DEFAULT, WM_MOUSELEAVE},
        Input::KeyboardAndMouse::{
            GetCapture, GetKeyState, ReleaseCapture, TME_LEAVE, TME_NONCLIENT, TRACKMOUSEEVENT,
            TRACKMOUSEEVENT_FLAGS, TrackMouseEvent, VIRTUAL_KEY, VK_LBUTTON, VK_MBUTTON,
            VK_RBUTTON, VK_XBUTTON1, VK_XBUTTON2,
        },
        WindowsAndMessaging::{
            GetMessagePos, HTCLIENT, SendMessageW, WM_NCHITTEST, WindowFromPoint,
        },
    },
};

use crate::{WindowsWindowInner, logical_point};

/// The part of the window a `TrackMouseEvent` tracking covers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Area {
    Client,
    NonClient,
}

/// What a leave message means.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Leave {
    /// The pointer moved to the window's other area: track that one instead.
    Moved(Area),
    /// The pointer left the window: send `MouseExited`.
    Exited,
    /// Nothing to send: the window was not hovered, or Windows ended the tracking of the area
    /// the pointer is still in. Upstream's handler clears `hovered`, and the next move message
    /// arms the tracking again.
    Ignore,
}

/// `left` is the area whose tracking ended, `now` the area under the pointer, or `None` when
/// the pointer is over another window.
fn classify(hovered: bool, left: Area, now: Option<Area>) -> Leave {
    match now {
        _ if !hovered => Leave::Ignore,
        None => Leave::Exited,
        // Arming the tracking of the area that just ended would make Windows post the leave
        // again at once, so this never loops.
        Some(now) if now == left => Leave::Ignore,
        Some(now) => Leave::Moved(now),
    }
}

/// Handles `WM_MOUSELEAVE` and `WM_NCMOUSELEAVE` in place of upstream's
/// `handle_mouse_leave_msg`, which still runs whenever the window stops being hovered.
pub(crate) fn handle_mouse_leave(
    window: &WindowsWindowInner,
    hwnd: HWND,
    msg: u32,
) -> Option<isize> {
    let cursor = message_point();
    // On one of the window's popups the pointer is still in the window: upstream's handler keeps
    // it hovered (`fast::popup_host::mouse_left`, which reads the same point), and the popup
    // sends `MouseExited` when the pointer leaves it.
    if crate::fast::popup_host::popup_at(hwnd, cursor).is_some() {
        return window.handle_mouse_leave_msg(hwnd);
    }
    let left = if msg == WM_MOUSELEAVE {
        Area::Client
    } else {
        Area::NonClient
    };
    let now = area_under_pointer(hwnd, cursor);
    let leave = classify(window.state.hovered.get(), left, now);
    if matches!(leave, Leave::Moved(Area::NonClient) | Leave::Exited) {
        note_left_client_area(window, hwnd, cursor);
    }
    match leave {
        Leave::Moved(area) => {
            log::debug!("pointer moved from the {left:?} area to the {area:?} area");
            track(
                hwnd,
                match area {
                    Area::Client => TME_LEAVE,
                    Area::NonClient => TME_LEAVE | TME_NONCLIENT,
                },
            );
            Some(0)
        }
        // Upstream's handler sends the `MouseExited` itself now.
        Leave::Exited | Leave::Ignore => window.handle_mouse_leave_msg(hwnd),
    }
}

/// Records where the pointer left the client area as the last position of a mouse move.
///
/// Upstream's `WM_MOUSEMOVE` handler drops a move without a button held to where the last
/// one went, as a synthetic move from a repaint, and only that handler records the position.
/// Without this, coming back into the client area at the pixel it left from would be dropped,
/// and nothing under the pointer would show as hovered until it moved again.
fn note_left_client_area(window: &WindowsWindowInner, hwnd: HWND, mut cursor: POINT) {
    crate::fast::teardown::to_client(&window.state.fast_teardown, hwnd, &mut cursor);
    let position = logical_point(
        cursor.x as f32,
        cursor.y as f32,
        window.state.scale_factor.get(),
    );
    window.state.mouse_position.set(position);
}

/// The area of `hwnd` at `cursor`, or `None` when another window is there, a child window of
/// `hwnd` included: `hwnd` gets no mouse messages there.
fn area_under_pointer(hwnd: HWND, cursor: POINT) -> Option<Area> {
    if unsafe { WindowFromPoint(cursor) } != hwnd {
        return None;
    }
    let lparam = LPARAM(((cursor.y as u16 as isize) << 16) | cursor.x as u16 as isize);
    let hit = unsafe { SendMessageW(hwnd, WM_NCHITTEST, Some(WPARAM(0)), Some(lparam)) };
    Some(if hit.0 == HTCLIENT as isize {
        Area::Client
    } else {
        Area::NonClient
    })
}

/// Where the pointer was when the message being handled was posted, on the screen.
pub(crate) fn message_point() -> POINT {
    let at = unsafe { GetMessagePos() };
    POINT {
        x: (at & 0xFFFF) as u16 as i16 as i32,
        y: (at >> 16) as u16 as i16 as i32,
    }
}

/// Arms `TrackMouseEvent`'s leave tracking of `hwnd` with `flags`.
pub(crate) fn track(hwnd: HWND, flags: TRACKMOUSEEVENT_FLAGS) {
    unsafe {
        TrackMouseEvent(&mut TRACKMOUSEEVENT {
            cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
            dwFlags: flags,
            hwndTrack: hwnd,
            dwHoverTime: HOVER_DEFAULT,
        })
    }
    .log_err();
}

/// Windows can take a press away from its window without sending the
/// button-up. Remember which presses belonged to this window, including
/// those whose eventual release must no longer count as a click.
#[derive(Default)]
pub(crate) struct MouseCapture {
    held: Cell<u8>,
    cancelled: Cell<u8>,
    in_ole: Cell<bool>,
    pending: Cell<Option<Cancellation>>,
}

#[derive(Clone, Copy)]
enum Cancellation {
    Internal,
    QueuedPromotion,
}

fn button_bit(button: MouseButton) -> u8 {
    match button {
        MouseButton::Left => 1,
        MouseButton::Right => 2,
        MouseButton::Middle => 4,
        MouseButton::Navigate(NavigationDirection::Back) => 8,
        MouseButton::Navigate(NavigationDirection::Forward) => 16,
    }
}

impl MouseCapture {
    pub(crate) fn new_press(&self, button: MouseButton) {
        self.cancelled
            .update(|buttons| buttons & !button_bit(button));
    }

    pub(crate) fn press(&self, button: MouseButton) {
        self.new_press(button);
        self.held.update(|buttons| buttons | button_bit(button));
    }

    pub(crate) fn cancelled(&self, button: MouseButton) -> bool {
        self.cancelled.get() & button_bit(button) != 0
    }

    pub(crate) fn release(&self, button: MouseButton) -> bool {
        self.held.update(|buttons| buttons & !button_bit(button));
        let deliver = !self.cancelled(button);
        self.cancelled
            .update(|buttons| buttons & !button_bit(button));
        deliver
    }

    /// Both DoDragDrop and SHDoDragDrop take the capture and consume the
    /// release. Their existing Ended callback owns completion in that case.
    pub(crate) fn during_ole<T>(&self, run: impl FnOnce() -> T) -> T {
        let previous = self.in_ole.replace(true);
        let result = run();
        self.in_ole.set(previous);
        result
    }

    fn lost(&self, cancel_queued_promotion: impl FnOnce() -> bool) -> bool {
        let held = self.held.take();
        if held == 0 {
            return false;
        }
        self.cancelled.update(|buttons| buttons | held);
        if self.in_ole.get() {
            return false;
        }
        self.pending.set(Some(if cancel_queued_promotion() {
            Cancellation::QueuedPromotion
        } else {
            Cancellation::Internal
        }));
        true
    }

    fn take_cancellation(&self) -> Option<FileDropEvent> {
        self.pending.take().map(|cancel| match cancel {
            Cancellation::Internal => FileDropEvent::Exited,
            Cancellation::QueuedPromotion => FileDropEvent::Ended,
        })
    }
}

/// ReleaseCapture sends WM_CAPTURECHANGED synchronously. Retire the
/// button first, keeping capture while another button remains down.
pub(crate) fn release_capture(
    window: &WindowsWindowInner,
    hwnd: HWND,
    button: MouseButton,
) -> bool {
    let capture = &window.state.mouse_capture;
    // A cancelled button may be the final one up after a different
    // press retook this HWND's capture. Still release it in that case.
    let deliver = capture.release(button);
    if pressed_button().is_none() && unsafe { GetCapture() } == hwnd {
        unsafe { ReleaseCapture() }.log_err();
    }
    deliver
}

/// A nested message loop can take capture during input or a draw. The
/// foreground executor waits for the app borrow to end. A new pointer
/// event can get there first and must flush the same cancellation once.
pub(crate) fn capture_lost(window: &Rc<WindowsWindowInner>) {
    if !window
        .state
        .mouse_capture
        .lost(|| window.state.pending_external_drag.take().is_some())
    {
        return;
    }
    window.state.click_state.current_count.set(0);
    if !flush_cancellation(window) {
        let weak = Rc::downgrade(window);
        window
            .executor
            .spawn(async move {
                if let Some(window) = weak.upgrade() {
                    flush_cancellation(&window);
                }
            })
            .detach();
    }
}

pub(crate) fn flush_cancellation(window: &WindowsWindowInner) -> bool {
    let capture = &window.state.mouse_capture;
    if capture.pending.get().is_none() {
        return true;
    }
    if gpui::app_is_borrowed() {
        return false;
    }
    let Some(mut input) = window.state.callbacks.input.take() else {
        return false;
    };
    if let Some(event) = capture.take_cancellation() {
        input(PlatformInput::FileDrop(event));
    }
    window.state.callbacks.input.set(Some(input));
    true
}

/// The button held as of the message being handled, the first of left, right, middle, back
/// and forward.
fn pressed_button() -> Option<MouseButton> {
    first_pressed(|key| unsafe { GetKeyState(key.0 as i32) } < 0)
}

fn first_pressed(pressed: impl Fn(VIRTUAL_KEY) -> bool) -> Option<MouseButton> {
    [
        (VK_LBUTTON, MouseButton::Left),
        (VK_RBUTTON, MouseButton::Right),
        (VK_MBUTTON, MouseButton::Middle),
        (
            VK_XBUTTON1,
            MouseButton::Navigate(NavigationDirection::Back),
        ),
        (
            VK_XBUTTON2,
            MouseButton::Navigate(NavigationDirection::Forward),
        ),
    ]
    .into_iter()
    .find_map(|(key, button)| pressed(key).then_some(button))
}

#[cfg(test)]
mod tests {
    use super::{Area, Leave, MouseCapture, classify, first_pressed};
    use gpui::FileDropEvent;
    use gpui::MouseButton;
    use windows::Win32::UI::Input::KeyboardAndMouse::{VK_LBUTTON, VK_RBUTTON};

    #[test]
    fn a_leave_with_another_window_under_the_pointer_exits() {
        assert_eq!(classify(true, Area::Client, None), Leave::Exited);
        assert_eq!(classify(true, Area::NonClient, None), Leave::Exited);
    }

    #[test]
    fn a_move_between_client_and_non_client_areas_stays_in_the_window() {
        assert_eq!(
            classify(true, Area::Client, Some(Area::NonClient)),
            Leave::Moved(Area::NonClient)
        );
        assert_eq!(
            classify(true, Area::NonClient, Some(Area::Client)),
            Leave::Moved(Area::Client)
        );
    }

    #[test]
    fn a_second_leave_or_one_for_the_current_area_sends_nothing() {
        assert_eq!(classify(false, Area::Client, None), Leave::Ignore);
        assert_eq!(
            classify(false, Area::NonClient, Some(Area::Client)),
            Leave::Ignore
        );
        assert_eq!(
            classify(true, Area::Client, Some(Area::Client)),
            Leave::Ignore
        );
    }

    #[test]
    fn normal_release_disarms_the_synchronous_capture_change() {
        let capture = MouseCapture::default();
        capture.press(MouseButton::Left);
        capture.press(MouseButton::Right);
        assert!(capture.release(MouseButton::Right));
        assert!(capture.release(MouseButton::Left));
        assert!(!capture.lost(|| false));
        assert!(capture.take_cancellation().is_none());
    }

    #[test]
    fn a_stolen_capture_cancels_once_and_rejects_only_stale_input() {
        let capture = MouseCapture::default();
        capture.press(MouseButton::Left);
        capture.press(MouseButton::Right);
        assert!(capture.release(MouseButton::Right));
        assert!(capture.lost(|| false));
        // WM_CANCELMODE can also produce WM_CAPTURECHANGED.
        assert!(!capture.lost(|| false));
        assert!(capture.cancelled(MouseButton::Left));
        assert!(!capture.cancelled(MouseButton::Right));
        assert!(!capture.release(MouseButton::Left));
        assert!(matches!(
            capture.take_cancellation(),
            Some(FileDropEvent::Exited)
        ));
        capture.press(MouseButton::Left);
        assert!(
            capture.take_cancellation().is_none(),
            "a late task has nothing to cancel"
        );
        assert!(capture.release(MouseButton::Left));
    }

    #[test]
    fn retaking_capture_does_not_turn_the_previous_press_into_a_click() {
        let capture = MouseCapture::default();
        capture.press(MouseButton::Left);
        assert!(capture.lost(|| false));
        capture.take_cancellation();
        capture.press(MouseButton::Right);
        assert!(capture.release(MouseButton::Right));
        assert!(!capture.release(MouseButton::Left));
        assert!(!capture.lost(|| false));
    }

    #[test]
    fn ole_owns_the_release_only_during_its_modal_loop() {
        let capture = MouseCapture::default();
        capture.press(MouseButton::Left);
        capture.during_ole(|| assert!(!capture.lost(|| false)));
        assert!(capture.take_cancellation().is_none());
        // The loop consumed the release. A new gesture is independent.
        capture.press(MouseButton::Left);
        assert!(!capture.cancelled(MouseButton::Left));
        assert!(capture.lost(|| true));
        assert!(matches!(
            capture.take_cancellation(),
            Some(FileDropEvent::Ended)
        ));
    }

    #[test]
    fn the_capture_stays_while_another_button_is_held() {
        // A drag with the left button, the right one pressed and released on the way: as the
        // right one's release is handled, the left one is still held.
        assert_eq!(
            first_pressed(|key| key == VK_LBUTTON),
            Some(MouseButton::Left)
        );
        assert_eq!(
            first_pressed(|key| key == VK_RBUTTON),
            Some(MouseButton::Right)
        );
        assert_eq!(first_pressed(|_| false), None);
    }
}
