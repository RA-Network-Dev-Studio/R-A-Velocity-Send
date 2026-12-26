//! A text field with selection, clipboard and input method support. GPUI ships
//! none. Lines wrap, so it serves both the message composer and short fields.

use gpui::{
    App, Bounds, ClipboardItem, Context, CursorStyle, Element, ElementId, ElementInputHandler,
    Entity, EntityInputHandler, EventEmitter, FocusHandle, Focusable, GlobalElementId,
    InspectorElementId, KeyBinding, LayoutId, MouseButton, MouseDownEvent, MouseMoveEvent,
    MouseUpEvent, Pixels, Point, ScrollHandle, SharedString, Style, TextAlign, TextRun,
    UTF16Selection, UnderlineStyle, Window, WrappedLine, actions, div, fill, point, prelude::*, px,
    relative, size,
};
use std::ops::Range;
use unicode_segmentation::UnicodeSegmentation as _;

/// Far more than a message needs, and still quick to lay out.
const MAX_LEN: usize = 100_000;
const MAX_HEIGHT: f32 = 160.;
const CONTEXT: &str = "TextInput";

actions!(
    text_input,
    [
        Backspace,
        Delete,
        Left,
        Right,
        Up,
        Down,
        SelectLeft,
        SelectRight,
        SelectUp,
        SelectDown,
        SelectAll,
        Home,
        End,
        Copy,
        Cut,
        Paste,
        Enter,
        Newline
    ]
);

/// Command on macOS, Control elsewhere.
macro_rules! shortcut {
    ($key:literal) => {
        if cfg!(target_os = "macos") {
            concat!("cmd-", $key)
        } else {
            concat!("ctrl-", $key)
        }
    };
}
pub fn bind_keys(cx: &mut App) {
    let c = Some(CONTEXT);
    cx.bind_keys([
        KeyBinding::new("backspace", Backspace, c),
        KeyBinding::new("delete", Delete, c),
        KeyBinding::new("left", Left, c),
        KeyBinding::new("right", Right, c),
        KeyBinding::new("up", Up, c),
        KeyBinding::new("down", Down, c),
        KeyBinding::new("shift-left", SelectLeft, c),
        KeyBinding::new("shift-right", SelectRight, c),
        KeyBinding::new("shift-up", SelectUp, c),
        KeyBinding::new("shift-down", SelectDown, c),
        KeyBinding::new(shortcut!("a"), SelectAll, c),
        KeyBinding::new("home", Home, c),
        KeyBinding::new("end", End, c),
        KeyBinding::new(shortcut!("c"), Copy, c),
        KeyBinding::new(shortcut!("x"), Cut, c),
        KeyBinding::new(shortcut!("v"), Paste, c),
        KeyBinding::new("enter", Enter, c),
        KeyBinding::new("shift-enter", Newline, c),
    ]);
}

/// Enter was pressed.
pub struct Submit;

pub struct TextInput {
    focus: FocusHandle,
    text: String,
    placeholder: SharedString,
    multiline: bool,
    /// Lines are aligned to the right.
    rtl: bool,
    /// Byte offsets.
    selection: Range<usize>,
    reversed: bool,
    /// What an input method is still composing.
    marked: Option<Range<usize>>,
    /// One per line of `text`, from the last paint.
    lines: Vec<WrappedLine>,
    bounds: Option<Bounds<Pixels>>,
    line_height: Pixels,
    selecting: bool,
    scroll: ScrollHandle,
    /// Scroll to the cursor at the next paint.
    reveal: bool,
}

impl EventEmitter<Submit> for TextInput {}

impl Focusable for TextInput {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl TextInput {
    /// The hint shown while the field is empty; it follows the language.
    pub fn set_placeholder(&mut self, placeholder: &'static str, cx: &mut Context<Self>) {
        if self.placeholder.as_ref() != placeholder {
            self.placeholder = placeholder.into();
            cx.notify();
        }
    }

    pub fn set_rtl(&mut self, rtl: bool, cx: &mut Context<Self>) {
        if self.rtl != rtl {
            self.rtl = rtl;
            cx.notify();
        }
    }

    /// How far right alignment moves one visual row of `line`.
    fn shift(&self, line: &WrappedLine, row: usize) -> Pixels {
        let Some(bounds) = self.bounds.filter(|_| self.rtl) else {
            return px(0.);
        };
        let layout = &line.unwrapped_layout;
        // Where a wrap starts in the unwrapped line.
        let wrap = |index: usize| {
            line.wrap_boundaries
                .get(index)
                .map(|b| layout.runs[b.run_ix].glyphs[b.glyph_ix].position.x)
        };
        let start = row.checked_sub(1).and_then(wrap).unwrap_or_default();
        let end = wrap(row).unwrap_or(layout.width);
        bounds.size.width - (end - start)
    }

