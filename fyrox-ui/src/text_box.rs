// Copyright (c) 2019-present Dmitry Stepanov and Fyrox Engine contributors.
//
// Permission is hereby granted, free of charge, to any person obtaining a copy
// of this software and associated documentation files (the "Software"), to deal
// in the Software without restriction, including without limitation the rights
// to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
// copies of the Software, and to permit persons to whom the Software is
// furnished to do so, subject to the following conditions:
//
// The above copyright notice and this permission notice shall be included in all
// copies or substantial portions of the Software.
//
// THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
// IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
// FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
// AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
// LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
// OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
// SOFTWARE.

//! TextBox is a text widget that allows you to edit text and create specialized input fields. See [`TextBox`] docs for more
//! info and usage examples.

#![warn(missing_docs)]

use crate::formatted_text::InlineContext;
use crate::{
    BuildContext, Control, HorizontalAlignment, Thickness, UiNode, UserInterface,
    VerticalAlignment,
    brush::Brush,
    core::{
        MutexSafeLock,
        algebra::{Matrix3, Point2, Vector2},
        color::Color,
        math::Rect,
        parking_lot::Mutex,
        pool::Handle,
        reflect::prelude::*,
        some_or_return,
        variable::InheritableVariable,
        visitor::prelude::*,
    },
    draw::{CommandTexture, Draw, DrawingContext},
    font::FontResource,
    formatted_text::{FormattedText, FormattedTextBuilder, WrapMode},
    message::{
        CursorIcon, ImeEvent, KeyCode, MessageData, MessageDirection, MouseButton, UiMessage,
    },
    style::{Style, StyledProperty, resource::StyleResourceExt},
    text::TextBuilder,
    text::TextMessage,
    widget::{Widget, WidgetBuilder, WidgetMessage},
};
use copypasta::ClipboardProvider;
use fyrox_graph::constructor::{ConstructorProvider, GraphNodeConstructor};
use std::ops::Deref;
use std::{
    cell::RefCell,
    fmt::{Debug, Formatter},
    sync::Arc,
};
use strum_macros::{AsRefStr, EnumString, VariantNames};

/// A message that could be used to alternate text box widget's state or receive changes from it.
///
/// # Important notes
///
/// Text box widget also supports [`TextMessage`] and [`WidgetMessage`].
#[derive(Debug, Clone, PartialEq)]
pub enum TextBoxMessage {
    /// Used to change selection brush of a text box.
    SelectionBrush(Brush),
    /// Used to change caret brush of a text box.
    CaretBrush(Brush),
    /// Used to change text commit mode of a text box.
    TextCommitMode(TextCommitMode),
    /// Used to enable or disable multiline mode of a text box.
    Multiline(bool),
    /// Used to enable or disable the ability to edit text box content.
    Editable(bool),
    /// Used to set new padding for a text box.
    Padding(Thickness),
    /// Used to set new corner radius.
    CornerRadius(f32),
}
impl MessageData for TextBoxMessage {}

/// Specifies a direction on horizontal axis.
#[derive(Copy, Clone, PartialEq, Eq)]
pub enum HorizontalDirection {
    /// Left direction.
    Left,
    /// Right direction.
    Right,
}

/// Specifies a direction on vertical axis.
#[derive(Copy, Clone, PartialEq, Eq)]
pub enum VerticalDirection {
    /// Down direction.
    Down,
    /// Up direction.
    Up,
}

pub use crate::formatted_text::Position;

/// Defines the way, how the text box widget will commit the text that was typed in
#[derive(
    Copy,
    Clone,
    PartialOrd,
    PartialEq,
    Eq,
    Ord,
    Hash,
    Debug,
    Default,
    Visit,
    Reflect,
    AsRefStr,
    EnumString,
    VariantNames,
)]
#[repr(u32)]
#[reflect(type_uuid = "5fb7d6f0-c151-4a30-8350-2060749d74c6")]
pub enum TextCommitMode {
    /// Text box will immediately send [`TextMessage::Text`] message after any change (after any pressed button).
    Immediate = 0,

    /// Text box will send [`TextMessage::Text`] message only when it loses focus (when a user "clicks" outside of it or with any other
    /// event that forces the text box to lose focus).
    LostFocus = 1,

    /// Text box will send [`TextMessage::Text`] message when it loses focus or if `Enter` key was pressed. This is **default** behavior.
    ///
    /// # Notes
    ///
    /// In case of multiline text box hitting Enter key won't commit the text!
    #[default]
    LostFocusPlusEnter = 2,

    /// Text box will send Text message when it loses focus or if `Enter` key was pressed, but **only** if the content
    /// of the text box changed since the last time it gained focus or the text was committed.
    ///
    /// # Notes
    ///
    /// In case of multiline text box hitting `Enter` key won't commit the text!
    Changed = 3,
}

/// Defines a set of two positions in the text, that forms a specific range.
#[derive(Copy, Clone, PartialEq, Eq, Debug, Visit, Reflect, Default)]
#[reflect(type_uuid = "04c8101b-cb34-47a5-af34-ecfb9b2fc426")]
pub struct SelectionRange {
    /// Position of the beginning.
    pub begin: Position,
    /// Position of the end.
    pub end: Position,
}

impl SelectionRange {
    /// Creates a new range, that have its beginning always before end. It could be useful in case if a user
    /// selects a range right-to-left.
    #[must_use = "method creates new value which must be used"]
    pub fn normalized(&self) -> SelectionRange {
        SelectionRange {
            begin: self.left(),
            end: self.right(),
        }
    }
    /// Creates a Range iterator of the positions in this range from left to right, excluding the rightmost position.
    pub fn range(&self) -> std::ops::Range<Position> {
        std::ops::Range {
            start: self.left(),
            end: self.right(),
        }
    }
    /// `true` if the given position is inside this range, including the beginning and end.
    pub fn contains(&self, position: Position) -> bool {
        (self.begin..=self.end).contains(&position)
    }
    /// The leftmost position.
    pub fn left(&self) -> Position {
        Position::min(self.begin, self.end)
    }
    /// The rightmost position.
    pub fn right(&self) -> Position {
        Position::max(self.begin, self.end)
    }

    /// Returns `true` if beginning of the selection equals to its ending.
    pub fn is_collapsed(&self) -> bool {
        self.begin == self.end
    }
}

/// Defines a function, that could be used to filter out desired characters. It must return `true` for characters, that pass
/// the filter, and `false` - otherwise.
pub type FilterCallback = dyn FnMut(char) -> bool + Send;

/// A wrapper over a shared text box filter closure.
#[derive(Clone)]
pub struct TextBoxFilter(pub Arc<Mutex<FilterCallback>>);

impl PartialEq for TextBoxFilter {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

impl Deref for TextBoxFilter {
    type Target = Mutex<FilterCallback>;

