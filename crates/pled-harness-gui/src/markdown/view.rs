//! Interactive GPUI `MarkdownView` entity with streaming prefix caching, cross-block
//! pointer selection, keyboard copy shortcuts, and right-click context menu events.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

use gpui::prelude::*;
use gpui::{
    AnyElement, App, Bounds, ClipboardItem, Context, CursorStyle, Element, ElementId, EventEmitter,
    FocusHandle, Focusable, GlobalElementId, Hitbox, HitboxBehavior, Hsla, InspectorElementId,
    KeyDownEvent, LayoutId, Length, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent,
    Pixels, Point, ScrollHandle, SharedString, Size, Style, WeakEntity, Window, div, px, relative,
};

use crate::theme::ActiveTheme as _;
use crate::widgets::code_block::FindHighlight;

use super::layout::{FrameBlockLayouts, HitTestResult};
use super::model::MarkdownDocument;
use super::path_links::PathLinks;
use super::render::{LinkClickCallback, RenderContext, render_document};
use super::selection::{DocRange, Selection, extract_markdown, extract_plain_text};

type ContextMenuCallback = Rc<dyn Fn(&SelectionContextMenuEvent, &mut Window, &mut App)>;

/// Payload emitted when the user right-clicks while a non-empty selection is active.
#[derive(Clone, Debug, PartialEq)]
pub struct SelectionContextMenuEvent {
    /// Selected content as plain text.
    pub text: String,
    /// Selected content as balanced markdown.
    pub markdown: String,
    /// Bounding box enclosing the visual selection in window coordinates (for popover anchoring).
    pub selection_bounds: Bounds<Pixels>,
    /// Pointer position of the right-click in window coordinates.
    pub position: Point<Pixels>,
}

/// Events emitted by [`MarkdownView`] through GPUI's [`EventEmitter`].
#[derive(Clone, Debug, PartialEq)]
pub enum MarkdownViewEvent {
    /// User right-clicked while holding a non-empty text selection.
    SelectionContextMenu(SelectionContextMenuEvent),
    /// User left-clicked a markdown link (emitted alongside opening or custom handling).
    LinkClicked(SharedString),
    /// A pointer drag selection started (`active`) or ended. A host that scrolls (the
    /// transcript) uses it to follow the pointer while it is dragged past the viewport edge.
    SelectionDrag { active: bool },
}

/// Interactive streaming markdown view entity.
///
/// Caches the parsed stable prefix of `source` (see [`MarkdownDocument`]), supports
/// cross-block mouse selection with double-click word / triple-click paragraph selection,
/// copies plain text (`Ctrl/Cmd+C`) or balanced markdown (`Ctrl/Cmd+Shift+C`), and emits
/// [`MarkdownViewEvent::SelectionContextMenu`] (plus an optional callback) on right-click
/// with an active selection.
pub struct MarkdownView {
    id: ElementId,
    doc: MarkdownDocument,
    streaming: bool,
    selection: Selection,
    focus_handle: FocusHandle,
    frame_layouts: Rc<RefCell<FrameBlockLayouts>>,
    code_x_scrolls: Rc<RefCell<HashMap<usize, ScrollHandle>>>,
    last_down_was_left: Rc<Cell<bool>>,
    text_color: Option<Hsla>,
    text_size: Option<Pixels>,
    line_height: Option<Pixels>,
    allow_unselected_context_menu: bool,
    on_context_menu: Option<ContextMenuCallback>,
    on_link_click: Option<LinkClickCallback>,
    /// Set by an owner that resolves paths (the transcript's answers): see
    /// [`super::path_links`].
    path_links: Option<Rc<PathLinks>>,
    /// Case-insensitive find highlight overlay (`None` when find is closed or query empty).
    find_highlight: Option<FindHighlight>,
}

impl EventEmitter<MarkdownViewEvent> for MarkdownView {}

impl Focusable for MarkdownView {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl MarkdownView {
    /// Creates a new `MarkdownView` initialized with `source` and default cache bounds.
    pub fn new(
        id: impl Into<ElementId>,
        source: impl Into<SharedString>,
        cx: &mut Context<Self>,
    ) -> Self {
        Self {
            id: id.into(),
            doc: MarkdownDocument::new(source),
            streaming: false,
            selection: Selection::default(),
            focus_handle: cx.focus_handle(),
            frame_layouts: Rc::new(RefCell::new(FrameBlockLayouts::default())),
            code_x_scrolls: Rc::new(RefCell::new(HashMap::new())),
            last_down_was_left: Rc::new(Cell::new(true)),
            text_color: None,
            text_size: None,
            line_height: None,
            allow_unselected_context_menu: false,
            on_context_menu: None,
            on_link_click: None,
            path_links: None,
            find_highlight: None,
        }
    }