    /// The same, for the row at height `y` of the whole text.
    fn shift_at(&self, y: Pixels) -> Pixels {
        let mut top = px(0.);
        for line in &self.lines {
            let height = line.size(self.line_height).height;
            if y < top + height {
                return self.shift(line, ((y - top) / self.line_height) as usize);
            }
            top += height;
        }
        px(0.)
    }

    pub fn new(placeholder: &'static str, multiline: bool, cx: &mut Context<Self>) -> Self {
        Self {
            focus: cx.focus_handle(),
            text: String::new(),
            placeholder: placeholder.into(),
            multiline,
            rtl: false,
            selection: 0..0,
            reversed: false,
            marked: None,
            lines: Vec::new(),
            bounds: None,
            line_height: px(20.),
            selecting: false,
            scroll: ScrollHandle::new(),
            reveal: false,
        }
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    pub fn set_text(&mut self, text: &str, cx: &mut Context<Self>) {
        self.clear(cx);
        self.insert(text, cx);
    }

    pub fn clear(&mut self, cx: &mut Context<Self>) {
        self.text.clear();
        self.marked = None;
        self.move_to(0, cx);
    }

    fn cursor(&self) -> usize {
        if self.reversed {
            self.selection.start
        } else {
            self.selection.end
        }
    }

    fn move_to(&mut self, offset: usize, cx: &mut Context<Self>) {
        self.selection = offset..offset;
        self.reversed = false;
        self.reveal = true;
        cx.notify();
    }

    fn select_to(&mut self, offset: usize, cx: &mut Context<Self>) {
        let anchor = if self.reversed {
            self.selection.end
        } else {
            self.selection.start
        };
        self.reversed = offset < anchor;
        self.selection = anchor.min(offset)..anchor.max(offset);
        self.reveal = true;
        cx.notify();
    }

    fn previous(&self, offset: usize) -> usize {
        self.text[..offset]
            .grapheme_indices(true)
            .next_back()
            .map_or(0, |(index, _)| index)
    }

    fn next(&self, offset: usize) -> usize {
        self.text[offset..]
            .graphemes(true)
            .next()
            .map_or(self.text.len(), |g| offset + g.len())
    }

    /// Where `offset` is drawn, relative to the top left of the text.
    fn position(&self, offset: usize) -> Point<Pixels> {
        let mut start = 0;
        let mut top = px(0.);
        for line in &self.lines {
            let end = start + line.len();
            if offset <= end {
                let at = line.position_for_index(offset - start, self.line_height);
                let at = at.unwrap_or_default();
                let row = (at.y / self.line_height).round() as usize;
                return point(at.x + self.shift(line, row), at.y + top);
            }
            start = end + 1;
            top += line.size(self.line_height).height;
        }
        point(px(0.), top)
    }

    /// The offset closest to a point relative to the top left of the text.
    fn offset_at(&self, position: Point<Pixels>) -> usize {
        if self.text.is_empty() || position.y < px(0.) {
            return 0;
        }
        let mut start = 0;
        let mut top = px(0.);
        for line in &self.lines {
            let height = line.size(self.line_height).height;
            if position.y < top + height {
                let y = position.y - top;
                let row = (y / self.line_height) as usize;
                let local = point(position.x - self.shift(line, row), y);
                let (Ok(index) | Err(index)) =
                    line.closest_index_for_position(local, self.line_height);
                let mut offset = (start + index).min(self.text.len());
                // The layout may be one edit behind.
                while !self.text.is_char_boundary(offset) {
                    offset -= 1;
                }
                return offset;
            }
            start += line.len() + 1;
            top += height;
        }
        self.text.len()
    }

    fn offset_for_mouse(&self, position: Point<Pixels>) -> usize {
        self.bounds
            .map_or(0, |b| self.offset_at(position - b.origin))
    }

    /// The offset one visual row above or below the cursor.
    fn vertical(&self, rows: f32) -> usize {
        let at = self.position(self.cursor());
        let y = at.y + self.line_height * (rows + 0.5);
        self.offset_at(point(at.x, y))
    }

    fn replace(&mut self, range: Range<usize>, new: &str, cx: &mut Context<Self>) -> usize {
        let new = if self.multiline {
            new.replace("\r\n", "\n").replace('\r', "\n")
        } else {
            new.replace(['\r', '\n'], " ")
        };
        let mut room = MAX_LEN
            .saturating_sub(self.text.len() - range.len())
            .min(new.len());
        while !new.is_char_boundary(room) {
            room -= 1;
        }
        self.text.replace_range(range.clone(), &new[..room]);
        self.move_to(range.start + room, cx);
        room
    }

    fn insert(&mut self, new: &str, cx: &mut Context<Self>) {
        let range = self.marked.take().unwrap_or(self.selection.clone());
        self.replace(range, new, cx);
    }

    fn backspace(&mut self, _: &Backspace, _: &mut Window, cx: &mut Context<Self>) {
        if self.selection.is_empty() {
            self.select_to(self.previous(self.cursor()), cx);
        }
        self.insert("", cx);
    }

    fn delete(&mut self, _: &Delete, _: &mut Window, cx: &mut Context<Self>) {
        if self.selection.is_empty() {
            self.select_to(self.next(self.cursor()), cx);
        }
        self.insert("", cx);
    }

    fn left(&mut self, _: &Left, _: &mut Window, cx: &mut Context<Self>) {
        let to = if self.selection.is_empty() {
            self.previous(self.cursor())
        } else {
            self.selection.start
        };
        self.move_to(to, cx);
    }

    fn right(&mut self, _: &Right, _: &mut Window, cx: &mut Context<Self>) {
        let to = if self.selection.is_empty() {
            self.next(self.cursor())
        } else {
            self.selection.end
        };
        self.move_to(to, cx);
    }

    fn copy(&mut self, _: &Copy, _: &mut Window, cx: &mut Context<Self>) {
        if !self.selection.is_empty() {
            let text = self.text[self.selection.clone()].to_string();
            cx.write_to_clipboard(ClipboardItem::new_string(text));
        }
    }

    fn cut(&mut self, _: &Cut, window: &mut Window, cx: &mut Context<Self>) {
        self.copy(&Copy, window, cx);
        if !self.selection.is_empty() {
            self.insert("", cx);
        }
    }

    fn paste(&mut self, _: &Paste, _: &mut Window, cx: &mut Context<Self>) {
        if let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) {
            self.insert(&text, cx);
        }
    }