    fn deref(&self) -> &Self::Target {
        &*self.0
    }
}

/// TextBox is a text widget that allows you to edit text and create specialized input fields. It has various options like
/// word wrapping, text alignment, and so on.
///
/// ## How to create
///
/// An instance of the TextBox widget could be created like so:
///
/// ```rust,no_run
/// # use fyrox_ui::{
/// #     core::pool::Handle,
/// #     text_box::{TextBox, TextBoxBuilder}, widget::WidgetBuilder, UiNode, UserInterface
/// # };
/// fn create_text_box(ui: &mut UserInterface, text: &str) -> Handle<TextBox> {
///     TextBoxBuilder::new(WidgetBuilder::new())
///         .with_text(text)
///         .build(&mut ui.build_ctx())
/// }
/// ```
///
/// ## Text alignment and word wrapping
///
/// There are various text alignment options for both vertical and horizontal axes. Typical alignment values are:
/// [`HorizontalAlignment::Left`], [`HorizontalAlignment::Center`], [`HorizontalAlignment::Right`] for horizontal axis,
/// and [`VerticalAlignment::Top`], [`VerticalAlignment::Center`], [`VerticalAlignment::Bottom`] for vertical axis.
/// An instance of centered text could be created like so:
///
/// ```rust,no_run
/// # use fyrox_ui::{
/// #     core::pool::Handle,
/// #     text_box::{TextBox, TextBoxBuilder}, widget::WidgetBuilder, HorizontalAlignment, UiNode, UserInterface,
/// #     VerticalAlignment,
/// # };
/// fn create_centered_text(ui: &mut UserInterface, text: &str) -> Handle<TextBox> {
///     TextBoxBuilder::new(WidgetBuilder::new())
///         .with_horizontal_text_alignment(HorizontalAlignment::Center)
///         .with_vertical_text_alignment(VerticalAlignment::Center)
///     .with_text(text)
///     .build(&mut ui.build_ctx())
/// }
/// ```
///
/// Long text is usually needs to wrap on available bounds, there are three possible options for word wrapping:
/// [`WrapMode::NoWrap`], [`WrapMode::Letter`], [`WrapMode::Word`]. An instance of text with word-based wrapping could be
/// created like so:
///
/// ```rust,no_run
/// # use fyrox_ui::{
/// #     core::pool::Handle,
/// #     formatted_text::WrapMode, text_box::{TextBox, TextBoxBuilder}, widget::WidgetBuilder, UiNode,
/// #     UserInterface,
/// # };
/// fn create_text_with_word_wrap(ui: &mut UserInterface, text: &str) -> Handle<TextBox> {
///     TextBoxBuilder::new(WidgetBuilder::new())
///         .with_wrap(WrapMode::Word)
///         .with_text(text)
///         .build(&mut ui.build_ctx())
/// }
/// ```
///
/// ## Fonts and colors
///
/// To set a color of the text, just use [`WidgetBuilder::with_foreground`] while building the text instance:
///
/// ```rust,no_run
/// # use fyrox_ui::{
/// #     core::{color::Color, pool::Handle},
/// #     brush::Brush, text_box::{TextBox, TextBoxBuilder}, widget::WidgetBuilder, UiNode, UserInterface
/// # };
/// fn create_text(ui: &mut UserInterface, text: &str) -> Handle<TextBox> {
///     //                  vvvvvvvvvvvvvvvvvvvvvvvvvvvvvvvvvvvvvvvvvvvvvvvvvvvvvvvvvvvvv
///     TextBoxBuilder::new(WidgetBuilder::new().with_foreground(Brush::Solid(Color::RED).into()))
///         .with_text(text)
///         .build(&mut ui.build_ctx())
/// }
/// ```
///
/// By default, text is created with default font, however it is possible to set any custom font:
///
/// ```rust,no_run
/// # use fyrox_resource::manager::ResourceManager;
/// # use fyrox_ui::{
/// #     core::{futures::executor::block_on, pool::Handle},
/// #     text_box::{TextBox, TextBoxBuilder},
/// #     font::{Font},
/// #     widget::WidgetBuilder,
/// #     UiNode, UserInterface,
/// # };
///
/// fn create_text(ui: &mut UserInterface, resource_manager: &ResourceManager, text: &str) -> Handle<TextBox> {
///     TextBoxBuilder::new(WidgetBuilder::new())
///         .with_font(resource_manager.request::<Font>("path/to/your/font.ttf"))
///         .with_text(text)
///         .with_font_size(20.0f32.into())
///         .build(&mut ui.build_ctx())
/// }
/// ```
///
/// Please refer to [`FontResource`] to learn more about fonts.
///
/// ### Font size
///
/// Use [`TextBoxBuilder::with_font_size`] or send [`TextMessage::FontSize`] to your TextBox widget instance
/// to set the font size of it.
///
/// ## Messages
///
/// TextBox widget accepts the following list of messages:
///
/// - [`TextBoxMessage::SelectionBrush`] - change the brush that is used to highlight selection.
/// - [`TextBoxMessage::CaretBrush`] - changes the brush of the caret (small blinking vertical line).
/// - [`TextBoxMessage::TextCommitMode`] - changes the [text commit mode](TextBox#text-commit-mode).
/// - [`TextBoxMessage::Multiline`] - makes the TextBox either multiline (`true`) or single line (`false`)
/// - [`TextBoxMessage::Editable`] - enables or disables editing of the text.
///
/// **Important:** Please keep in mind, that TextBox widget also accepts [`TextMessage`]s. An example of changing text at
/// runtime could be something like this:
///
/// ```rust,no_run
/// # use fyrox_ui::{
/// #     core::pool::Handle,
/// #     UiNode, UserInterface,
/// #     text::TextMessage
/// # };
/// fn request_change_text(ui: &UserInterface, text_box_widget_handle: Handle<UiNode>, text: &str) {
///     ui.send(text_box_widget_handle, TextMessage::Text(text.to_owned()))
/// }
/// ```
///
/// Please keep in mind, that like any other situation when you "changing" something via messages, you should remember
/// that the change is **not** immediate. The change will be applied on `ui.poll_message(...)` call somewhere in your
/// code.
///
/// ## Shortcuts
///
/// There are a number of default shortcuts that can be used to speed up text editing:
///
/// - `Ctrl+A` - select all
/// - `Ctrl+C` - copy selected text
/// - `Ctrl+V` - paste text from clipboard
/// - `Ctrl+Home` - move caret to the beginning of the text
/// - `Ctrl+End` - move caret to the beginning of the text
/// - `Shift+Home` - select everything from current caret position until the beginning of current line
/// - `Shift+End` - select everything from current caret position until the end of current line
/// - `Arrows` - move caret accordingly
/// - `Delete` - deletes next character
/// - `Backspace` - deletes previous character
/// - `Enter` - new line (if multiline mode is set) or `commit` message
///
/// ## Multiline Text Box
///
/// By default, text box will not add a new line character to the text if you press `Enter` on keyboard. To enable this
/// functionality use [`TextBoxBuilder::with_multiline`]
///
/// ## Read-only Mode
///
/// You can enable or disable content editing by using read-only mode. Use [`TextBoxBuilder::with_editable`] at the build stage.
///
/// ## Mask Character
///
/// You can specify replacement character for every other characters, this is a useful option for password fields. Use
/// [`TextBoxBuilder::with_mask_char`] at build stage. For example, you can set replacement character to asterisk `*` using
/// `.with_mask_char(Some('*'))`
///
/// ## Text Commit Mode
///
/// In many situations you don't need the text box to send `new text` message every new character, you either want this
/// message if `Enter` key is pressed or TextBox has lost keyboard focus (or both). There is [`TextBoxBuilder::with_text_commit_mode`]
/// on builder specifically for that purpose. Use one of the following modes:
///
/// - [`TextCommitMode::Immediate`] - text box will immediately send [`TextMessage::Text`] message after any change.
/// - [`TextCommitMode::LostFocus`] - text box will send [`TextMessage::Text`] message only when it loses focus.
/// - [`TextCommitMode::LostFocusPlusEnter`] - text box will send [`TextMessage::Text`] message when it loses focus or if Enter
/// key was pressed. This is **default** behavior. In case of multiline text box hitting Enter key won't commit text!
///
/// ## Filtering
///
/// It is possible to specify custom input filter, it can be useful if you're creating special input fields like numerical or
/// phone number. A filter can be specified at build stage like so:
///
/// ```rust,no_run
/// # use fyrox_ui::{
/// #     core::pool::Handle,
/// #     text_box::{TextBox, TextBoxBuilder}, widget::WidgetBuilder, UiNode, UserInterface
/// # };
/// # use std::sync::Arc;
/// # use fyrox_core::parking_lot::Mutex;
/// # use fyrox_ui::text_box::TextBoxFilter;
///
/// fn create_text_box(ui: &mut UserInterface) -> Handle<TextBox> {
///     TextBoxBuilder::new(WidgetBuilder::new())
///         // Specify a filter that will pass only digits.
///         .with_filter(TextBoxFilter(Arc::new(Mutex::new(|c: char| c.is_ascii_digit()))))
///         .build(&mut ui.build_ctx())
/// }
/// ```
///
/// ## Style
///
/// You can change brush of caret by using [`TextBoxBuilder::with_caret_brush`] and also selection brush by using
/// [`TextBoxBuilder::with_selection_brush`], it could be useful if you don't like default colors.
///
/// ## Inline Elements
///
/// It is possible to put a child widget in the text at arbitrary position, such widgets are called
/// inline widgets. It could be useful to create complex text layout. For example, this ability allows
/// you to create text with embedded images. To add an inline element all you need to do is to put
/// it as a direct child widget of the [`TextBox`] widget and set its column property to the desired
/// character index. The inline widget will then be put at the specified position and the rest of the
/// text will be put right next to it.
#[derive(Default, Clone, Visit, PartialEq, Reflect)]
#[reflect(
    derived_type = "UiNode",
    type_uuid = "536276f2-a175-4c05-a376-5a7d8bf0d10b"
)]
pub struct TextBox {
    /// Base widget of the text box.
    pub widget: Widget,
    /// Current position of the caret in the text box.
    pub caret_position: InheritableVariable<Position>,
    /// Whether the caret is visible or not.
    pub caret_visible: InheritableVariable<bool>,
    /// Internal blinking timer.
    pub blink_timer: InheritableVariable<f32>,
    /// Blinking interval in seconds.
    pub blink_interval: InheritableVariable<f32>,
    /// Formatted text that stores actual text and performs its layout. See [`FormattedText`] docs for more info.
    pub formatted_text: RefCell<FormattedText>,
    /// Current selection range.
    pub selection_range: InheritableVariable<Option<SelectionRange>>,
    /// `true` if the text box is in selection mode.
    pub selecting: bool,
    /// Stores the location of the caret before it was moved by mouse click.
    #[visit(skip)]
    pub before_click_position: Position,
    /// `true` if the text box is focused.
    pub has_focus: bool,
    /// Current caret brush of the text box.
    pub caret_brush: InheritableVariable<Brush>,
    /// Current selection brush of the text box.
    pub selection_brush: InheritableVariable<Brush>,
    /// Current character filter of the text box.
    #[visit(skip)]
    #[reflect(hidden)]
    pub filter: Option<TextBoxFilter>,
    /// Current text commit mode of the text box.
    pub commit_mode: InheritableVariable<TextCommitMode>,
    /// `true` if the multiline mode is active.
    pub multiline: InheritableVariable<bool>,
    /// `true` if the text box is editable.
    pub editable: InheritableVariable<bool>,
    /// Position of the local "camera" (viewing rectangle) of the text box.
    pub view_position: InheritableVariable<Vector2<f32>>,
    /// A list of custom characters that will be treated as whitespace.
    pub skip_chars: InheritableVariable<Vec<char>>,
    /// Stored copy of most recent commit, when `commit_mode` is [TextCommitMode::Changed].
    #[visit(skip)]
    #[reflect(hidden)]
    pub recent: Vec<char>,
    /// Placeholder widget when the text box is empty.
    #[visit(optional)]
    pub placeholder: Handle<UiNode>,
    /// Corner radius of the text box.
    #[visit(optional)]
    pub corner_radius: InheritableVariable<f32>,
    // Native IME composition is transient: never serialize it or expose it as a property value.
    #[visit(skip)]
    #[reflect(hidden)]
    ime_preedit: Option<(String, Option<(usize, usize)>)>,
}

impl ConstructorProvider<UiNode, UserInterface> for TextBox {
    fn constructor() -> GraphNodeConstructor<UiNode, UserInterface> {
        GraphNodeConstructor::new::<Self>()
            .with_variant("Text Box", |ui| {
                TextBoxBuilder::new(WidgetBuilder::new().with_name("Text Box"))
                    .with_text("Text")
                    .build(&mut ui.build_ctx())
                    .to_base()
                    .into()
            })
            .with_group("Input")
    }
}

impl Debug for TextBox {
    fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
        f.write_str("TextBox")
    }
}

crate::define_widget_deref!(TextBox);

