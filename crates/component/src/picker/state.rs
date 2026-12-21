use gpui::{App, AppContext as _, Context, Entity, EventEmitter, FocusHandle, Focusable, Window};

use crate::{
    actions::SelectUp,
    list::{ListDelegate, ListState},
};

/// Events a [`PickerState`] emits.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PickerEvent {
    /// The picker opened, however that happened: a trigger click, a key on
    /// the trigger, or [`PickerState::open`]. The query and the keyboard
    /// cursor are already cleared; reload or refilter rows here.
    Open,
}

/// The state behind a [`Picker`](super::Picker): its [`ListState`] and its
/// open flag.
///
/// Every open clears the List's query (when searchable) and its keyboard
/// cursor, then emits [`PickerEvent::Open`].
///
/// The keyboard cursor runs on from the rows into the footer's commands: ↓
/// on the last row is the first command, ↓ on the last command the first row
/// again, and ↑ the other way. The cursor is on a row or on a command, never
/// both.
///
/// A host rendered inside a cached view must observe the `PickerState` (or
/// forward its notifications), because a close made from code changes only the
/// state entity.
pub struct PickerState<D: ListDelegate> {
    list: Entity<ListState<D>>,
    searchable: bool,
    open: bool,
    /// The footer command under the keyboard cursor.
    footer_cursor: Option<usize>,
}

impl<D: ListDelegate> PickerState<D> {
    pub fn new(delegate: D, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let list = cx.new(|cx| ListState::new(delegate, window, cx));
        // A row that takes the cursor (a typed query, a press) takes it from
        // the footer.
        cx.observe(&list, |this: &mut Self, list, cx| {
            if this.footer_cursor.is_some() && list.read(cx).selected_index().is_some() {
                this.footer_cursor = None;
                cx.notify();
            }
        })
        .detach();
        Self {
            list,
            searchable: false,
            open: false,
            footer_cursor: None,
        }
    }

    /// Turns on the List's own query field, drawn at the top of the picker.
    /// Default `false`.
    pub fn searchable(mut self, searchable: bool, cx: &mut App) -> Self {
        self.searchable = searchable;
        self.list
            .update(cx, |list, cx| list.set_searchable(searchable, cx));
        self
    }

    /// The List state, for the owner's delegate work.
    pub fn list(&self) -> &Entity<ListState<D>> {
        &self.list
    }

    pub fn is_open(&self) -> bool {
        self.open
    }

    pub(super) fn is_searchable(&self) -> bool {
        self.searchable
    }

    /// The footer command under the keyboard cursor, if the cursor is in the
    /// footer.
    pub(super) fn footer_cursor(&self, cx: &App) -> Option<usize> {
        self.footer_cursor
            .filter(|_| self.list.read(cx).selected_index().is_none())
    }

    /// ↓ (`down`) or ↑ in a picker whose footer has `commands` commands. The
    /// cursor goes through the rows, then the commands, and round again.
    pub(super) fn move_cursor(
        &mut self,
        down: bool,
        commands: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if commands == 0 {
            return;
        }
        let on_command = self.footer_cursor(cx).filter(|ix| *ix < commands);
        let on_row = self.list.read(cx).selected_index().is_some();
        // Within the footer.
        let within = match (on_command, down) {
            (Some(ix), true) if ix + 1 < commands => Some(ix + 1),
            (Some(ix), false) if ix > 0 => Some(ix - 1),
            _ => None,
        };
        if within.is_none() {
            self.list.update(cx, |list, cx| match (down, on_row) {
                // Below the last row is the footer; below the last command,
                // the first row (the list has no cursor row then).
                (true, _) => list.select_next_or_none(window, cx),
                // Above the first row is the footer.
                (false, true) => list.select_prev_or_none(window, cx),
                // Above the first command is the last row; a fresh picker's
                // first ↑ is the last command.
                (false, false) if on_command.is_some() => {
                    list.on_action_select_prev(&SelectUp, window, cx)
                }
                (false, false) => {}
            });
        }
        let left_the_rows = self.list.read(cx).selected_index().is_none();
        self.footer_cursor =
            within.or_else(|| left_the_rows.then_some(if down { 0 } else { commands - 1 }));
        cx.notify();
    }

    /// Opens from code, with the same reset and [`PickerEvent::Open`] as a
    /// trigger click.
    ///
    /// The List (or its query field) takes focus on the next frame through
    /// the popover's tracked handle, which also records where focus was, so
    /// a close returns focus to where it was before the open.
    pub fn open(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.set_open(true, window, cx);
    }

    /// Closes from code. The popover's closing frame restores the focus it
    /// had before opening.
    pub fn close(&mut self, cx: &mut Context<Self>) {
        self.write_open(false, cx);
    }

    /// Closes because the list just emptied and its trigger is about to
    /// disappear without a closing frame, so the popover cannot restore focus
    /// itself. Focuses `focus` when given; otherwise focus is left where it is.
    pub fn close_emptied(
        &mut self,
        focus: Option<&FocusHandle>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.close(cx);
        if let Some(focus) = focus {
            focus.focus(window, cx);
        }
    }

    /// The popover's own open changes (both ways) and [`open`](Self::open)
    /// land here. The flag goes through [`write_open`](Self::write_open), the
    /// one writer of `open`, so a redundant write is ignored and one open
    /// emits one [`PickerEvent::Open`].
    pub(super) fn set_open(&mut self, open: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self.write_open(open, cx) && open {
            let searchable = self.searchable;
            self.list.update(cx, |list, cx| {
                // `set_query` starts a search, so the delegate refilters to
                // every row, and the search moves the cursor to the first row;
                // the cursor is cleared after it.
                if searchable {
                    list.set_query("", window, cx);
                }
                list.set_selected_index(None, window, cx);
            });
            cx.emit(PickerEvent::Open);
        }
    }

    /// The one writer of the open flag. Skips a redundant write, notifies,
    /// and returns whether the value changed.
    fn write_open(&mut self, open: bool, cx: &mut Context<Self>) -> bool {
        if self.open == open {
            return false;
        }
        self.open = open;
        self.footer_cursor = None;
        cx.notify();
        true
    }
}

impl<D: ListDelegate> EventEmitter<PickerEvent> for PickerState<D> {}

/// The List's focus handle (its query field's when searchable). The
/// [`Picker`](super::Picker) gives it to the popover, so ↑/↓/Enter/Escape
/// reach the List.
impl<D: ListDelegate> Focusable for PickerState<D> {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.list.read(cx).focus_handle(cx)
    }
}
