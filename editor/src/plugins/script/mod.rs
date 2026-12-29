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

use crate::{
    Editor,
    fyrox::{
        core::{color::Color, pool::Handle},
        gui::{
            BuildContext, HorizontalAlignment, Orientation, Thickness, UserInterface,
            VerticalAlignment,
            button::{Button, ButtonBuilder, ButtonMessage},
            formatted_text::WrapMode,
            grid::{Column, GridBuilder, Row},
            message::UiMessage,
            stack_panel::StackPanelBuilder,
            style::{self, resource::StyleResourceExt},
            text::{Text, TextBuilder, TextMessage},
            text_box::{TextBox, TextBoxBuilder, TextCommitMode},
            utils::{ImageButtonBuilder, make_simple_tooltip},
            widget::{WidgetBuilder, WidgetMessage},
            window::{Window, WindowAlignment, WindowBuilder, WindowMessage, WindowTitle},
        },
    },
    game_scene::GameScene,
    load_image,
    plugin::EditorPlugin,
};
use fyrox_template_core::{SCRIPT_DIR, SCRIPT_EXTENSION};
use std::path::Path;

pub struct ScriptWizard {
    pub window: Handle<Window>,
    create: Handle<Button>,
    cancel: Handle<Button>,
    name_field: Handle<TextBox>,
    name: String,
    validation_text: Handle<Text>,
    full_project_path: Handle<Text>,
}

#[allow(clippy::too_many_arguments)]
fn make_button(
    text: &str,
    width: f32,
    height: f32,
    tab_index: usize,
    row: usize,
    column: usize,
    tooltip: Option<&str>,
    ctx: &mut BuildContext,
) -> Handle<Button> {
    let mut widget_builder = WidgetBuilder::new()
        .on_row(row)
        .on_column(column)
        .with_width(width)
        .with_height(height)
        .with_tab_index(Some(tab_index))
        .with_margin(Thickness::uniform(1.0));

    if let Some(tooltip) = tooltip {
        widget_builder = widget_builder.with_tooltip(make_simple_tooltip(ctx, tooltip));
    }

    ButtonBuilder::new(widget_builder)
        .with_content(
            TextBuilder::new(WidgetBuilder::new())
                .with_text(text)
                .with_font_size(16.0.into())
                .with_vertical_text_alignment(VerticalAlignment::Center)
                .with_horizontal_text_alignment(HorizontalAlignment::Center)
                .build(ctx),
        )
        .build(ctx)
}

fn make_text(text: &str, row: usize, ctx: &mut BuildContext) -> Handle<Text> {
    TextBuilder::new(
        WidgetBuilder::new()
            .with_vertical_alignment(VerticalAlignment::Center)
            .with_margin(Thickness {
                left: 5.0,
                top: 1.0,
                right: 1.0,
                bottom: 1.0,
            })
            .on_row(row),
    )
    .with_text(text)
    .build(ctx)
}

fn full_script_path(name: &str) -> String {
    let working_dir = std::env::current_dir()
        .unwrap_or_default()
        .canonicalize()
        .unwrap_or_default();
    working_dir
        .join(SCRIPT_DIR)
        .join(name)
        .to_string_lossy()
        .to_string()
        + "."
        + SCRIPT_EXTENSION
}

impl ScriptWizard {
    pub fn new(ctx: &mut BuildContext) -> Self {
        let name = String::from("MyScript");

        let name_field = TextBoxBuilder::new(
            WidgetBuilder::new()
                .with_margin(Thickness::uniform(2.0))
                .on_row(0)
                .on_column(1),
        )
        .with_text_commit_mode(TextCommitMode::Immediate)
        .with_text("MyScript")
        .build(ctx);

        let note_text = TextBuilder::new(WidgetBuilder::new().with_margin(Thickness::uniform(2.0)))
            .with_text(
                "This wizard will create a separate module (.rs file) in the root \
            of the source folder of your game project. IMPORTANT: You must manually register the \
            module in your project and recompile the editor (or rebuild the game only in \
            hot-reload mode).",
            )
            .with_wrap(WrapMode::Word)
            .build(ctx);

        let create = make_button("Create", 100.0, 22.0, 0, 0, 0, None, ctx);
        let cancel = make_button("Cancel", 100.0, 22.0, 0, 0, 0, None, ctx);
        let buttons = StackPanelBuilder::new(
            WidgetBuilder::new()
                .on_row(3)
                .with_horizontal_alignment(HorizontalAlignment::Right)
                .with_vertical_alignment(VerticalAlignment::Bottom)
                .with_child(create)
                .with_child(cancel),
        )
        .with_orientation(Orientation::Horizontal)
        .build(ctx);

        let full_script_path = TextBuilder::new(
            WidgetBuilder::new()
                .with_margin(Thickness::uniform(1.0))
                .on_row(1)
                .on_column(1),
        )
        .with_text(full_script_path(&name))
        .build(ctx);

        let grid = GridBuilder::new(
            WidgetBuilder::new()
                .on_row(1)
                .with_child(make_text("Name", 0, ctx))
                .with_child(name_field)
                .with_child(make_text("Script Path", 1, ctx))
                .with_child(full_script_path),
        )
        .add_row(Row::auto())
        .add_row(Row::auto())
        .add_row(Row::stretch())
        .add_column(Column::strict(120.0))
        .add_column(Column::stretch())
        .build(ctx);

        let validation_text = TextBuilder::new(
            WidgetBuilder::new()
                .on_row(2)
                .with_foreground(ctx.style.property(style::Style::BRUSH_ERROR)),
        )
        .with_font_size(12.0.into())
        .with_wrap(WrapMode::Word)
        .build(ctx);

        let outer_grid = GridBuilder::new(
            WidgetBuilder::new()
                .with_child(note_text)
                .with_child(grid)
                .with_child(validation_text)
                .with_child(buttons),
        )
        .add_row(Row::auto())
        .add_row(Row::auto())
        .add_row(Row::auto())
        .add_row(Row::stretch())
        .add_column(Column::stretch())
        .build(ctx);

        let window = WindowBuilder::new(WidgetBuilder::new().with_width(450.0).with_height(170.0))
            .with_content(outer_grid)
            .open(false)
            .with_title(WindowTitle::text("Script Wizard"))
            .build(ctx);

        ctx.inner().send(
            window,
            WindowMessage::Open {
                alignment: WindowAlignment::Center,
                modal: true,
                focus_content: true,
            },
        );

        Self {
            window,
            name,
            create,
            cancel,
            name_field,
            validation_text,
            full_project_path: full_script_path,
        }
    }