impl TextBox {
    fn commit_if_changed(&mut self, ui: &mut UserInterface) {
        let formatted_text = self.formatted_text.borrow();
        let raw = formatted_text.get_raw_text();
        if self.recent != raw {
            self.recent.clear();
            self.recent.extend(raw);
            ui.post(self.handle, TextMessage::Text(formatted_text.text()));
        }
    }
    fn filter_paste_str_multiline(&self, str: &str) -> String {
        let mut str = str.replace("\r\n", "\n");
        str.retain(|c| c == '\n' || !c.is_control());
        if let Some(filter) = self.filter.as_ref() {
            let filter = &mut *filter.safe_lock();
            str.retain(filter);
        }
        str
    }

    fn filter_paste_str_single_line(&self, str: &str) -> String {
        let mut str: String = str
            .chars()
            .map(|c| if c == '\n' { ' ' } else { c })
            .filter(|c| !c.is_control())
            .collect();
        if let Some(filter) = self.filter.as_ref() {
            let filter = &mut *filter.safe_lock();
            str.retain(filter);
        }
        str
    }

    fn reset_blink(&mut self) {
        self.caret_visible.set_value_and_mark_modified(true);
        self.blink_timer.set_value_and_mark_modified(0.0);
    }

    fn move_caret(&mut self, position: Position, select: bool) {
        let text = self.formatted_text.borrow();
        let lines = text.get_lines();
        if select && !lines.is_empty() {
            if self.selection_range.is_none() {
                self.selection_range
                    .set_value_and_mark_modified(Some(SelectionRange {
                        begin: *self.caret_position,
                        end: *self.caret_position,
                    }));
                self.invalidate_visual();
            }
        } else {
            self.selection_range.set_value_and_mark_modified(None);
            self.invalidate_visual();
        }

        if lines.is_empty() {
            drop(text);
            self.set_caret_position(Default::default());
            return;
        }

        drop(text);

        if let Some(selection_range) = self.selection_range.as_mut()
            && select
        {
            if *self.caret_position != selection_range.end {
                if !selection_range.contains(position) {
                    if position < selection_range.left() {
                        selection_range.begin = selection_range.right();
                    } else {
                        selection_range.begin = selection_range.left();
                    }
                    selection_range.end = position;
                }
            } else {
                selection_range.end = position;
            }
        }

        self.set_caret_position(position);
        self.ensure_caret_visible();
    }

    fn move_caret_x(&mut self, offset: isize, select: bool) {
        let pos = self
            .formatted_text
            .borrow()
            .get_relative_position_x(*self.caret_position, offset);
        self.move_caret(pos, select);
    }

    fn move_caret_y(&mut self, offset: isize, select: bool) {
        let pos = self
            .formatted_text
            .borrow()
            .get_relative_position_y(*self.caret_position, offset);
        self.move_caret(pos, select);
    }

    /// Maps input [`Position`] to a linear position in character array.
    /// The index returned is the index of the character after the position, which may be
    /// out-of-bounds if the position is at the end of the text.
    /// You should check the index before trying to use it to fetch data from inner array of characters.
    pub fn position_to_char_index_unclamped(&self, position: Position) -> Option<usize> {
        self.formatted_text
            .borrow()
            .position_to_char_index_unclamped(position)
    }

    /// Maps input [`Position`] to a linear position in character array.
    /// The index returned is usually the index of the character after the position,
    /// but if the position is at the end of a line, then return the index of the character _before_ the position.
    /// In other words, the last two positions of each line are mapped to the same character index.
    /// Output index will always be valid for fetching if the method returned `Some(index)`.
    /// The index, however, cannot be used for text insertion because it cannot point to a "place after last char".
    pub fn position_to_char_index_clamped(&self, position: Position) -> Option<usize> {
        self.formatted_text
            .borrow()
            .position_to_char_index_clamped(position)
    }

    /// Maps linear character index (as in string) to its actual location in the text.
    pub fn char_index_to_position(&self, i: usize) -> Option<Position> {
        self.formatted_text.borrow().char_index_to_position(i)
    }

    /// Returns end position of the text.
    pub fn end_position(&self) -> Position {
        self.formatted_text.borrow().end_position()
    }

    /// Returns a position of the next word after the caret in the text.
    pub fn find_next_word(&self, from: Position) -> Position {
        self.position_to_char_index_unclamped(from)
            .and_then(|i| {
                self.formatted_text
                    .borrow()
                    .get_raw_text()
                    .iter()
                    .enumerate()
                    .skip(i)
                    .skip_while(|(_, c)| !(c.is_whitespace() || self.skip_chars.contains(*c)))
                    .find(|(_, c)| !(c.is_whitespace() || self.skip_chars.contains(*c)))
                    .and_then(|(n, _)| self.char_index_to_position(n))
            })
            .unwrap_or_else(|| self.end_position())
    }

    /// Returns a position of a next word before the caret in the text.
    pub fn find_prev_word(&self, from: Position) -> Position {
        self.position_to_char_index_unclamped(from)
            .and_then(|i| {
                let text = self.formatted_text.borrow();
                let len = text.get_raw_text().len();
                text.get_raw_text()
                    .iter()
                    .enumerate()
                    .rev()
                    .skip(len.saturating_sub(i))
                    .skip_while(|(_, c)| !(c.is_whitespace() || self.skip_chars.contains(*c)))
                    .find(|(_, c)| !(c.is_whitespace() || self.skip_chars.contains(*c)))
                    .and_then(|(n, _)| self.char_index_to_position(n + 1))
            })
            .unwrap_or_default()
    }

    /// Inserts given character at current caret position.
    fn insert_char(&mut self, c: char, ui: &UserInterface) {
        self.remove_before_insert();
        let position = self
            .position_to_char_index_unclamped(*self.caret_position)
            .unwrap_or_default();
        self.formatted_text
            .borrow_mut()
            .insert_char(c, position)
            .measure_and_arrange(&self.style);
        self.set_caret_position(
            self.char_index_to_position(position + 1)
                .unwrap_or_default(),
        );
        self.invalidate_layout();

        self.on_text_changed(ui);
    }

    fn insert_str(&mut self, str: &str, ui: &UserInterface) {
        if str.is_empty() {
            return;
        }
        let str: String = if *self.multiline {
            self.filter_paste_str_multiline(str)
        } else {
            self.filter_paste_str_single_line(str)
        };
        if str.is_empty() {
            return;
        }
        self.remove_before_insert();
        let position = self
            .position_to_char_index_unclamped(*self.caret_position)
            .unwrap_or_default();
        let mut text = self.formatted_text.borrow_mut();
        text.insert_str(&str, position);
        text.measure(
            Some(InlineContext {
                children: &self.children,
                ui,
            }),
            &self.style,
        );
        drop(text);
        self.set_caret_position(
            self.char_index_to_position(position + str.chars().count())
                .unwrap_or_default(),
        );
        self.invalidate_layout();
        self.on_text_changed(ui);
    }

    fn remove_before_insert(&mut self) {
        let Some(selection) = *self.selection_range else {
            return;
        };
        let range = self
            .formatted_text
            .borrow()
            .position_range_to_char_index_range(selection.range());
        if range.is_empty() {
            return;
        }
        self.formatted_text.borrow_mut().remove_range(range);
        self.selection_range.set_value_and_mark_modified(None);
        self.set_caret_position(selection.left());
        self.invalidate_layout();
    }

    /// Returns current text length in characters.
    pub fn get_text_len(&self) -> usize {
        self.formatted_text.borrow().get_raw_text().len()
    }

    /// Returns current position the caret in the local coordinates.
    pub fn caret_local_position(&self) -> Vector2<f32> {
        self.formatted_text
            .borrow()
            .position_to_local(*self.caret_position, &self.style)
    }

    // Lay out composition in a copy so Inspector listeners see only committed text.
    fn ime_preview(&self) -> Option<(FormattedText, std::ops::Range<usize>, Option<Position>)> {
        let (preedit, cursor) = self.ime_preedit.as_ref()?;
        let mut text = self.formatted_text.borrow().clone();
        let selection = self
            .selection_range
            .map(|selection| text.position_range_to_char_index_range(selection.range()));
        let start = selection.as_ref().map_or_else(
            || {
                self.position_to_char_index_clamped(*self.caret_position)
                    .unwrap_or_default()
            },
            |range| range.start,
        );
        if let Some(selection) = selection {
            text.remove_range(selection);
        }
        text.insert_str(preedit, start)
            .measure_and_arrange(&self.style);
        let caret = cursor.and_then(|(_, end)| {
            let offset = preedit.get(..end)?.chars().count();
            text.char_index_to_position(start + offset)
        });
        Some((text, start..start + preedit.chars().count(), caret))
    }

    /// The IME caret rectangle in window client coordinates, including text scrolling and UI scaling.
    pub fn ime_cursor_area(&self) -> Option<Rect<f32>> {
        let preview = self.ime_preview();
        let text = self.formatted_text.borrow();
        let (text, caret) = if let Some((preview, range, caret)) = preview.as_ref() {
            let caret = caret.unwrap_or_else(|| {
                preview
                    .char_index_to_position(range.start)
                    .unwrap_or_default()
            });
            (preview, caret)
        } else {
            (&*text, *self.caret_position)
        };
        let height = text.font_size().get_or_default(&self.style);
        let position = self.point_to_view_pos(text.position_to_local(caret, &self.style));
        let mut area = Rect::new(position.x, position.y, 2.0, height.max(1.0))
            .transform(&self.visual_transform);
        let visible = (*self.screen_bounds().clip_by(self.clip_bounds()))?;
        if visible.w() <= 0.0 || visible.h() <= 0.0 {
            return None;
        }
        // A long line can leave the caret just outside the clipping rectangle before layout catches up.
        area.position.x = area.x().clamp(visible.x(), visible.right_bottom_corner().x);
        area.position.y = area.y().clamp(visible.y(), visible.right_bottom_corner().y);
        Some(area)
    }

    fn clear_ime_preedit(&mut self, ui: &UserInterface) {
        self.ime_preedit = None;
        self.ensure_caret_visible();
        self.sync_placeholder(ui);
        self.invalidate_visual();
    }