    fn mouse_down(&mut self, event: &MouseDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        self.selecting = true;
        let offset = self.offset_for_mouse(event.position);
        if event.modifiers.shift {
            self.select_to(offset, cx);
        } else {
            self.move_to(offset, cx);
        }
    }

    fn mouse_up(&mut self, _: &MouseUpEvent, _: &mut Window, _: &mut Context<Self>) {
        self.selecting = false;
    }

    fn mouse_move(&mut self, event: &MouseMoveEvent, _: &mut Window, cx: &mut Context<Self>) {
        if self.selecting {
            self.select_to(self.offset_for_mouse(event.position), cx);
        }
    }

    // Input methods count in UTF-16.
    fn to_utf16(&self, offset: usize) -> usize {
        self.text[..offset].encode_utf16().count()
    }

    fn range_to_utf16(&self, range: &Range<usize>) -> Range<usize> {
        self.to_utf16(range.start)..self.to_utf16(range.end)
    }

    fn range_from_utf16(&self, range: &Range<usize>) -> Range<usize> {
        let offset = |target: usize| {
            let mut units = 0;
            for (index, c) in self.text.char_indices() {
                if units >= target {
                    return index;
                }
                units += c.len_utf16();
            }
            self.text.len()
        };
        offset(range.start)..offset(range.end)
    }
}

impl EntityInputHandler for TextInput {
    fn text_for_range(
        &mut self,
        range: Range<usize>,
        actual: &mut Option<Range<usize>>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<String> {
        let range = self.range_from_utf16(&range);
        actual.replace(self.range_to_utf16(&range));
        Some(self.text[range].to_string())
    }

    fn selected_text_range(
        &mut self,
        _: bool,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        Some(UTF16Selection {
            range: self.range_to_utf16(&self.selection),
            reversed: self.reversed,
        })
    }

    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        self.marked.as_ref().map(|r| self.range_to_utf16(r))
    }

    fn unmark_text(&mut self, _: &mut Window, _: &mut Context<Self>) {
        self.marked = None;
    }

    fn replace_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(range) = range {
            self.marked = Some(self.range_from_utf16(&range));
        }
        self.insert(text, cx);
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        selected: Option<Range<usize>>,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let range = range
            .map(|r| self.range_from_utf16(&r))
            .or(self.marked.clone())
            .unwrap_or(self.selection.clone());
        let start = range.start;
        let length = self.replace(range, text, cx);
        self.marked = (length > 0).then(|| start..start + length);
        if let Some(selected) = selected {
            let base = self.to_utf16(start);
            self.selection = self.range_from_utf16(&(base + selected.start..base + selected.end));
        }
    }