    fn close_and_remove(&self, ui: &UserInterface) {
        ui.send(self.window, WindowMessage::Close);
        ui.send(self.window, WidgetMessage::Remove);
    }

    fn validate(&self, ui: &UserInterface) {
        let is_valid = match fyrox_template_core::check_name(&self.name) {
            Ok(_) => {
                if Path::new(&full_script_path(&self.name)).exists() {
                    ui.send(
                        self.validation_text,
                        TextMessage::Text(format!(
                            "The script with {} name already exist!",
                            self.name
                        )),
                    );
                    false
                } else {
                    true
                }
            }
            Err(err) => {
                ui.send(self.validation_text, TextMessage::Text(err.to_string()));
                false
            }
        };

        ui.send(self.validation_text, WidgetMessage::Visibility(!is_valid));
        ui.send(self.create, WidgetMessage::Enabled(is_valid));
    }

    fn update_full_project_path(&self, ui: &UserInterface) {
        let full_path = full_script_path(&self.name);
        ui.send(self.full_project_path, TextMessage::Text(full_path))
    }

    pub fn handle_ui_message(mut self, message: &UiMessage, ui: &UserInterface) -> Option<Self> {
        if let Some(ButtonMessage::Click) = message.data() {
            if message.destination() == self.create {
                let _ = fyrox_template_core::init_script(Path::new("./"), &self.name);
                self.close_and_remove(ui);
                return None;
            } else if message.destination() == self.cancel {
                self.close_and_remove(ui);
                return None;
            }
        } else if let Some(TextMessage::Text(text)) = message.data_from(self.name_field) {
            self.name.clone_from(text);
            self.validate(ui);
            self.update_full_project_path(ui);
        }
        Some(self)
    }
}

#[derive(Default)]
pub struct ScriptPlugin {
    add_script: Handle<Button>,
    wizard: Option<ScriptWizard>,
}

impl EditorPlugin for ScriptPlugin {
    fn on_sync_to_model(&mut self, editor: &mut Editor) {
        let ui = editor.engine.user_interfaces.first_mut();

        if editor
            .scenes
            .current_scene_entry_ref()
            .controller
            .downcast_ref::<GameScene>()
            .is_some()
        {
            if self.add_script.is_none() {
                self.add_script = ImageButtonBuilder::default()
                    .with_image_color(Color::DEEP_SKY_BLUE)
                    .on_column(1)
                    .with_image(load_image!("script.png").into())
                    .with_tooltip("Add Script")
                    .with_image_size(16.0)
                    .with_size(26.0)
                    .build_button(&mut ui.build_ctx());

                ui.send(
                    self.add_script,
                    WidgetMessage::link_with(editor.scene_viewer.toolbar()),
                )
            }
        } else {
            ui.send(self.add_script, WidgetMessage::Remove);
            self.add_script = Handle::NONE;
        }
    }

    fn on_ui_message(&mut self, message: &mut UiMessage, editor: &mut Editor) {
        let ui = editor.engine.user_interfaces.first_mut();
        if let Some(ButtonMessage::Click) = message.data_from(self.add_script) {
            self.wizard = Some(ScriptWizard::new(&mut ui.build_ctx()));
        }
        if let Some(wizard) = self.wizard.take() {
            self.wizard = wizard.handle_ui_message(message, ui);
        }
    }
}