    fn sync_placeholder(&self, ui: &UserInterface) {
        if self.placeholder.is_some() {
            ui.send(
                self.placeholder,
                WidgetMessage::Visibility(
                    self.ime_preedit.is_none() && self.formatted_text.borrow().text.is_empty(),
                ),
            );
        }
    }

    fn point_to_view_pos(&self, position: Vector2<f32>) -> Vector2<f32> {
        position - *self.view_position
    }

    fn rect_to_view_pos(&self, mut rect: Rect<f32>) -> Rect<f32> {
        rect.position -= *self.view_position;
        rect
    }

    fn ensure_caret_visible(&mut self) {
        let local_bounds = self.bounding_rect();
        let position = self
            .ime_preview()
            .and_then(|(text, _, caret)| {
                caret.map(|caret| text.position_to_local(caret, &self.style))
            })
            .unwrap_or_else(|| self.caret_local_position());
        let caret_view_position = self.point_to_view_pos(position);
        // Move view position to contain the caret + add some spacing.
        let spacing_step = self
            .formatted_text
            .borrow()
            .get_font()
            .state()
            .data()
            .map(|font| font.ascender(*self.height))
            .unwrap_or_default();
        let spacing = spacing_step * 3.0;
        let top_left_corner = local_bounds.left_top_corner();
        let bottom_right_corner = local_bounds.right_bottom_corner();
        if caret_view_position.x > bottom_right_corner.x {
            self.view_position.x += caret_view_position.x - bottom_right_corner.x + spacing;
        }
        if caret_view_position.x < top_left_corner.x {
            self.view_position.x -= top_left_corner.x - caret_view_position.x + spacing;
        }
        if caret_view_position.y > bottom_right_corner.y {
            self.view_position.y += bottom_right_corner.y - caret_view_position.y + spacing;
        }
        if caret_view_position.y < top_left_corner.y {
            self.view_position.y -= top_left_corner.y - caret_view_position.y + spacing;
        }
        self.view_position.x = self.view_position.x.max(0.0);
        self.view_position.y = self.view_position.y.max(0.0);
    }

    fn remove_char(&mut self, direction: HorizontalDirection, ui: &UserInterface) {
        if let Some(selection) = *self.selection_range
            && !selection.is_collapsed()
        {
            self.remove_range(ui, selection);
            return;
        }
        let Some(position) = self.position_to_char_index_unclamped(*self.caret_position) else {
            return;
        };

        let text_len = self.get_text_len();
        if text_len != 0 {
            let position = match direction {
                HorizontalDirection::Left => {
                    if position == 0 {
                        return;
                    }
                    position - 1
                }
                HorizontalDirection::Right => {
                    if position >= text_len {
                        return;
                    }
                    position
                }
            };

            let mut text = self.formatted_text.borrow_mut();
            text.remove_at(position);
            text.measure_and_arrange(&self.style);
            drop(text);
            self.invalidate_layout();
            self.on_text_changed(ui);
            self.set_caret_position(self.char_index_to_position(position).unwrap_or_default());
        }
    }

    fn remove_range(&mut self, ui: &UserInterface, selection: SelectionRange) {
        let range = self
            .formatted_text
            .borrow()
            .position_range_to_char_index_range(selection.range());
        if range.is_empty() {
            return;
        }
        self.formatted_text.borrow_mut().remove_range(range);
        self.formatted_text
            .borrow_mut()
            .measure_and_arrange(&self.style);
        self.set_caret_position(selection.left());
        self.selection_range.set_value_and_mark_modified(None);
        self.invalidate_layout();
        self.on_text_changed(ui);
    }

    /// Checks whether the input position is correct (in bounds) or not.
    pub fn is_valid_position(&self, position: Position) -> bool {
        self.formatted_text
            .borrow()
            .get_lines()
            .get(position.line)
            .is_some_and(|line| position.offset < line.len())
    }

    fn set_caret_position(&mut self, position: Position) {
        self.caret_position.set_value_and_mark_modified(
            self.formatted_text
                .borrow()
                .nearest_valid_position(position),
        );
        self.ensure_caret_visible();
        self.reset_blink();
        self.invalidate_visual();
    }

    /// Tries to map screen space position to a position in the text.
    pub fn screen_pos_to_text_pos(&self, screen_point: Vector2<f32>) -> Option<Position> {
        // Transform given point into local space of the text box - this way calculations can be done
        // as usual, without a need for special math.
        let point_to_check = self
            .visual_transform
            .try_inverse()?
            .transform_point(&Point2::from(screen_point))
            .coords;

        Some(
            self.formatted_text
                .borrow()
                .local_to_position(point_to_check, &self.style),
        )
    }

    /// Returns current text of text box.
    pub fn text(&self) -> String {
        self.formatted_text.borrow().text()
    }

    /// Returns current word wrapping mode of text box.
    pub fn wrap_mode(&self) -> WrapMode {
        self.formatted_text.borrow().wrap_mode()
    }

    /// Returns current font of text box.
    pub fn font(&self) -> FontResource {
        self.formatted_text.borrow().get_font()
    }

    /// Returns current vertical alignment of text box.
    pub fn vertical_alignment(&self) -> VerticalAlignment {
        self.formatted_text.borrow().vertical_alignment()
    }

    /// Returns current horizontal alignment of text box.
    pub fn horizontal_alignment(&self) -> HorizontalAlignment {
        self.formatted_text.borrow().horizontal_alignment()
    }

    fn select_word(&mut self, position: Position) {
        if let Some(index) = self.position_to_char_index_clamped(position) {
            let text_ref = self.formatted_text.borrow();
            let text = text_ref.get_raw_text();
            let search_whitespace = !some_or_return!(text.get(index)).is_whitespace();

            let mut left_index = index;
            while left_index > 0 {
                let is_whitespace = text[left_index].is_whitespace();
                if search_whitespace && is_whitespace || !search_whitespace && !is_whitespace {
                    left_index += 1;
                    break;
                }
                left_index = left_index.saturating_sub(1);
            }

            let mut right_index = index;
            while right_index < text.len() {
                let is_whitespace = text[right_index].is_whitespace();
                if search_whitespace && is_whitespace || !search_whitespace && !is_whitespace {
                    break;
                }

                right_index += 1;
            }

            drop(text_ref);

            if let (Some(left), Some(right)) = (
                self.char_index_to_position(left_index),
                self.char_index_to_position(right_index),
            ) {
                self.selection_range
                    .set_value_and_mark_modified(Some(SelectionRange {
                        begin: left,
                        end: right,
                    }));
                self.invalidate_visual();
            }
        }
    }

    fn on_text_changed(&self, ui: &UserInterface) {
        self.sync_placeholder(ui);
        if *self.commit_mode == TextCommitMode::Immediate {
            ui.post(
                self.handle,
                TextMessage::Text(self.formatted_text.borrow().text()),
            );
        }
    }
}

impl Control for TextBox {
    fn measure_override(&self, ui: &UserInterface, available_size: Vector2<f32>) -> Vector2<f32> {
        let text_size = self
            .formatted_text
            .borrow_mut()
            .set_super_sampling_scale(self.visual_max_scaling())
            .set_constraint(available_size)
            .measure(
                Some(InlineContext {
                    children: &self.children,
                    ui,
                }),
                &self.style,
            );
        let children_size = self.widget.measure_override(ui, available_size);
        text_size.sup(&children_size)
    }

    fn arrange_override(&self, ui: &UserInterface, final_size: Vector2<f32>) -> Vector2<f32> {
        self.formatted_text.borrow_mut().arrange(
            final_size,
            Some(InlineContext {
                children: &self.children,
                ui,
            }),
            &self.style,
        );
        self.widget.arrange_override(ui, final_size)
    }

    fn draw(&self, drawing_context: &mut DrawingContext) {
        let bounds = self.widget.bounding_rect();
        drawing_context.push_rounded_rect_filled(&bounds, *self.corner_radius, 4);
        drawing_context.commit(
            self.clip_bounds(),
            self.widget.background(),
            CommandTexture::None,
            &self.material,
            None,
        );

        self.formatted_text
            .borrow_mut()
            .set_brush(self.widget.foreground());

        let preview = self.ime_preview();
        let view_bounds = self.rect_to_view_pos(bounds);
        if preview.is_none()
            && let Some(ref selection_range) = self.selection_range.map(|r| r.normalized())
        {
            let text = self.formatted_text.borrow();
            let lines = text.get_lines();
            if selection_range.begin.line == selection_range.end.line {
                if let Some(line) = lines.get(selection_range.begin.line) {
                    // Begin line
                    let offset = text.get_range_width(
                        line.begin..(line.begin + selection_range.begin.offset),
                        &self.style,
                    );
                    let width = text.get_range_width(
                        (line.begin + selection_range.begin.offset)
                            ..(line.begin + selection_range.end.offset),
                        &self.style,
                    );
                    let selection_bounds = Rect::new(
                        view_bounds.x() + line.x_offset + offset,
                        view_bounds.y() + line.y_offset,
                        width,
                        line.height,
                    );
                    drawing_context.push_rect_filled(&selection_bounds, None);
                }
            } else {
                for (i, line) in text.get_lines().iter().enumerate() {
                    if i >= selection_range.begin.line && i <= selection_range.end.line {
                        let selection_bounds = if i == selection_range.begin.line {
                            // Begin line
                            let offset = text.get_range_width(
                                line.begin..(line.begin + selection_range.begin.offset),
                                &self.style,
                            );
                            let width = text.get_range_width(
                                (line.begin + selection_range.begin.offset)..line.end,
                                &self.style,
                            );
                            Rect::new(
                                view_bounds.x() + line.x_offset + offset,
                                view_bounds.y() + line.y_offset,
                                width,
                                line.height,
                            )
                        } else if i == selection_range.end.line {
                            // End line
                            let width = text.get_range_width(
                                line.begin..(line.begin + selection_range.end.offset),
                                &self.style,
                            );
                            Rect::new(
                                view_bounds.x() + line.x_offset,
                                view_bounds.y() + line.y_offset,
                                width,
                                line.height,
                            )
                        } else {
                            // Everything between
                            Rect::new(
                                view_bounds.x() + line.x_offset,
                                view_bounds.y() + line.y_offset,
                                line.width,
                                line.height,
                            )
                        };
                        drawing_context.push_rect_filled(&selection_bounds, None);
                    }
                }
            }
        }
        drawing_context.commit(
            self.clip_bounds(),
            (*self.selection_brush).clone(),
            CommandTexture::None,
            &self.material,
            None,
        );

        let local_position = self.point_to_view_pos(bounds.position);
        let committed = self.formatted_text.borrow();
        let text = preview.as_ref().map_or(&*committed, |(text, _, _)| text);
        drawing_context.draw_text(
            self.clip_bounds(),
            local_position,
            &self.material,
            text,
            &self.style,
        );

        if let Some((_, range, _)) = preview.as_ref() {
            for line in text.get_lines() {
                let start = range.start.max(line.begin);
                let end = range.end.min(line.end);
                if start < end {
                    drawing_context.push_rect_filled(
                        &Rect::new(
                            view_bounds.x()
                                + line.x_offset
                                + text.get_range_width(line.begin..start, &self.style),
                            view_bounds.y() + line.y_offset + line.height - 1.0,
                            text.get_range_width(start..end, &self.style),
                            1.0,
                        ),
                        None,
                    );
                }
            }
            drawing_context.commit(
                self.clip_bounds(),
                (*self.caret_brush).clone(),
                CommandTexture::None,
                &self.material,
                None,
            );
        }

        let caret = preview
            .as_ref()
            .map_or(Some(*self.caret_position), |(_, _, caret)| *caret);
        if (*self.caret_visible || preview.is_some())
            && let Some(caret) = caret
        {
            let caret_pos = self.point_to_view_pos(text.position_to_local(caret, &self.style));
            let height = text.font_size().get_or_default(&self.style);
            let caret_bounds = Rect::new(caret_pos.x, caret_pos.y, 2.0, height);
            drawing_context.push_rect_filled(&caret_bounds, None);
            drawing_context.commit(
                self.clip_bounds(),
                (*self.caret_brush).clone(),
                CommandTexture::None,
                &self.material,
                None,
            );
        }
    }