    /// Creates a plain-text selectable view (used for user prompts and error notices) with
    /// selection, clipboard copy, and right-click context menu support.
    pub fn plain(
        id: impl Into<ElementId>,
        source: impl Into<SharedString>,
        cx: &mut Context<Self>,
    ) -> Self {
        Self {
            id: id.into(),
            doc: MarkdownDocument::new_plain(source),
            streaming: false,
            selection: Selection::default(),
            focus_handle: cx.focus_handle(),
            frame_layouts: Rc::new(RefCell::new(FrameBlockLayouts::default())),
            code_x_scrolls: Rc::new(RefCell::new(HashMap::new())),
            last_down_was_left: Rc::new(Cell::new(true)),
            text_color: None,
            text_size: None,
            line_height: None,
            allow_unselected_context_menu: true,
            on_context_menu: None,
            on_link_click: None,
            path_links: None,
            find_highlight: None,
        }
    }

    /// Creates a syntax-highlighted, selectable single-file source view with optional line
    /// numbers and full copy/context-menu support.
    pub fn code(
        id: impl Into<ElementId>,
        source: impl Into<SharedString>,
        lang_hint: Option<SharedString>,
        show_line_numbers: bool,
        start_line: usize,
        cx: &mut Context<Self>,
    ) -> Self {
        Self {
            id: id.into(),
            doc: MarkdownDocument::new_code(source, lang_hint, show_line_numbers, start_line),
            streaming: false,
            selection: Selection::default(),
            focus_handle: cx.focus_handle(),
            frame_layouts: Rc::new(RefCell::new(FrameBlockLayouts::default())),
            code_x_scrolls: Rc::new(RefCell::new(HashMap::new())),
            last_down_was_left: Rc::new(Cell::new(true)),
            text_color: None,
            text_size: None,
            line_height: None,
            allow_unselected_context_menu: true,
            on_context_menu: None,
            on_link_click: None,
            path_links: None,
            find_highlight: None,
        }
    }

    /// Controls whether right-clicking without an active selection opens the context menu for
    /// the whole document text.
    pub fn with_unselected_context_menu(mut self, allow: bool) -> Self {
        self.allow_unselected_context_menu = allow;
        self
    }

    /// Overrides the base text color.
    pub fn with_text_color(mut self, color: Hsla) -> Self {
        self.text_color = Some(color);
        self
    }

    /// Updates the base text color dynamically.
    pub fn set_text_color(&mut self, color: Option<Hsla>, cx: &mut Context<Self>) {
        if self.text_color != color {
            self.text_color = color;
            cx.notify();
        }
    }

    /// Overrides the base text size.
    pub fn with_text_size(mut self, size: Pixels) -> Self {
        self.text_size = Some(size);
        self
    }

    /// Overrides the base line height.
    pub fn with_line_height(mut self, line_height: Pixels) -> Self {
        self.line_height = Some(line_height);
        self
    }

    /// Creates a new `MarkdownView` with explicit stable-prefix cache bounds.
    pub fn with_cache_limits(
        id: impl Into<ElementId>,
        source: impl Into<SharedString>,
        max_cached_blocks: usize,
        max_cached_bytes: usize,
        cx: &mut Context<Self>,
    ) -> Self {
        Self {
            id: id.into(),
            doc: MarkdownDocument::with_cache_limits(source, max_cached_blocks, max_cached_bytes),
            streaming: false,
            selection: Selection::default(),
            focus_handle: cx.focus_handle(),
            frame_layouts: Rc::new(RefCell::new(FrameBlockLayouts::default())),
            code_x_scrolls: Rc::new(RefCell::new(HashMap::new())),
            last_down_was_left: Rc::new(Cell::new(true)),
            text_color: None,
            text_size: None,
            line_height: None,
            allow_unselected_context_menu: false,
            on_context_menu: None,
            on_link_click: None,
            path_links: None,
            find_highlight: None,
        }
    }