    fn bounds_for_range(
        &mut self,
        range: Range<usize>,
        bounds: Bounds<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        let range = self.range_from_utf16(&range);
        let start = self.position(range.start);
        let end = self.position(range.end);
        Some(Bounds::from_corners(
            bounds.origin + start,
            bounds.origin + point(end.x, end.y + self.line_height),
        ))
    }

    fn character_index_for_point(
        &mut self,
        position: Point<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<usize> {
        Some(self.to_utf16(self.offset_for_mouse(position)))
    }
}

impl Render for TextInput {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .id("text-input")
            .key_context(CONTEXT)
            .track_focus(&self.focus)
            .w_full()
            .max_h(px(MAX_HEIGHT))
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .cursor(CursorStyle::IBeam)
            .text_sm()
            .line_height(px(20.))
            .on_action(cx.listener(Self::backspace))
            .on_action(cx.listener(Self::delete))
            .on_action(cx.listener(Self::left))
            .on_action(cx.listener(Self::right))
            .on_action(cx.listener(|this, _: &Up, _, cx| this.move_to(this.vertical(-1.), cx)))
            .on_action(cx.listener(|this, _: &Down, _, cx| this.move_to(this.vertical(1.), cx)))
            .on_action(cx.listener(|this, _: &SelectLeft, _, cx| {
                this.select_to(this.previous(this.cursor()), cx)
            }))
            .on_action(cx.listener(|this, _: &SelectRight, _, cx| {
                this.select_to(this.next(this.cursor()), cx)
            }))
            .on_action(
                cx.listener(|this, _: &SelectUp, _, cx| this.select_to(this.vertical(-1.), cx)),
            )
            .on_action(
                cx.listener(|this, _: &SelectDown, _, cx| this.select_to(this.vertical(1.), cx)),
            )
            .on_action(cx.listener(|this, _: &SelectAll, _, cx| {
                this.move_to(0, cx);
                this.select_to(this.text.len(), cx);
            }))
            .on_action(cx.listener(|this, _: &Home, _, cx| {
                let start = this.text[..this.cursor()].rfind('\n').map_or(0, |i| i + 1);
                this.move_to(start, cx);
            }))
            .on_action(cx.listener(|this, _: &End, _, cx| {
                let cursor = this.cursor();
                let end = this.text[cursor..].find('\n').map(|i| cursor + i);
                this.move_to(end.unwrap_or(this.text.len()), cx);
            }))
            .on_action(cx.listener(Self::copy))
            .on_action(cx.listener(Self::cut))
            .on_action(cx.listener(Self::paste))
            .on_action(cx.listener(|this, _: &Enter, _, cx| {
                // While composing, Enter belongs to the input method.
                if this.marked.is_none() {
                    cx.emit(Submit);
                }
            }))
            .on_action(cx.listener(|this, _: &Newline, _, cx| {
                if this.multiline {
                    this.insert("\n", cx);
                }
            }))
            .on_mouse_down(MouseButton::Left, cx.listener(Self::mouse_down))
            .on_mouse_up(MouseButton::Left, cx.listener(Self::mouse_up))
            .on_mouse_up_out(MouseButton::Left, cx.listener(Self::mouse_up))
            .on_mouse_move(cx.listener(Self::mouse_move))
            .child(TextElement(cx.entity()))
    }
}

/// Lays out and paints the text, the selection and the cursor.
struct TextElement(Entity<TextInput>);

fn shape(input: &TextInput, width: Option<Pixels>, window: &mut Window) -> Vec<WrappedLine> {
    let style = window.text_style();
    let mut color = style.color;
    let text: SharedString = if input.text.is_empty() {
        color.a *= 0.5;
        input.placeholder.clone()
    } else {
        input.text.clone().into()
    };
    let run = TextRun {
        len: text.len(),
        font: style.font(),
        color,
        background_color: None,
        underline: None,
        strikethrough: None,
    };
    let runs = match &input.marked {
        Some(marked) => {
            let underline = UnderlineStyle {
                thickness: px(1.),
                color: Some(color),
                wavy: false,
            };
            let part = |len, underline| TextRun {
                len,
                underline,
                ..run.clone()
            };
            vec![
                part(marked.start, None),
                part(marked.len(), Some(underline)),
                part(text.len() - marked.end, None),
            ]
        }
        None => vec![run],
    };
    let font_size = style.font_size.to_pixels(window.rem_size());
    window
        .text_system()
        .shape_text(text, font_size, &runs, width, None)
        .map(|lines| lines.into_vec())
        .unwrap_or_default()
}