    fn on_visual_transform_changed(
        &self,
        _old_transform: &Matrix3<f32>,
        _new_transform: &Matrix3<f32>,
    ) {
        let mut text = self.formatted_text.borrow_mut();
        let new_super_sampling_scale = self.visual_max_scaling();
        if new_super_sampling_scale != text.super_sampling_scale() {
            text.set_super_sampling_scale(new_super_sampling_scale)
                .measure_and_arrange(&self.style);
        }
    }

    fn update(&mut self, dt: f32, _ui: &mut UserInterface) {
        if self.has_focus {
            *self.blink_timer += dt;
            if *self.blink_timer >= *self.blink_interval {
                self.blink_timer.set_value_and_mark_modified(0.0);
                self.caret_visible
                    .set_value_and_mark_modified(!*self.caret_visible);
            }
        } else {
            self.caret_visible.set_value_and_mark_modified(false);
        }
    }

    fn handle_routed_message(&mut self, ui: &mut UserInterface, message: &mut UiMessage) {
        self.widget.handle_routed_message(ui, message);

        if message.destination() == self.handle() {
            if let Some(msg) = message.data::<WidgetMessage>() {
                match msg {
                    WidgetMessage::Ime(event) => match event {
                        ImeEvent::Preedit(text, cursor) if *self.editable && self.has_focus => {
                            self.ime_preedit = (!text.is_empty()).then(|| (text.clone(), *cursor));
                            self.ensure_caret_visible();
                            self.sync_placeholder(ui);
                            self.reset_blink();
                            self.invalidate_visual();
                        }
                        ImeEvent::Commit(text) if *self.editable && self.has_focus => {
                            self.clear_ime_preedit(ui);
                            // IME commits are already interpreted by the OS; Ctrl/Alt state must
                            // not turn them into shortcuts. Insert the entire commit atomically.
                            self.insert_str(text, ui);
                        }
                        ImeEvent::Disabled => self.clear_ime_preedit(ui),
                        _ => (),
                    },
                    WidgetMessage::Text(text)
                        if !ui.keyboard_modifiers().control
                            && !ui.keyboard_modifiers().alt
                            && *self.editable =>
                    {
                        for symbol in text.chars() {
                            let insert = !symbol.is_control()
                                && if let Some(filter) = self.filter.as_ref() {
                                    let filter = &mut *filter.safe_lock();
                                    filter(symbol)
                                } else {
                                    true
                                };
                            if insert {
                                self.insert_char(symbol, ui);
                            }
                        }
                    }
                    WidgetMessage::KeyDown(code) => {
                        match code {
                            KeyCode::ArrowUp if !self.selecting => {
                                self.move_caret_y(-1, ui.keyboard_modifiers().shift);
                            }
                            KeyCode::ArrowDown if !self.selecting => {
                                self.move_caret_y(1, ui.keyboard_modifiers().shift);
                            }
                            KeyCode::ArrowRight if !self.selecting => {
                                if ui.keyboard_modifiers.control {
                                    self.move_caret(
                                        self.find_next_word(*self.caret_position),
                                        ui.keyboard_modifiers().shift,
                                    );
                                } else {
                                    self.move_caret_x(1, ui.keyboard_modifiers().shift);
                                }
                            }
                            KeyCode::ArrowLeft if !self.selecting => {
                                if ui.keyboard_modifiers.control {
                                    self.move_caret(
                                        self.find_prev_word(*self.caret_position),
                                        ui.keyboard_modifiers().shift,
                                    );
                                } else {
                                    self.move_caret_x(-1, ui.keyboard_modifiers().shift);
                                }
                            }
                            KeyCode::Delete
                                if !message.handled() && *self.editable && !self.selecting =>
                            {
                                self.remove_char(HorizontalDirection::Right, ui);
                            }
                            KeyCode::NumpadEnter | KeyCode::Enter if *self.editable => {
                                if *self.multiline && !ui.keyboard_modifiers.shift {
                                    self.insert_char('\n', ui);
                                } else if *self.commit_mode == TextCommitMode::LostFocusPlusEnter {
                                    ui.post(self.handle, TextMessage::Text(self.text()));
                                } else if *self.commit_mode == TextCommitMode::Changed {
                                    self.commit_if_changed(ui);
                                }
                                // Don't set has_focus = false when enter is pressed.
                                // That messes up keyboard navigation.
                            }
                            KeyCode::Backspace if *self.editable && !self.selecting => {
                                self.remove_char(HorizontalDirection::Left, ui);
                            }
                            KeyCode::End if !self.selecting => {
                                let select = ui.keyboard_modifiers().shift;
                                let position = if ui.keyboard_modifiers().control {
                                    self.end_position()
                                } else {
                                    self.formatted_text
                                        .borrow()
                                        .get_line_range(self.caret_position.line)
                                        .end
                                };
                                self.move_caret(position, select);
                            }
                            KeyCode::Home if !self.selecting => {
                                let select = ui.keyboard_modifiers().shift;
                                let position = if ui.keyboard_modifiers().control {
                                    Position::default()
                                } else {
                                    self.formatted_text
                                        .borrow()
                                        .get_line_range(self.caret_position.line)
                                        .start
                                };
                                self.move_caret(position, select);
                            }
                            KeyCode::KeyA if ui.keyboard_modifiers().control => {
                                let end = self.end_position();
                                if end != Position::default() {
                                    self.selection_range.set_value_and_mark_modified(Some(
                                        SelectionRange {
                                            begin: Position::default(),
                                            end: self.end_position(),
                                        },
                                    ));
                                    self.invalidate_visual();
                                }
                            }
                            KeyCode::KeyC if ui.keyboard_modifiers().control => {
                                if let Some(mut clipboard) = ui.clipboard_mut()
                                    && let Some(selection_range) = self.selection_range.as_ref()
                                {
                                    let range = self
                                        .formatted_text
                                        .borrow()
                                        .position_range_to_char_index_range(
                                            selection_range.range(),
                                        );
                                    if !range.is_empty() {
                                        let _ = clipboard.set_contents(
                                            self.formatted_text.borrow().text_range(range),
                                        );
                                    }
                                }
                            }
                            KeyCode::KeyV if ui.keyboard_modifiers().control => {
                                if let Some(mut clipboard) = ui.clipboard_mut()
                                    && let Ok(content) = clipboard.get_contents()
                                {
                                    self.insert_str(&content, ui);
                                }
                            }
                            KeyCode::KeyX if ui.keyboard_modifiers().control => {
                                if let Some(mut clipboard) = ui.clipboard_mut()
                                    && let Some(selection_range) = self.selection_range.as_ref()
                                {
                                    let range = self
                                        .formatted_text
                                        .borrow()
                                        .position_range_to_char_index_range(
                                            selection_range.range(),
                                        );
                                    if !range.is_empty() {
                                        let _ = clipboard.set_contents(
                                            self.formatted_text.borrow().text_range(range),
                                        );
                                        self.remove_char(HorizontalDirection::Left, ui);
                                    }
                                }
                            }
                            _ => (),
                        }

                        // TextBox "eats" all input by default, some of the keys are used for input control while
                        // others are used directly to enter text.
                        message.set_handled(true);
                    }
                    WidgetMessage::Focus if message.direction() == MessageDirection::FromWidget => {
                        self.reset_blink();
                        self.has_focus = true;
                        let end = self.end_position();
                        if end != Position::default() {
                            self.set_caret_position(end);
                            self.selection_range.set_value_and_mark_modified(Some(
                                SelectionRange {
                                    begin: Position::default(),
                                    end,
                                },
                            ));
                            self.invalidate_visual();
                        }
                        if *self.commit_mode == TextCommitMode::Changed {
                            self.recent.clear();
                            self.recent
                                .extend_from_slice(self.formatted_text.borrow().get_raw_text());
                        }
                    }
                    WidgetMessage::Unfocus
                        if message.direction() == MessageDirection::FromWidget =>
                    {
                        self.clear_ime_preedit(ui);
                        self.selection_range.set_value_and_mark_modified(None);
                        self.invalidate_visual();
                        self.has_focus = false;

                        match *self.commit_mode {
                            TextCommitMode::LostFocus | TextCommitMode::LostFocusPlusEnter => {
                                ui.post(self.handle, TextMessage::Text(self.text()));
                            }
                            TextCommitMode::Changed => {
                                self.commit_if_changed(ui);
                            }
                            _ => (),
                        }
                        // There is no reason to keep the stored recent value in memory
                        // while this TextBox does not have focus. Maybe this should be stored globally in UserInterface,
                        // since we only ever need one.
                        self.recent.clear();
                        self.recent.shrink_to(0);
                    }
                    WidgetMessage::MouseDown { pos, button } if *button == MouseButton::Left => {
                        let select = ui.keyboard_modifiers().shift;
                        if !select {
                            self.selection_range.set_value_and_mark_modified(None);
                            self.invalidate_visual();
                        }
                        self.selecting = true;
                        self.has_focus = true;
                        self.before_click_position = *self.caret_position;

                        if let Some(position) = self.screen_pos_to_text_pos(*pos) {
                            self.move_caret(position, select);
                        }

                        ui.capture_mouse(self.handle());
                    }
                    WidgetMessage::DoubleClick {
                        button: MouseButton::Left,
                    } => {
                        if let Some(position) = self.screen_pos_to_text_pos(ui.cursor_position)
                            && position == self.before_click_position
                        {
                            self.select_word(position);
                        }
                    }
                    WidgetMessage::MouseMove { pos, .. } if self.selecting => {
                        if let Some(position) = self.screen_pos_to_text_pos(*pos) {
                            self.move_caret(position, true);
                        }
                    }
                    WidgetMessage::MouseUp { .. } => {
                        self.selecting = false;
                        ui.release_mouse_capture();
                    }
                    WidgetMessage::Style(_) => {
                        self.invalidate_layout();
                    }
                    _ => {}
                }
            } else if let Some(msg) = message.data::<TextMessage>() {
                if message.direction() == MessageDirection::ToWidget {
                    let mut text = self.formatted_text.borrow_mut();

                    match msg {
                        TextMessage::BBCode(_) => (),
                        TextMessage::Text(new_text) => {
                            fn text_equals(
                                formatted_text: &FormattedText,
                                input_string: &str,
                            ) -> bool {
                                let raw_text = formatted_text.get_raw_text();

                                if raw_text.len() != input_string.chars().count() {
                                    false
                                } else {
                                    for (raw_char, input_char) in
                                        raw_text.iter().zip(input_string.chars())
                                    {
                                        if *raw_char != input_char {
                                            return false;
                                        }
                                    }

                                    true
                                }
                            }
                            self.selection_range.set_value_and_mark_modified(None);
                            self.invalidate_visual();
                            if !text_equals(&text, new_text) {
                                text.set_text(new_text);
                                drop(text);
                                self.invalidate_layout();
                                self.formatted_text
                                    .borrow_mut()
                                    .measure_and_arrange(&self.style);
                                self.on_text_changed(ui);
                            }
                        }
                        TextMessage::Wrap(wrap_mode) => {
                            if text.wrap_mode() != *wrap_mode {
                                text.set_wrap(*wrap_mode);
                                drop(text);
                                self.invalidate_layout();
                                ui.try_send_response(message);
                            }
                        }
                        TextMessage::Font(font) => {
                            if &text.get_font() != font {
                                text.set_font(font.clone());
                                drop(text);
                                self.invalidate_layout();
                                ui.try_send_response(message);
                            }
                        }
                        TextMessage::VerticalAlignment(alignment) => {
                            if &text.vertical_alignment() != alignment {
                                text.set_vertical_alignment(*alignment);
                                drop(text);
                                self.invalidate_layout();
                                ui.try_send_response(message);
                            }
                        }
                        TextMessage::HorizontalAlignment(alignment) => {
                            if &text.horizontal_alignment() != alignment {
                                text.set_horizontal_alignment(*alignment);
                                drop(text);
                                self.invalidate_layout();
                                ui.try_send_response(message);
                            }
                        }
                        &TextMessage::Shadow(shadow) => {
                            if *text.shadow != shadow {
                                text.set_shadow(shadow);
                                drop(text);
                                self.invalidate_layout();
                                ui.try_send_response(message);
                            }
                        }
                        TextMessage::ShadowBrush(brush) => {
                            if &*text.shadow_brush != brush {
                                text.set_shadow_brush(brush.clone());
                                drop(text);
                                self.invalidate_layout();
                                ui.try_send_response(message);
                            }
                        }
                        &TextMessage::ShadowDilation(dilation) => {
                            if *text.shadow_dilation != dilation {
                                text.set_shadow_dilation(dilation);
                                drop(text);
                                self.invalidate_layout();
                                ui.try_send_response(message);
                            }
                        }
                        &TextMessage::ShadowOffset(offset) => {
                            if *text.shadow_offset != offset {
                                text.set_shadow_offset(offset);
                                drop(text);
                                self.invalidate_layout();
                                ui.try_send_response(message);
                            }
                        }
                        TextMessage::FontSize(height) => {
                            if text.font_size() != height {
                                text.set_font_size(height.clone());
                                drop(text);
                                self.invalidate_layout();
                                ui.try_send_response(message);
                            }
                        }
                        TextMessage::Runs(runs) => {
                            text.set_runs(runs.clone());
                            drop(text);
                            self.invalidate_layout();
                        }
                    }
                }
            } else if let Some(msg) = message.data::<TextBoxMessage>()
                && message.direction() == MessageDirection::ToWidget
            {
                match msg {
                    TextBoxMessage::SelectionBrush(brush) => {
                        if &*self.selection_brush != brush {
                            self.selection_brush
                                .set_value_and_mark_modified(brush.clone());
                            ui.try_send_response(message);
                        }
                    }
                    TextBoxMessage::CaretBrush(brush) => {
                        if &*self.caret_brush != brush {
                            self.caret_brush.set_value_and_mark_modified(brush.clone());
                            ui.try_send_response(message);
                        }
                    }
                    TextBoxMessage::TextCommitMode(mode) => {
                        if &*self.commit_mode != mode {
                            self.commit_mode.set_value_and_mark_modified(*mode);
                            ui.try_send_response(message);
                        }
                    }
                    TextBoxMessage::Multiline(multiline) => {
                        if &*self.multiline != multiline {
                            self.multiline.set_value_and_mark_modified(*multiline);
                            ui.try_send_response(message);
                        }
                    }
                    TextBoxMessage::Editable(editable) => {
                        if &*self.editable != editable {
                            self.editable.set_value_and_mark_modified(*editable);
                            if !editable {
                                self.clear_ime_preedit(ui);
                            }
                            ui.try_send_response(message);
                        }
                    }
                    TextBoxMessage::Padding(padding) => {
                        let mut formatted_text = self.formatted_text.borrow_mut();
                        if &*formatted_text.padding != padding {
                            formatted_text.padding.set_value_and_mark_modified(*padding);
                            ui.try_send_response(message);
                        }
                    }
                    TextBoxMessage::CornerRadius(corner_radius) => {
                        if *self.corner_radius != *corner_radius {
                            self.corner_radius
                                .set_value_and_mark_modified(*corner_radius);
                            ui.try_send_response(message);
                            self.invalidate_visual();
                        }
                    }
                }
            }
        }
    }
}