    /// Replaces the markdown text, keeping the cached stable prefix intact when growing.
    pub fn set_markdown(&mut self, source: impl Into<SharedString>, cx: &mut Context<Self>) {
        if self.doc.set_source(source) {
            let leaf_count = self.doc.leaf_count();
            self.code_x_scrolls
                .borrow_mut()
                .retain(|&ix, _| ix < leaf_count);
            self.selection.clamp_to_document(&self.doc);
            cx.notify();
        }
    }

    /// Appends a streaming delta onto the current markdown source.
    pub fn append_markdown(&mut self, delta: &str, cx: &mut Context<Self>) {
        if delta.is_empty() {
            return;
        }
        let mut combined = String::with_capacity(self.doc.source().len() + delta.len());
        combined.push_str(self.doc.source().as_ref());
        combined.push_str(delta);
        self.set_markdown(combined, cx);
    }

    /// Toggles streaming mode (renders a pulsing trailing caret when not inside an open code
    /// fence). Callers set it only while the answer streams in a live turn: the pulse
    /// requests frames for as long as it is on.
    /// Returns `true` when the mode changed.
    pub fn set_streaming(&mut self, streaming: bool, cx: &mut Context<Self>) -> bool {
        if self.streaming == streaming {
            return false;
        }
        self.streaming = streaming;
        cx.notify();
        true
    }

    /// Returns `true` while streaming mode is enabled.
    pub fn is_streaming(&self) -> bool {
        self.streaming
    }

    /// Raw markdown source string.
    pub fn source(&self) -> &SharedString {
        self.doc.source()
    }

    /// Underlying parsed [`MarkdownDocument`].
    pub fn document(&self) -> &MarkdownDocument {
        &self.doc
    }

    /// Returns `true` when a non-empty text selection is active.
    pub fn has_selection(&self) -> bool {
        !self.selection.is_empty()
    }

    /// Current normalized selection range in document coordinates, if non-empty.
    pub fn selection(&self) -> Option<DocRange> {
        self.selection.range()
    }

    /// Extracts the current selection as plain text, or `None` when nothing is selected.
    pub fn selected_text(&self) -> Option<String> {
        let range = self.selection.range()?;
        Some(extract_plain_text(&self.doc, range))
    }

    /// Extracts the current selection as balanced markdown, or `None` when nothing is selected.
    pub fn selected_markdown(&self) -> Option<String> {
        let range = self.selection.range()?;
        Some(extract_markdown(&self.doc, range))
    }

    /// Returns the window-space bounding box of the active selection from the last painted
    /// frame, useful for anchoring keyboard-invoked context menus (`Shift+F10` / Menu key).
    pub fn selected_bounds(&self) -> Option<Bounds<Pixels>> {
        let range = self.selection.range()?;
        self.frame_layouts.borrow().selection_bounds(range)
    }

    /// Clears the active text selection.
    pub fn clear_selection(&mut self, cx: &mut Context<Self>) {
        if !self.selection.is_empty() || self.selection.is_dragging() {
            let was_dragging = self.selection.is_dragging();
            self.selection.clear();
            if was_dragging {
                cx.emit(MarkdownViewEvent::SelectionDrag { active: false });
            }
            cx.notify();
        }
    }

    /// Selects all text in this markdown view.
    pub fn select_all(&mut self, cx: &mut Context<Self>) {
        self.selection.select_all(&self.doc);
        cx.notify();
    }

    /// Releases cached parsed blocks; they will be rebuilt lazily on the next render.
    pub fn clear_cache(&mut self, cx: &mut Context<Self>) {
        self.doc.clear_cache();
        self.code_x_scrolls.borrow_mut().clear();
        cx.notify();
    }

    /// Registers a callback invoked when the user right-clicks with an active selection.
    ///
    /// [`MarkdownViewEvent::SelectionContextMenu`] is emitted in addition to this callback.
    pub fn set_on_context_menu(
        &mut self,
        handler: impl Fn(&SelectionContextMenuEvent, &mut Window, &mut App) + 'static,
    ) {
        self.on_context_menu = Some(Rc::new(handler));
    }

    /// Turns paths that exist (`links`), `pled://` links to them and bare URLs in the text into
    /// links. `None` leaves the text as the markdown has it.
    pub fn set_path_links(&mut self, links: Option<Rc<PathLinks>>, cx: &mut Context<Self>) {
        if self.path_links != links {
            self.path_links = links;
            cx.notify();
        }
    }