impl Element for TextElement {
    type RequestLayoutState = ();
    type PrepaintState = Vec<WrappedLine>;

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        _: &mut App,
    ) -> (LayoutId, ()) {
        let mut style = Style::default();
        style.size.width = relative(1.).into();
        let input = self.0.clone();
        let line_height = window.line_height();
        let text_style = window.text_style();
        let layout = window.request_measured_layout(style, move |known, available, window, cx| {
            let width = known.width.or(match available.width {
                gpui::AvailableSpace::Definite(width) => Some(width),
                _ => None,
            });
            // Measured outside the parent's text style, so restore it.
            let refinement = gpui::TextStyleRefinement {
                color: Some(text_style.color),
                font_family: Some(text_style.font_family.clone()),
                font_size: Some(text_style.font_size),
                ..Default::default()
            };
            let lines = window.with_text_style(Some(refinement), |window| {
                shape(input.read(cx), width, window)
            });
            let height = lines
                .iter()
                .map(|l| l.size(line_height).height)
                .fold(px(0.), |a, b| a + b);
            size(width.unwrap_or_default(), height.max(line_height))
        });
        (layout, ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) -> Vec<WrappedLine> {
        shape(self.0.read(cx), Some(bounds.size.width), window)
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        lines: &mut Vec<WrappedLine>,
        window: &mut Window,
        cx: &mut App,
    ) {
        let focus = self.0.read(cx).focus.clone();
        window.handle_input(&focus, ElementInputHandler::new(bounds, self.0.clone()), cx);
        let line_height = window.line_height();
        let lines = std::mem::take(lines);
        self.0.update(cx, |input, _| {
            input.lines = lines;
            input.bounds = Some(bounds);
            input.line_height = line_height;
        });
        let input = self.0.read(cx);
        let color = window.text_style().color;

        if !input.selection.is_empty() {
            let mut shade = color;
            shade.a = 0.2;
            let start = input.position(input.selection.start);
            let end = input.position(input.selection.end);
            let mut row = start.y;
            // One rectangle for each visual row.
            while row <= end.y {
                let left = if row == start.y {
                    start.x
                } else {
                    input.shift_at(row)
                };
                let right = if row == end.y {
                    end.x
                } else {
                    bounds.size.width
                };
                window.paint_quad(fill(
                    Bounds::from_corners(
                        bounds.origin + point(left, row),
                        bounds.origin + point(right, row + line_height),
                    ),
                    shade,
                ));
                row += line_height;
            }
        }

        let mut cursor = if !input.text.is_empty() {
            input.position(input.cursor())
        } else if input.rtl {
            point(bounds.size.width, px(0.))
        } else {
            point(px(0.), px(0.))
        };
        // At the right edge it would be clipped.
        cursor.x = cursor.x.min(bounds.size.width - px(1.5));
        if focus.is_focused(window) && input.selection.is_empty() {
            window.paint_quad(fill(
                Bounds::new(bounds.origin + cursor, size(px(1.5), line_height)),
                color,
            ));
        }

        // The placeholder is shaped too, so it is painted the same way.
        let reveal = input.reveal.then(|| input.scroll.clone());
        // Taken out while painting, which needs `cx` mutably.
        let lines = self
            .0
            .update(cx, |input, _| std::mem::take(&mut input.lines));
        let align = if self.0.read(cx).rtl {
            TextAlign::Right
        } else {
            TextAlign::Left
        };
        let mut origin = bounds.origin;
        for line in &lines {
            if let Err(error) = line.paint(origin, line_height, align, Some(bounds), window, cx) {
                tracing::warn!("cannot paint text: {error}");
            }
            origin.y += line.size(line_height).height;
        }
        self.0.update(cx, |input, _| input.lines = lines);

        if let Some(scroll) = reveal {
            let view = scroll.bounds();
            let top = bounds.top() + cursor.y;
            let shift = if top < view.top() {
                view.top() - top
            } else if top + line_height > view.bottom() {
                view.bottom() - top - line_height
            } else {
                px(0.)
            };
            if shift != px(0.) {
                scroll.set_offset(scroll.offset() + point(px(0.), shift));
                window.refresh();
            }
            self.0.update(cx, |input, _| input.reveal = false);
        }
    }
}