/// Placeholder builder.
pub enum EmptyTextPlaceholder<'a> {
    /// No placeholder is required.
    None,
    /// Simple constructor for text-based placeholders.
    Text(&'a str),
    /// Arbitrary widget (or any hierarchy of widgets).
    Widget(Handle<UiNode>),
}

impl<'a> EmptyTextPlaceholder<'a> {
    fn build(self, main_text: &str, ctx: &mut BuildContext) -> Handle<UiNode> {
        match self {
            EmptyTextPlaceholder::None => Handle::NONE,
            EmptyTextPlaceholder::Text(text) => TextBuilder::new(
                WidgetBuilder::new()
                    .with_visibility(main_text.is_empty())
                    .with_foreground(ctx.style.property(Style::BRUSH_LIGHTER)),
            )
            .with_text(text)
            .with_vertical_text_alignment(VerticalAlignment::Center)
            .build(ctx)
            .to_base(),
            EmptyTextPlaceholder::Widget(widget) => widget,
        }
    }
}

/// Text box builder creates new [`TextBox`] instances and adds them to the user interface.
pub struct TextBoxBuilder<'a> {
    widget_builder: WidgetBuilder,
    font: Option<FontResource>,
    text: String,
    caret_brush: Brush,
    selection_brush: Brush,
    filter: Option<TextBoxFilter>,
    vertical_alignment: VerticalAlignment,
    baseline_alignment: VerticalAlignment,
    horizontal_alignment: HorizontalAlignment,
    wrap: WrapMode,
    commit_mode: TextCommitMode,
    multiline: bool,
    editable: bool,
    mask_char: Option<char>,
    shadow: bool,
    shadow_brush: Brush,
    shadow_dilation: f32,
    shadow_offset: Vector2<f32>,
    skip_chars: Vec<char>,
    font_size: Option<StyledProperty<f32>>,
    padding: Thickness,
    placeholder: EmptyTextPlaceholder<'a>,
    corner_radius: f32,
    trim_text: bool,
}

impl<'a> TextBoxBuilder<'a> {
    /// Creates new text box widget builder with the base widget builder specified.
    pub fn new(widget_builder: WidgetBuilder) -> Self {
        Self {
            widget_builder,
            font: None,
            text: "".to_owned(),
            caret_brush: Brush::Solid(Color::WHITE),
            selection_brush: Brush::Solid(Color::opaque(80, 118, 178)),
            filter: None,
            vertical_alignment: VerticalAlignment::Top,
            baseline_alignment: VerticalAlignment::Bottom,
            horizontal_alignment: HorizontalAlignment::Left,
            wrap: WrapMode::NoWrap,
            commit_mode: TextCommitMode::LostFocusPlusEnter,
            multiline: false,
            editable: true,
            mask_char: None,
            shadow: false,
            shadow_brush: Brush::Solid(Color::BLACK),
            shadow_dilation: 1.0,
            shadow_offset: Vector2::new(1.0, 1.0),
            skip_chars: Default::default(),
            font_size: None,
            padding: Thickness {
                left: 5.0,
                top: 2.0,
                right: 5.0,
                bottom: 2.0,
            },
            placeholder: EmptyTextPlaceholder::None,
            corner_radius: 3.0,
            trim_text: false,
        }
    }