    /// Updates case-insensitive find highlighting (`None` disables highlighting with zero cost).
    pub fn set_find_highlight(&mut self, highlight: Option<FindHighlight>, cx: &mut Context<Self>) {
        let next = highlight.filter(|h| !h.query.is_empty());
        let same = match (&self.find_highlight, &next) {
            (None, None) => true,
            (Some(a), Some(b)) => a.query == b.query && a.active_ordinal == b.active_ordinal,
            _ => false,
        };
        if !same {
            self.find_highlight = next;
            cx.notify();
        }
    }

    /// Active find highlight configuration, if any.
    pub fn find_highlight(&self) -> Option<&FindHighlight> {
        self.find_highlight.as_ref()
    }

    /// Runs `handler` when a markdown link is clicked. The view opens nothing itself: whoever
    /// listens to [`MarkdownViewEvent::LinkClicked`] (emitted in addition to this callback)
    /// decides what a link opens.
    pub fn set_on_link_click(&mut self, handler: impl Fn(&str, &mut Window, &mut App) + 'static) {
        self.on_link_click = Some(Rc::new(handler));
    }

    fn build_context_menu_event(
        &self,
        position: Point<Pixels>,
    ) -> Option<SelectionContextMenuEvent> {
        if let Some(range) = self.selection.range() {
            let text = extract_plain_text(&self.doc, range);
            if text.is_empty() {
                return None;
            }
            let markdown = if self.doc.is_plain_text() || self.doc.is_code() {
                String::new()
            } else {
                extract_markdown(&self.doc, range)
            };
            let selection_bounds = self
                .frame_layouts
                .borrow()
                .selection_bounds(range)
                .unwrap_or_else(|| Bounds::new(position, Size::default()));

            return Some(SelectionContextMenuEvent {
                text,
                markdown,
                selection_bounds,
                position,
            });
        }

        if self.allow_unselected_context_menu {
            let full = self.doc.source().as_ref();
            if !full.trim().is_empty() {
                return Some(SelectionContextMenuEvent {
                    text: full.to_owned(),
                    markdown: if self.doc.is_plain_text() || self.doc.is_code() {
                        String::new()
                    } else {
                        full.to_owned()
                    },
                    selection_bounds: Bounds::new(position, Size::default()),
                    position,
                });
            }
        }
        None
    }

    fn handle_key_down(
        &mut self,
        event: &KeyDownEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mods = &event.keystroke.modifiers;
        let key = event.keystroke.key.as_str();

        if key == "escape" && !mods.modified() {
            if self.has_selection() {
                self.clear_selection(cx);
                cx.stop_propagation();
            }
            return;
        }

        if mods.secondary(cx) && !mods.alt {
            match (key, mods.shift) {
                ("c", false) => {
                    if let Some(text) = self.selected_text() {
                        cx.write_to_clipboard(ClipboardItem::new_string(text));
                        cx.stop_propagation();
                    }
                }
                ("c", true) => {
                    if let Some(md) = self.selected_markdown() {
                        cx.write_to_clipboard(ClipboardItem::new_string(md));
                        cx.stop_propagation();
                    }
                }
                ("a", false) => {
                    self.select_all(cx);
                    cx.stop_propagation();
                }
                _ => {}
            }
        }
    }
}

impl Render for MarkdownView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.doc.ensure_parsed();
        self.frame_layouts.borrow_mut().clear();

        let weak_view = cx.weak_entity();
        let weak_for_sel = weak_view.clone();
        let has_selection_now: Rc<dyn Fn(&App) -> bool> = Rc::new(move |app: &App| {
            weak_for_sel
                .read_with(app, |view, _| view.has_selection())
                .unwrap_or(false)
        });

        let weak_for_link = weak_view.clone();
        let user_link_cb = self.on_link_click.clone();
        let on_link_click: LinkClickCallback =
            Rc::new(move |url: &str, window: &mut Window, app: &mut App| {
                let shared_url = SharedString::from(url.to_owned());
                let _ = weak_for_link.update(app, |_, cx| {
                    cx.emit(MarkdownViewEvent::LinkClicked(shared_url));
                });
                if let Some(cb) = &user_link_cb {
                    cb(url, window, app);
                }
            });