    /// Sets the desired font of the text box.
    pub fn with_font(mut self, font: FontResource) -> Self {
        self.font = Some(font);
        self
    }

    /// Sets the desired padding of the text box.
    pub fn with_padding(mut self, padding: Thickness) -> Self {
        self.padding = padding;
        self
    }

    /// Sets the desired text of the text box.
    pub fn with_text<P: AsRef<str>>(mut self, text: P) -> Self {
        text.as_ref().clone_into(&mut self.text);
        self
    }

    /// Sets the desired caret brush of the text box.
    pub fn with_caret_brush(mut self, brush: Brush) -> Self {
        self.caret_brush = brush;
        self
    }

    /// Sets the desired selection brush of the text box.
    pub fn with_selection_brush(mut self, brush: Brush) -> Self {
        self.selection_brush = brush;
        self
    }

    /// Sets the desired character filter of the text box. See [`FilterCallback`] for more info.
    pub fn with_filter(mut self, filter: TextBoxFilter) -> Self {
        self.filter = Some(filter);
        self
    }

    /// Sets the desired vertical text alignment of the text box.
    pub fn with_vertical_text_alignment(mut self, alignment: VerticalAlignment) -> Self {
        self.vertical_alignment = alignment;
        self
    }

    /// Sets the desired baseline alignment. Baseline alignment defines how the glyphs will be aligned
    /// in each line of the text.
    pub fn with_baseline_alignment(mut self, baseline_alignment: VerticalAlignment) -> Self {
        self.baseline_alignment = baseline_alignment;
        self
    }

    /// Sets the desired horizontal text alignment of the text box.
    pub fn with_horizontal_text_alignment(mut self, alignment: HorizontalAlignment) -> Self {
        self.horizontal_alignment = alignment;
        self
    }

    /// Sets the desired word wrapping of the text box.
    pub fn with_wrap(mut self, wrap: WrapMode) -> Self {
        self.wrap = wrap;
        self
    }

    /// Sets the desired text commit mode of the text box.
    pub fn with_text_commit_mode(mut self, mode: TextCommitMode) -> Self {
        self.commit_mode = mode;
        self
    }

    /// Enables or disables multiline mode of the text box.
    pub fn with_multiline(mut self, multiline: bool) -> Self {
        self.multiline = multiline;
        self
    }

    /// Enables or disables editing of the text box.
    pub fn with_editable(mut self, editable: bool) -> Self {
        self.editable = editable;
        self
    }

    /// Sets the desired height of the text.
    pub fn with_font_size(mut self, font_size: StyledProperty<f32>) -> Self {
        self.font_size = Some(font_size);
        self
    }

    /// Sets the desired masking character of the text box.
    pub fn with_mask_char(mut self, mask_char: Option<char>) -> Self {
        self.mask_char = mask_char;
        self
    }

    /// Whether the shadow enabled or not.
    pub fn with_shadow(mut self, shadow: bool) -> Self {
        self.shadow = shadow;
        self
    }

    /// Sets desired shadow brush. It will be used to render the shadow.
    pub fn with_shadow_brush(mut self, brush: Brush) -> Self {
        self.shadow_brush = brush;
        self
    }

    /// Sets desired shadow dilation in units. Keep in mind that the dilation is absolute,
    /// not percentage-based.
    pub fn with_shadow_dilation(mut self, thickness: f32) -> Self {
        self.shadow_dilation = thickness;
        self
    }

    /// Sets desired shadow offset in units.
    pub fn with_shadow_offset(mut self, offset: Vector2<f32>) -> Self {
        self.shadow_offset = offset;
        self
    }

    /// Sets desired set of characters that will be treated like whitespace during Ctrl+Arrow navigation
    /// (Ctrl+Left Arrow and Ctrl+Right Arrow). This could be useful to treat underscores like whitespaces,
    /// which in its turn could be useful for in-game consoles where commands usually separated using
    /// underscores (`like_this_one`).
    pub fn with_skip_chars(mut self, chars: Vec<char>) -> Self {
        self.skip_chars = chars;
        self
    }

    /// Sets the desired placeholder widget when the search bar is empty.
    pub fn with_empty_text_placeholder(mut self, placeholder: EmptyTextPlaceholder<'a>) -> Self {
        self.placeholder = placeholder;
        self
    }

    /// Sets the desired corner radius of the text box.
    pub fn with_corner_radius(mut self, corner_radius: f32) -> Self {
        self.corner_radius = corner_radius;
        self
    }

    /// A flag, that defines whether the formatted text should add ellipsis (…) to lines that goes
    /// outside provided bounds.
    pub fn with_trim_text(mut self, trim: bool) -> Self {
        self.trim_text = trim;
        self
    }

    /// Creates a new [`TextBox`] instance and adds it to the user interface.
    pub fn build(mut self, ctx: &mut BuildContext) -> Handle<TextBox> {
        let style = &ctx.style;

        if self.widget_builder.foreground.is_none() {
            self.widget_builder.foreground = Some(style.property(Style::BRUSH_TEXT));
        }
        if self.widget_builder.background.is_none() {
            self.widget_builder.background = Some(style.property(Style::BRUSH_DARKER));
        }
        if self.widget_builder.cursor.is_none() {
            self.widget_builder.cursor = Some(CursorIcon::Text);
        }
        let placeholder = self.placeholder.build(&self.text, ctx);
        if let Ok(placeholder_ref) = ctx.try_get_node_mut(placeholder) {
            placeholder_ref
                .hit_test_visibility
                .set_value_and_mark_modified(false);
            placeholder_ref.set_margin(self.padding);
        }

        let text_box = TextBox {
            widget: self
                .widget_builder
                .with_child(placeholder)
                .with_accepts_input(true)
                .with_need_update(true)
                .build(ctx),
            caret_position: Position::default().into(),
            caret_visible: false.into(),
            blink_timer: 0.0.into(),
            blink_interval: 0.5.into(),
            formatted_text: RefCell::new(
                FormattedTextBuilder::new(self.font.unwrap_or_else(|| ctx.default_font()))
                    .with_text(self.text)
                    .with_horizontal_alignment(self.horizontal_alignment)
                    .with_vertical_alignment(self.vertical_alignment)
                    .with_wrap(self.wrap)
                    .with_mask_char(self.mask_char)
                    .with_shadow(self.shadow)
                    .with_shadow_brush(self.shadow_brush)
                    .with_shadow_dilation(self.shadow_dilation)
                    .with_shadow_offset(self.shadow_offset)
                    .with_padding(self.padding)
                    .with_trim_text(self.trim_text)
                    .with_baseline_alignment(self.baseline_alignment)
                    .with_font_size(
                        self.font_size
                            .unwrap_or_else(|| ctx.style.property(Style::FONT_SIZE)),
                    )
                    .build(),
            ),
            selection_range: None.into(),
            selecting: false,
            before_click_position: Position::default(),
            selection_brush: self.selection_brush.into(),
            caret_brush: self.caret_brush.into(),
            has_focus: false,
            filter: self.filter,
            commit_mode: self.commit_mode.into(),
            multiline: self.multiline.into(),
            editable: self.editable.into(),
            view_position: Default::default(),
            skip_chars: self.skip_chars.into(),
            recent: Default::default(),
            placeholder,
            corner_radius: self.corner_radius.into(),
            ime_preedit: None,
        };

        ctx.add(text_box)
    }
}

#[cfg(test)]
mod test {
    use crate::text_box::TextBoxBuilder;
    use crate::{test::test_widget_deletion, widget::WidgetBuilder};

    #[cfg(target_os = "windows")]
    use super::*;
    #[cfg(target_os = "windows")]
    use crate::core::algebra::Matrix3;
    #[cfg(target_os = "windows")]
    use crate::message::{ButtonState, KeyboardModifiers, OsEvent};
    #[cfg(target_os = "windows")]
    use crate::test::UserInterfaceTestingExtension;

    #[cfg(target_os = "windows")]
    fn focused_box(text: &str, mode: TextCommitMode) -> (UserInterface, Handle<TextBox>) {
        let mut ui = UserInterface::new(Vector2::new(1200.0, 800.0));
        let handle = TextBoxBuilder::new(
            WidgetBuilder::new()
                .with_width(300.0)
                .with_height(30.0)
                .with_desired_position(Vector2::new(40.0, 40.0)),
        )
        .with_text(text)
        .with_text_commit_mode(mode)
        .build(&mut ui.build_ctx());
        ui.update(ui.screen_size(), 0.0, &Default::default());
        ui.send(handle, WidgetMessage::Focus);
        ui.poll_all_messages();
        (ui, handle)
    }

    #[cfg(target_os = "windows")]
    fn ime(ui: &mut UserInterface, event: ImeEvent) -> usize {
        ui.process_os_event(&OsEvent::Ime(event));
        ui.poll_and_count(|message| {
            message.direction() == MessageDirection::FromWidget
                && message.data::<TextMessage>().is_some()
        })
    }

    #[test]
    #[cfg(target_os = "windows")]
    fn ime_preedit_does_not_commit_inspector_values_or_enter() {
        let (mut ui, handle) = focused_box("Original", TextCommitMode::LostFocusPlusEnter);
        ime(&mut ui, ImeEvent::Enabled);
        assert_eq!(
            ime(&mut ui, ImeEvent::Preedit("nihao".into(), Some((5, 5)))),
            0
        );
        assert_eq!(ui[handle].text(), "Original");
        assert_eq!(ui[handle].ime_preview().unwrap().0.text(), "nihao");
        ui.process_os_event(&OsEvent::KeyboardInput {
            button: KeyCode::Enter,
            state: ButtonState::Pressed,
            text: "\r".into(),
        });
        assert_eq!(
            ui.poll_and_count(|message| message.data::<TextMessage>().is_some()),
            0
        );
        assert_eq!(ui[handle].text(), "Original");
    }