        let (fg, body_size, line_h, blocks, ui_font) = {
            let theme = cx.theme();
            let fg = self.text_color.unwrap_or(theme.fg);
            let body_size = self.text_size.unwrap_or(theme.font_sizes.fs_14);
            let line_h = self.line_height.unwrap_or(px(23.0));
            let find_cursor = self
                .find_highlight
                .as_ref()
                .map(|_| Rc::new(Cell::new(0usize)));
            let render_ctx = RenderContext {
                base_id: self.id.clone(),
                theme,
                selection: self.selection,
                frame_layouts: self.frame_layouts.clone(),
                code_x_scrolls: self.code_x_scrolls.clone(),
                last_down_was_left: self.last_down_was_left.clone(),
                has_selection_now,
                on_link_click: Some(on_link_click),
                path_links: self.path_links.clone(),
                find_highlight: self.find_highlight.as_ref(),
                find_cursor,
            };
            let blocks = render_document(&self.doc, self.streaming, &render_ctx);
            (fg, body_size, line_h, blocks, theme.fonts.ui.clone())
        };

        let content = div()
            .id(self.id.clone())
            .track_focus(&self.focus_handle)
            .on_key_down(cx.listener(Self::handle_key_down))
            .flex()
            .flex_col()
            .w_full()
            .min_w_0()
            .font_family(ui_font)
            .text_size(body_size)
            .line_height(line_h)
            .text_color(fg)
            .children(blocks)
            .into_any_element();

        MarkdownContainerElement {
            child: content,
            view: weak_view,
            frame_layouts: self.frame_layouts.clone(),
            last_down_was_left: self.last_down_was_left.clone(),
        }
    }
}

/// Outer container element handling cross-block mouse down/drag/up, outside-click
/// deselection, I-beam cursor, and right-click context menu dispatch.
struct MarkdownContainerElement {
    child: AnyElement,
    view: WeakEntity<MarkdownView>,
    frame_layouts: Rc<RefCell<FrameBlockLayouts>>,
    last_down_was_left: Rc<Cell<bool>>,
}

impl Element for MarkdownContainerElement {
    type RequestLayoutState = ();
    type PrepaintState = Hitbox;

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        let child_layout = self.child.request_layout(window, cx);
        let style = Style {
            size: Size {
                width: Length::Definite(relative(1.0)),
                height: Length::Auto,
            },
            min_size: Size {
                width: px(0.0).into(),
                height: Length::Auto,
            },
            ..Style::default()
        };
        let layout_id = window.request_layout(style, [child_layout], cx);
        (layout_id, ())
    }

    fn prepaint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _request_layout: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Hitbox {
        let hitbox = window.insert_hitbox(bounds, HitboxBehavior::Normal);
        self.child.prepaint(window, cx);
        hitbox
    }

    fn paint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        _bounds: Bounds<Pixels>,
        _request_layout: &mut Self::RequestLayoutState,
        hitbox: &mut Hitbox,
        window: &mut Window,
        cx: &mut App,
    ) {
        window.set_cursor_style(CursorStyle::IBeam, hitbox);
        install_selection_listeners(
            hitbox,
            &self.view,
            &self.frame_layouts,
            &self.last_down_was_left,
            window,
        );
        self.child.paint(window, cx);
        follow_pointer_while_dragging(&self.view, &self.frame_layouts, window, cx);
    }
}

/// A host that scrolls under a still pointer (drag autoscroll) moves the text, not the
/// pointer: re-resolve the selection head where the pointer is now. Repaints only when the
/// head actually moved, so a drag at rest costs nothing.
fn follow_pointer_while_dragging(
    view: &WeakEntity<MarkdownView>,
    frame_layouts: &Rc<RefCell<FrameBlockLayouts>>,
    window: &Window,
    cx: &mut App,
) {
    let dragging = view
        .read_with(cx, |md, _| md.selection.is_dragging())
        .unwrap_or(false);
    if !dragging {
        return;
    }
    let HitTestResult::Position(pos) = frame_layouts
        .borrow()
        .hit_test(window.mouse_position(), false)
    else {
        return;
    };
    let _ = view.update(cx, |md, cx| {
        let before = md.selection;
        md.selection.update_drag(pos, &md.doc);
        if md.selection != before {
            cx.notify();
        }
    });
}

fn install_selection_listeners(
    hitbox: &Hitbox,
    view: &WeakEntity<MarkdownView>,
    frame_layouts: &Rc<RefCell<FrameBlockLayouts>>,
    last_down_was_left: &Rc<Cell<bool>>,
    window: &mut Window,
) {
    // Mouse down: right-click context menu (Capture), outside-click clear (Capture),
    // and left-click selection start / double-click word / triple-click paragraph (Bubble).
    let down_hitbox = hitbox.clone();
    let down_view = view.clone();
    let down_layouts = frame_layouts.clone();
    let down_left_flag = last_down_was_left.clone();
    window.on_mouse_event(move |event: &MouseDownEvent, phase, window, cx| {
        if phase.capture() {
            down_left_flag.set(event.button == MouseButton::Left);

            if event.button == MouseButton::Left && !down_hitbox.is_hovered(window) {
                let _ = down_view.update(cx, |md, cx| {
                    if md.has_selection() || md.selection.is_dragging() {
                        md.clear_selection(cx);
                    }
                });
                return;
            }

            if event.button == MouseButton::Right && down_hitbox.is_hovered(window) {
                let menu_result = down_view
                    .update(cx, |md, cx| {
                        let payload = md.build_context_menu_event(event.position)?;
                        cx.emit(MarkdownViewEvent::SelectionContextMenu(payload.clone()));
                        Some((payload, md.on_context_menu.clone()))
                    })
                    .ok()
                    .flatten();

                if let Some((payload, callback)) = menu_result {
                    if let Some(cb) = callback {
                        cb(&payload, window, cx);
                    }
                    window.prevent_default();
                    cx.stop_propagation();
                }
            }
            return;
        }

        if phase.bubble() && event.button == MouseButton::Left && down_hitbox.is_hovered(window) {
            let HitTestResult::Position(pos) = down_layouts.borrow().hit_test(event.position, true)
            else {
                return;
            };

            let focus_handle = down_view
                .update(cx, |md, cx| {
                    match event.click_count {
                        1 if event.modifiers.shift => md.selection.extend_shift(pos),
                        1 => md.selection.start_char(pos),
                        2 => md.selection.start_word(pos, &md.doc),
                        3 => md.selection.start_line_or_paragraph(pos, &md.doc),
                        _ => md.selection.select_all(&md.doc),
                    }
                    if md.selection.is_dragging() {
                        cx.emit(MarkdownViewEvent::SelectionDrag { active: true });
                    }
                    cx.notify();
                    md.focus_handle.clone()
                })
                .ok();

            if let Some(handle) = focus_handle {
                window.focus(&handle, cx);
            }
            window.prevent_default();
        }
    });

    // Mouse move: drag extension works even when pointer moves outside the container bounds.
    let move_view = view.clone();
    let move_layouts = frame_layouts.clone();
    window.on_mouse_event(move |event: &MouseMoveEvent, phase, _window, cx| {
        if !phase.capture() {
            return;
        }
        let dragging = move_view
            .read_with(cx, |md, _| md.selection.is_dragging())
            .unwrap_or(false);
        if !dragging {
            return;
        }
        if event.pressed_button != Some(MouseButton::Left) {
            let _ = move_view.update(cx, |md, cx| {
                md.selection.finish_drag();
                cx.emit(MarkdownViewEvent::SelectionDrag { active: false });
                cx.notify();
            });
            return;
        }
        if let HitTestResult::Position(pos) = move_layouts.borrow().hit_test(event.position, false)
        {
            let _ = move_view.update(cx, |md, cx| {
                md.selection.update_drag(pos, &md.doc);
                cx.notify();
            });
        }
    });

    // Mouse up: finalize drag even if released outside the container; a finished selection
    // is copied by itself (`ui.auto_copy`) and mirrored to the Linux primary selection.
    let up_view = view.clone();
    window.on_mouse_event(move |event: &MouseUpEvent, phase, _window, cx| {
        if !phase.capture() || event.button != MouseButton::Left {
            return;
        }
        let finished_text = up_view
            .update(cx, |md, cx| {
                if !md.selection.is_dragging() {
                    return None;
                }
                md.selection.finish_drag();
                cx.emit(MarkdownViewEvent::SelectionDrag { active: false });
                cx.notify();
                md.selected_text()
            })
            .ok()
            .flatten();

        crate::auto_copy::copy_finished_selection(finished_text, cx);
    });
}