    #[test]
    #[cfg(target_os = "windows")]
    fn ime_preedit_and_cursor_area_follow_widget_style() {
        use crate::StyleResource;
        use fyrox_resource::untyped::ResourceKind;
        use uuid::Uuid;

        let (mut ui, handle) = focused_box("Original", TextCommitMode::Immediate);
        ime(&mut ui, ImeEvent::Enabled);
        ime(&mut ui, ImeEvent::Preedit("nihao".into(), Some((5, 5))));
        let original_width = ui[handle].ime_preview().unwrap().0.get_lines()[0].width;
        let font_size = 26.0;
        let style = StyleResource::new_ok(
            Uuid::new_v4(),
            ResourceKind::Embedded,
            Style::dark_style().with(Style::FONT_SIZE, font_size),
        );
        ui.send(handle, WidgetMessage::Style(style));
        ui.poll_all_messages();
        ui.update(ui.screen_size(), 0.0, &Default::default());

        let (preview, _, _) = ui[handle].ime_preview().unwrap();
        assert!(preview.get_lines()[0].width > original_width);
        let area = ui.ime_cursor_area().unwrap();
        assert!((area.h() - font_size).abs() < 0.01);
    }

    #[test]
    #[cfg(target_os = "windows")]
    fn ime_commit_is_atomic_and_ignores_shortcut_modifiers() {
        let (mut ui, handle) = focused_box("Original", TextCommitMode::Immediate);
        ime(&mut ui, ImeEvent::Enabled);
        ime(&mut ui, ImeEvent::Preedit("nihao".into(), Some((5, 5))));
        ui.process_os_event(&OsEvent::KeyboardModifiers(KeyboardModifiers {
            control: true,
            alt: true,
            ..Default::default()
        }));
        // winit sends an empty preedit immediately before Commit on Windows.
        assert_eq!(ime(&mut ui, ImeEvent::Preedit(String::new(), None)), 0);
        assert_eq!(ime(&mut ui, ImeEvent::Commit("中文🙂".into())), 1);
        assert_eq!(ui[handle].text(), "中文🙂");
        assert!(ui[handle].ime_preedit.is_none());
    }

    #[test]
    #[cfg(target_os = "windows")]
    fn ime_cancel_preserves_value_and_selection_and_handles_utf8_offsets() {
        let (mut ui, handle) = focused_box("Original", TextCommitMode::Immediate);
        let selection = *ui[handle].selection_range;
        ime(&mut ui, ImeEvent::Enabled);
        assert_eq!(
            ime(&mut ui, ImeEvent::Preedit("中文🙂".into(), Some((6, 10)))),
            0
        );
        let (_, range, caret) = ui[handle].ime_preview().unwrap();
        assert_eq!(range, 0..3);
        assert_eq!(caret.unwrap().offset, 3);
        assert_eq!(ime(&mut ui, ImeEvent::Disabled), 0);
        assert_eq!(ui[handle].text(), "Original");
        assert_eq!(*ui[handle].selection_range, selection);
        assert!(ui[handle].ime_preedit.is_none());
    }

    #[test]
    #[cfg(target_os = "windows")]
    fn ime_focus_change_discards_late_commit() {
        let (mut ui, first) = focused_box("First", TextCommitMode::Immediate);
        let second = TextBoxBuilder::new(WidgetBuilder::new().with_width(300.0).with_height(30.0))
            .with_text("Second")
            .build(&mut ui.build_ctx());
        ui.update(ui.screen_size(), 0.0, &Default::default());
        ime(&mut ui, ImeEvent::Enabled);
        ime(&mut ui, ImeEvent::Preedit("nihao".into(), Some((5, 5))));
        ui.send(second, WidgetMessage::Focus);
        ui.poll_all_messages();
        ime(&mut ui, ImeEvent::Commit("中文".into()));
        assert_eq!(ui[first].text(), "First");
        assert!(ui[first].ime_preedit.is_none());
        assert_eq!(ui[second].text(), "Second");
        ime(&mut ui, ImeEvent::Disabled);
        ime(&mut ui, ImeEvent::Enabled);
        ime(&mut ui, ImeEvent::Commit("新的中文".into()));
        assert_eq!(ui[second].text(), "新的中文");
    }

    #[test]
    #[cfg(target_os = "windows")]
    fn ime_window_blur_clears_composition_and_stuck_modifiers() {
        let (mut ui, handle) = focused_box("Original", TextCommitMode::Immediate);
        ime(&mut ui, ImeEvent::Enabled);
        ime(&mut ui, ImeEvent::Preedit("nihao".into(), Some((5, 5))));
        ui.process_os_event(&OsEvent::KeyboardModifiers(KeyboardModifiers {
            alt: true,
            control: true,
            shift: true,
            ..Default::default()
        }));
        ui.process_os_event(&OsEvent::Focused(false));
        ui.poll_all_messages();
        assert_eq!(ui.keyboard_modifiers(), KeyboardModifiers::default());
        assert!(ui[handle].ime_preedit.is_none());
        assert_eq!(ui[handle].text(), "Original");
    }

    #[test]
    #[cfg(target_os = "windows")]
    fn ime_cursor_area_tracks_dpi_and_text_scroll() {
        let (mut ui, handle) = focused_box("Some long text", TextCommitMode::Immediate);
        let original = ui.ime_cursor_area().unwrap();
        ui.send(
            ui.root(),
            WidgetMessage::LayoutTransform(Matrix3::new_scaling(1.5)),
        );
        ui.poll_all_messages();
        ui.update(ui.screen_size(), 0.0, &Default::default());
        let scaled = ui.ime_cursor_area().unwrap();
        assert!((scaled.x() - original.x() * 1.5).abs() < 0.01);
        let local_caret = ui[handle].caret_local_position() - *ui[handle].view_position;
        let expected = ui[handle]
            .visual_transform
            .transform_point(&Point2::from(local_caret));
        // Font supersampling can change vertical glyph metrics during relayout. The anchor
        // must follow the newly laid-out caret, rather than scaling stale glyph coordinates.
        assert!((scaled.y() - expected.y).abs() < 0.01);
        assert!((scaled.h() - original.h() * 1.5).abs() < 0.01);
        ui[handle].view_position.x += 10.0;
        let scrolled = ui.ime_cursor_area().unwrap();
        assert!((scrolled.x() - (scaled.x() - 15.0)).abs() < 0.01);
    }

    #[test]
    #[cfg(target_os = "windows")]
    fn ime_is_unavailable_for_readonly_disabled_or_hidden_fields() {
        let (mut ui, handle) = focused_box("Original", TextCommitMode::Immediate);
        assert!(ui.ime_cursor_area().is_some());
        ui.send(handle, TextBoxMessage::Editable(false));
        ui.poll_all_messages();
        assert!(ui.ime_cursor_area().is_none());
        ime(&mut ui, ImeEvent::Commit("中文".into()));
        assert_eq!(ui[handle].text(), "Original");
        ui.send(handle, TextBoxMessage::Editable(true));
        ui.send(handle, WidgetMessage::Enabled(false));
        ui.poll_all_messages();
        assert!(ui.ime_cursor_area().is_none());
        ui.send(handle, WidgetMessage::Enabled(true));
        ui.send(handle, WidgetMessage::Visibility(false));
        ui.poll_all_messages();
        ui.update(ui.screen_size(), 0.0, &Default::default());
        assert!(ui.ime_cursor_area().is_none());
    }

    #[test]
    #[cfg(target_os = "windows")]
    fn ime_rejected_commit_keeps_filtered_selection() {
        let (mut ui, handle) = focused_box("123", TextCommitMode::Immediate);
        ui[handle].filter = Some(TextBoxFilter(Arc::new(Mutex::new(|c: char| {
            c.is_ascii_digit()
        }))));
        ime(&mut ui, ImeEvent::Enabled);
        assert_eq!(ime(&mut ui, ImeEvent::Commit("中文".into())), 0);
        assert_eq!(ui[handle].text(), "123");
    }

    #[test]
    #[cfg(target_os = "windows")]
    fn ime_cancel_restores_scrolled_caret_and_normal_keyboard_input() {
        let (mut ui, handle) = focused_box("Original", TextCommitMode::Immediate);
        ime(&mut ui, ImeEvent::Enabled);
        let composition = "nihao".repeat(20);
        let cursor = composition.len();
        ime(
            &mut ui,
            ImeEvent::Preedit(composition, Some((cursor, cursor))),
        );
        assert!(ui[handle].view_position.x > 0.0);
        ime(&mut ui, ImeEvent::Disabled);
        assert_eq!(ui[handle].view_position.x, 0.0);
        ui.process_os_event(&OsEvent::KeyboardInput {
            button: KeyCode::KeyA,
            state: ButtonState::Pressed,
            text: "A".into(),
        });
        ui.poll_all_messages();
        assert_eq!(ui[handle].text(), "A");
    }

    #[test]
    #[cfg(target_os = "windows")]
    fn ime_multiline_commit_preserves_line_breaks() {
        let (mut ui, handle) = focused_box("Original", TextCommitMode::Immediate);
        ui.send(handle, TextBoxMessage::Multiline(true));
        ui.poll_all_messages();
        ime(&mut ui, ImeEvent::Enabled);
        assert_eq!(ime(&mut ui, ImeEvent::Commit("第一行\n第二行".into())), 1);
        assert_eq!(ui[handle].text(), "第一行\n第二行");
        assert_eq!(ui[handle].caret_position.line, 1);
    }

    #[test]
    fn test_deletion() {
        test_widget_deletion(|ctx| TextBoxBuilder::new(WidgetBuilder::new()).build(ctx));
    }
}
