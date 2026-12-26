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

use crate::settings::windows::WindowsSettings;
use crate::{
    Editor, Message, WidgetMessage, WrapMode,
    asset::preview::cache::IconRequest,
    fyrox::{
        asset::manager::ResourceManager,
        core::{
            color::Color,
            dyntype::DynTypeConstructorContainer,
            err,
            log::{Log, MessageKind},
            pool::{ErasedHandle, Handle},
            reflect::prelude::*,
        },
        engine::SerializationContext,
        graph::SceneGraph,
        gui::{
            self, BuildContext, HorizontalAlignment, Thickness, UiNode, UserInterface,
            VerticalAlignment,
            border::BorderBuilder,
            button::{Button, ButtonMessage},
            grid::{Column, GridBuilder, Row},
            inspector::{
                Inspector, InspectorBuilder, InspectorContext, InspectorContextArgs,
                InspectorEnvironment, InspectorEnvironmentContainer, InspectorError,
                InspectorMessage, PropertyChanged, editors::PropertyEditorDefinitionContainer,
            },
            message::{MessageDirection, UiMessage},
            scroll_viewer::{ScrollViewer, ScrollViewerBuilder, ScrollViewerMessage},
            searchbar::{SearchBar, SearchBarBuilder, SearchBarMessage},
            stack_panel::{StackPanel, StackPanelBuilder},
            style::{Style, resource::StyleResourceExt},
            text::{Text, TextBuilder, TextMessage},
            text_box::EmptyTextPlaceholder,
            utils::ImageButtonBuilder,
            widget::WidgetBuilder,
            window::{Window, WindowBuilder, WindowTitle},
        },
        material::Material,
        resource::model::Model,
        scene::{self, SceneContainer, graph::Graph, node::Node},
    },
    game_scene::{EntityInfo, GameScene, Selection},
    load_image,
    message::MessageSender,
    plugin::EditorPlugin,
    plugins::{
        absm::animation_container_ref,
        doc::ShowDocumentation,
        inspector::type_editor::{
            InspectorTypeEditor, InspectorTypeEditorContext, ResourceTypeEditor,
        },
    },
    scene::controller::SceneController,
    settings::{Settings, general::ScriptEditor},
    ui_scene::UiScene,
    utils::window_content,
};
use std::{any::Any, sync::Arc, sync::mpsc::Sender};

pub mod editors;
pub mod handlers;
pub mod type_editor;

#[derive(Clone, PartialEq, Reflect, Debug)]
#[reflect(type_uuid = "e617f0b6-fb5f-4e41-85c2-9dbb1869af30")]
pub struct AnimationDefinition {
    name: String,
    handle: ErasedHandle,
}

#[derive(Reflect, Debug)]
#[reflect(
    non_cloneable,
    non_comparable,
    type_uuid = "ff4bc6f3-a735-47d8-b455-f9fd6354bd5f"
)]
pub struct EditorEnvironment {
    pub resource_manager: ResourceManager,
    #[reflect(hidden)]
    pub serialization_context: Arc<SerializationContext>,
    #[reflect(hidden)]
    pub dyn_type_constructors: Arc<DynTypeConstructorContainer>,
    /// List of animations definitions (name + handle). It is filled only if current selection
    /// is `AnimationBlendingStateMachine`. The list is filled using ABSM's animation player.
    pub available_animations: Vec<AnimationDefinition>,
    pub sender: MessageSender,
    #[reflect(hidden)]
    pub icon_request_sender: Sender<IconRequest>,
    pub script_editor: ScriptEditor,
}

impl Clone for EditorEnvironment {
    fn clone(&self) -> Self {
        Self {
            resource_manager: self.resource_manager.clone(),
            serialization_context: self.serialization_context.clone(),
            dyn_type_constructors: self.dyn_type_constructors.clone(),
            available_animations: self.available_animations.clone(),
            sender: self.sender.clone(),
            icon_request_sender: self.icon_request_sender.clone(),
            script_editor: self.script_editor,
        }
    }
}

impl EditorEnvironment {
    pub fn try_get_from(
        environment: &Option<InspectorEnvironmentContainer>,
    ) -> Result<&Self, InspectorError> {
        let environment = &**environment.as_ref().ok_or(InspectorError::Custom(
            "Missing InspectorEnvironment".into(),
        ))?;
        (environment as &dyn Any)
            .downcast_ref::<Self>()
            .ok_or(InspectorError::Custom(format!(
                "Expected InspectorEnvironment to be EditorEnvironment, found: {}",
                environment.name(),
            )))
    }
}

impl InspectorEnvironment for EditorEnvironment {
    fn name(&self) -> String {
        format!("EditorEnvironment:{:?}", self.type_id())
    }
}

struct TypeEditorContainer {
    editor: Handle<UiNode>,
    type_editor: Box<dyn InspectorTypeEditor>,
}

impl TypeEditorContainer {
    fn new<T>(v: T) -> Self
    where
        T: InspectorTypeEditor,
    {
        Self {
            editor: Default::default(),
            type_editor: Box::new(v),
        }
    }
}

pub struct InspectorPlugin {
    pub(crate) window: Handle<Window>,
    pub inspector: Handle<Inspector>,
    pub head: Handle<StackPanel>,
    pub footer: Handle<UiNode>,
    search_bar: Handle<SearchBar>,
    warning_text: Handle<Text>,
    type_name_text: Handle<Text>,
    docs_button: Handle<Button>,
    filter_text: String,
    collapse_all: Handle<Button>,
    expand_all: Handle<Button>,
    type_editors: Vec<TypeEditorContainer>,
    scroll_viewer: Handle<ScrollViewer>,
    select_something_text: Handle<Text>,
}

fn fetch_available_animations(
    selection: &Selection,
    controller: &dyn SceneController,
    scenes: &SceneContainer,
) -> Vec<AnimationDefinition> {
    if let Some(ui_scene) = controller.downcast_ref::<UiScene>() {
        // TODO: Remove duplicated code.
        if let Some(absm_selection) = selection.as_absm::<UiNode>()
            && let Some((_, animation_player)) =
                animation_container_ref::<UserInterface, UiNode, gui::animation::AnimationPlayer>(
                    &ui_scene.ui,
                    absm_selection.absm_node_handle,
                )
        {
            return animation_player
                .pair_iter()
                .map(|(handle, anim)| AnimationDefinition {
                    name: anim.name().to_string(),
                    handle: handle.into(),
                })
                .collect();
        }
    }

    if let Some(game_scene) = controller.downcast_ref::<GameScene>()
        && let Some(absm_selection) = selection.as_absm()
        && let Some((_, animation_player)) =
            animation_container_ref::<Graph, Node, scene::animation::AnimationPlayer>(
                &scenes[game_scene.scene].graph,
                absm_selection.absm_node_handle,
            )
    {
        return animation_player
            .pair_iter()
            .map(|(handle, anim)| AnimationDefinition {
                name: anim.name().to_string(),
                handle: handle.into(),
            })
            .collect();
    }
    Default::default()
}

fn print_errors(sync_errors: &[InspectorError]) {
    for error in sync_errors {
        Log::writeln(
            MessageKind::Error,
            format!("Failed to sync property. Reason: {error:?}"),
        )
    }
}

fn is_out_of_sync(sync_errors: &[InspectorError]) -> bool {
    sync_errors.iter().any(|err| {
        if matches!(err, &InspectorError::OutOfSync) {
            true
        } else if let InspectorError::Group(group) = err {
            is_out_of_sync(group)
        } else {
            false
        }
    })
}

impl InspectorPlugin {
    pub const SCROLL_VIEWER: Uuid = uuid!("10988aaf-32ce-4899-87c0-f5a2e62ba037");

    pub fn new(ctx: &mut BuildContext) -> Self {
        let warning_text_str = "Multiple objects are selected, showing properties of the first object only!\
            Only common properties will be editable!";

        let head = StackPanelBuilder::new(WidgetBuilder::new().on_row(3)).build(ctx);
        let footer = BorderBuilder::new(WidgetBuilder::new().on_row(5))
            .build(ctx)
            .to_base();
        let inspector =
            InspectorBuilder::new(WidgetBuilder::new().with_margin(Thickness::uniform(3.0)))
                .build(ctx);

        let warning_text = TextBuilder::new(
            WidgetBuilder::new()
                .with_visibility(false)
                .with_margin(Thickness::left(4.0))
                .with_foreground(ctx.style.property(Style::BRUSH_ERROR))
                .on_row(0),
        )
        .with_wrap(WrapMode::Word)
        .with_text(warning_text_str)
        .build(ctx);

        let search_bar = SearchBarBuilder::new(
            WidgetBuilder::new()
                .on_column(0)
                .with_margin(Thickness::uniform(2.0)),
        )
        .with_empty_text_placeholder(EmptyTextPlaceholder::Text("Search for a property"))
        .build(ctx);

        let collapse_all;
        let expand_all;
        let navigation_block = GridBuilder::new(
            WidgetBuilder::new()
                .on_row(2)
                .with_child(search_bar)
                .with_child({
                    collapse_all = ImageButtonBuilder::default()
                        .with_image(load_image!("../../../resources/collapse.png").into())
                        .with_tooltip("Collapse Everything")
                        .on_column(1)
                        .build_button(ctx);
                    collapse_all
                })
                .with_child({
                    expand_all = ImageButtonBuilder::default()
                        .with_image(load_image!("../../../resources/expand.png").into())
                        .with_tooltip("Expand Everything")
                        .on_column(2)
                        .build_button(ctx);
                    expand_all
                }),
        )
        .add_column(Column::stretch())
        .add_column(Column::auto())
        .add_column(Column::auto())
        .add_row(Row::stretch())
        .build(ctx);

        let type_name_text = TextBuilder::new(
            WidgetBuilder::new()
                .with_margin(Thickness::uniform(4.0))
                .on_row(0)
                .on_column(0),
        )
        .with_wrap(WrapMode::NoWrap)
        .build(ctx);
        let docs_button = ImageButtonBuilder::default()
            .with_image_color(Color::YELLOW)
            .with_width(26.0)
            .with_height(26.0)
            .on_column(1)
            .with_image(load_image!("../../../resources/doc.png").into())
            .with_tooltip("Open Documentation")
            .with_tab_index(Some(0))
            .build_button(ctx);

        let select_something_text = TextBuilder::new(WidgetBuilder::new().on_row(0))
            .with_vertical_text_alignment(VerticalAlignment::Center)
            .with_horizontal_text_alignment(HorizontalAlignment::Center)
            .with_text("Select something to edit.")
            .build(ctx);

        let scroll_viewer;
        let content = GridBuilder::new(
            WidgetBuilder::new()
                .with_child(warning_text)
                .with_child(
                    GridBuilder::new(
                        WidgetBuilder::new()
                            .on_row(1)
                            .with_child(type_name_text)
                            .with_child(docs_button),
                    )
                    .add_row(Row::auto())
                    .add_column(Column::stretch())
                    .add_column(Column::auto())
                    .build(ctx),
                )
                .with_child(navigation_block)
                .with_child(head)
                .with_child({
                    scroll_viewer = ScrollViewerBuilder::new(
                        WidgetBuilder::new().with_id(Self::SCROLL_VIEWER).on_row(4),
                    )
                    .with_content(inspector)
                    .build(ctx);
                    scroll_viewer
                })
                .with_child(footer),
        )
        .add_row(Row::auto())
        .add_row(Row::auto())
        .add_row(Row::auto())
        .add_row(Row::auto())
        .add_row(Row::stretch())
        .add_row(Row::auto())
        .add_column(Column::stretch())
        .build(ctx);

        let content = GridBuilder::new(
            WidgetBuilder::new()
                .with_child(content)
                .with_child(select_something_text),
        )
        .add_row(Row::stretch())
        .add_column(Column::stretch())
        .build(ctx);

        let window =
            WindowBuilder::new(WidgetBuilder::new().with_name(WindowsSettings::INSPECTOR_TILE))
                .with_title(WindowTitle::text("Inspector"))
                .with_tab_label("Inspector")
                .with_content(content)
                .build(ctx);

        let type_editors = vec![
            TypeEditorContainer::new(ResourceTypeEditor::<UserInterface>::new("ui")),
            TypeEditorContainer::new(ResourceTypeEditor::<Model>::new("rgs")),
            TypeEditorContainer::new(ResourceTypeEditor::<Material>::new("material")),
        ];

        Self {
            window,
            inspector,
            head,
            warning_text,
            type_name_text,
            docs_button,
            filter_text: String::default(),
            collapse_all,
            expand_all,
            footer,
            search_bar,
            type_editors,
            scroll_viewer,
            select_something_text,
        }
    }

    fn sync_to(
        &mut self,
        obj: &dyn Reflect,
        ui: &mut UserInterface,
    ) -> Result<(), Vec<InspectorError>> {
        let ctx = ui[self.inspector].context().clone();
        ctx.sync(
            obj,
            ui,
            obj,
            0,
            true,
            Default::default(),
            Default::default(),
        )
    }

    fn change_context(
        &mut self,
        obj: &dyn Reflect,
        ui: &mut UserInterface,
        resource_manager: ResourceManager,
        serialization_context: Arc<SerializationContext>,
        dyn_type_constructors: Arc<DynTypeConstructorContainer>,
        available_animations: &[AnimationDefinition],
        sender: &MessageSender,
        icon_request_sender: Sender<IconRequest>,
        has_parent_object: bool,
        property_editors: Arc<PropertyEditorDefinitionContainer>,
        settings: &Settings,
    ) {
        let environment = Arc::new(EditorEnvironment {
            resource_manager,
            serialization_context,
            available_animations: available_animations.to_vec(),
            sender: sender.clone(),
            icon_request_sender,
            dyn_type_constructors,
            script_editor: settings.general.script_editor,
        });

        let context = InspectorContext::from_object(InspectorContextArgs {
            root_object: obj,
            object: obj,
            ctx: &mut ui.build_ctx(),
            definition_container: property_editors,
            environment: Some(InspectorEnvironmentContainer(environment)),
            layer_index: 0,
            generate_property_string_values: true,
            filter: Default::default(),
            name_column_width: 150.0,
            hide_name_column: false,
            base_path: Default::default(),
            has_parent_object,
        });

        ui.send(self.inspector, InspectorMessage::Context(context));
        ui.send_sync(
            self.type_name_text,
            TextMessage::Text(format!("Type Name: {}", obj.type_info_ref().type_name)),
        );
    }

    // TODO. This method will search for the first property with given name. Add support for
    // full property path.
    pub fn find_property_editor(&self, name: &str, ui: &UserInterface) -> Handle<UiNode> {
        fn find_property_editor_recursive(
            from: Handle<UiNode>,
            name: &str,
            ui: &UserInterface,
        ) -> Handle<UiNode> {
            let Ok(inspector) = &ui.try_get_of_type::<Inspector>(from) else {
                return Handle::NONE;
            };
            for prop in inspector.context.entries.iter() {
                if prop.property_name == name {
                    return prop.property_editor;
                } else {
                    if let Some((h, _)) =
                        ui.find_from_root(&mut |v| v.cast::<Inspector>().is_some())
                    {
                        let editor = find_property_editor_recursive(h, name, ui);
                        if editor.is_some() {
                            return editor;
                        }
                    }
                }
            }
            Handle::NONE
        }
        find_property_editor_recursive(self.inspector.to_base(), name, ui)
    }

    pub fn scroll_to_property(&self, name: &str, ui: &UserInterface) {
        let property_editor = self.find_property_editor(name, ui);
        if property_editor.is_some() {
            ui.send(
                self.scroll_viewer,
                ScrollViewerMessage::BringIntoView(property_editor),
            );
        }
    }

    fn set_controls_visibility(&self, visibility: bool, ui: &UserInterface) {
        ui.broadcast(
            [
                self.type_name_text.to_base(),
                self.search_bar.to_base(),
                self.collapse_all.to_base(),
                self.expand_all.to_base(),
                self.docs_button.to_base(),
                self.inspector.to_base(),
            ],
            WidgetMessage::Visibility(visibility),
        );
        ui.send(
            self.select_something_text,
            WidgetMessage::Visibility(!visibility),
        );
    }

    fn clear(&self, ui: &UserInterface) {
        ui.send(
            self.inspector,
            InspectorMessage::Context(Default::default()),
        );
    }

    fn apply_filter(&self, editor: &Editor) {
        let ui = editor.engine.user_interfaces.first();
        ui[self.inspector].apply_filter(&self.filter_text, ui);
    }

    fn type_editor(&mut self, entity_info: EntityInfo) -> Option<&mut TypeEditorContainer> {
        self.type_editors
            .iter_mut()
            .find(|e| e.type_editor.supports_type(entity_info.clone()))
    }

    fn has_type_editor(&mut self, entity_info: EntityInfo) -> bool {
        self.type_editor(entity_info).is_some()
    }

    fn handle_ui_message_by_type_editors(&mut self, message: &mut UiMessage, editor: &mut Editor) {
        let entry = editor.scenes.current_scene_entry_mut();
        let ui = editor.engine.user_interfaces.first_mut();
        for type_editor in self.type_editors.iter_mut() {
            if type_editor.editor.is_none() {
                continue;
            }
            entry.selection.first_selected_entity(
                &*entry.controller,
                &editor.engine.scenes,
                &mut |entity_info| {
                    type_editor.type_editor.on_ui_message(
                        message,
                        InspectorTypeEditorContext {
                            entity_info,
                            ui,
                            resource_manager: &editor.engine.resource_manager,
                            message_sender: &editor.message_sender,
                        },
                    );
                },
            );
        }
    }

    fn on_copy_value_clicked(&self, editor: &mut Editor, path: &str) {
        let entry = editor.scenes.current_scene_entry_mut();
        entry.selection.first_selected_entity(
            &*entry.controller,
            &editor.engine.scenes,
            &mut |entity_info| {
                entity_info
                    .entity
                    .resolve_path(path, &mut |result| match result {
                        Ok(result) => {
                            editor.clipboard.replace_content(result.try_clone_box());
                        }
                        Err(err) => {
                            err!(
                                "Failed to resolve property on attempt to \
                                                copy value at path {path}. Reason: {err:?}"
                            );
                        }
                    });
            },
        );
    }

    fn on_paste_value_clicked(&self, editor: &mut Editor, dest: &str) {
        if let Some(value) = editor.clipboard.content_ref_raw() {
            editor
                .scenes
                .current_scene_entry_mut()
                .selection
                .paste_property(dest, value, &editor.message_sender);
        }
    }

    fn on_property_context_menu_opened(
        &self,
        message: &UiMessage,
        editor: &mut Editor,
        path: &str,
    ) {
        let entry = editor.scenes.current_scene_entry_mut();

        let mut can_paste = false;
        let mut can_clone = false;

        // TODO: This could work incorrectly in case of multiselection of objects
        // of different types.
        entry.selection.first_selected_entity(
            &*entry.controller,
            &editor.engine.scenes,
            &mut |entity_info| {
                entity_info
                    .entity
                    .resolve_path(path, &mut |result| match result {
                        Ok(property) => {
                            can_clone = property.try_clone_box().is_some();

                            if let Some(value) = editor.clipboard.content_ref_raw() {
                                can_paste = property.type_id() == value.type_id();
                            }
                        }
                        Err(err) => {
                            err!(
                                "Failed to resolve property on attempt to fetch \
                                                status at path {path}. Reason: {err:?}"
                            );
                        }
                    });
            },
        );

        editor.engine.user_interfaces.first().send(
            message.destination(),
            InspectorMessage::PropertyContextMenuStatus {
                can_clone,
                can_paste,
            },
        )
    }

    fn on_property_changed(&self, editor: &mut Editor, args: &PropertyChanged) {
        let entry = editor.scenes.current_scene_entry_mut();
        entry.selection.on_property_changed(
            &mut *entry.controller,
            args,
            &mut editor.engine,
            &editor.message_sender,
        );
    }

    fn on_inspector_message(
        &mut self,
        msg: &InspectorMessage,
        message: &UiMessage,
        editor: &mut Editor,
    ) {
        fn is_sub_inspector_message(
            inspector: Handle<Inspector>,
            ui: &UserInterface,
            message: &UiMessage,
        ) -> bool {
            let src = message.destination();
            ui.try_get(src)
                .is_ok_and(|src_node| src_node.cast::<Inspector>().is_some())
                && ui.is_node_child_of(src, inspector)
        }

        let is_from_inspector = message.destination() == self.inspector;
        let is_from_subinspector = is_sub_inspector_message(
            self.inspector,
            editor.engine.user_interfaces.first(),
            message,
        );

        match msg {
            InspectorMessage::PropertyChanged(args) if is_from_inspector => {
                self.on_property_changed(editor, args);
            }
            InspectorMessage::CopyValue { path } if is_from_inspector || is_from_subinspector => {
                self.on_copy_value_clicked(editor, path);
            }
            InspectorMessage::PasteValue { dest } if is_from_inspector || is_from_subinspector => {
                self.on_paste_value_clicked(editor, dest);
            }
            InspectorMessage::PropertyContextMenuOpened { path }
                if is_from_inspector || is_from_subinspector =>
            {
                self.on_property_context_menu_opened(message, editor, path);
            }
            _ => (),
        }
    }
}

impl EditorPlugin for InspectorPlugin {
    fn on_sync_to_model(&mut self, editor: &mut Editor) {
        let ui = editor.engine.user_interfaces.first_mut();

        let entry = editor.scenes.current_scene_entry_mut();

        let mut need_clear = true;
        let mut controls_active = false;

        ui.send(
            self.warning_text,
            WidgetMessage::Visibility(entry.selection.len() > 1),
        );

        entry.selection.first_selected_entity(
            &*entry.controller,
            &editor.engine.scenes,
            &mut |entity_info| {
                if !self.has_type_editor(entity_info.clone()) {
                    let EntityInfo {
                        entity,
                        has_inheritance_parent,
                        read_only,
                        ..
                    } = entity_info;
                    if let Err(errors) = self.sync_to(entity, ui) {
                        if is_out_of_sync(&errors) {
                            let available_animations = fetch_available_animations(
                                &entry.selection,
                                &*entry.controller,
                                &editor.engine.scenes,
                            );

                            self.change_context(
                                entity,
                                ui,
                                editor.engine.resource_manager.clone(),
                                editor.engine.serialization_context.clone(),
                                editor.engine.dyn_type_constructors.clone(),
                                &available_animations,
                                &editor.message_sender,
                                editor.asset_browser.preview_sender.clone(),
                                has_inheritance_parent,
                                editor.property_editors.clone(),
                                &editor.settings,
                            );

                            need_clear = false;
                            controls_active = true;
                        } else {
                            print_errors(&errors);
                        }
                    } else {
                        need_clear = false;
                        controls_active = true;
                    }
                    for widget in [self.inspector.to_base::<UiNode>(), self.head.to_base()] {
                        ui.send(widget, WidgetMessage::Enabled(!read_only));
                    }
                } else {
                    controls_active = true;
                }
            },
        );

        if need_clear {
            self.clear(ui);
        }
        self.set_controls_visibility(controls_active, ui);
    }

    fn on_mode_changed(&mut self, editor: &mut Editor) {
        let ui = editor.engine.user_interfaces.first();

        ui.send(
            window_content(self.window, ui),
            WidgetMessage::Enabled(editor.mode.is_edit()),
        );
    }

    fn on_message(&mut self, message: &Message, editor: &mut Editor) {
        if let Message::SelectionChanged { .. } = message {
            let ui = editor.engine.user_interfaces.first_mut();
            let entry = editor.scenes.current_scene_entry_mut();
            entry.selection.first_selected_entity(
                &*entry.controller,
                &editor.engine.scenes,
                &mut |entity_info| {
                    for type_editor_container in self.type_editors.iter_mut() {
                        type_editor_container
                            .type_editor
                            .destroy_ui(InspectorTypeEditorContext {
                                entity_info: entity_info.clone(),
                                ui,
                                resource_manager: &editor.engine.resource_manager,
                                message_sender: &editor.message_sender,
                            });
                        type_editor_container.editor = Handle::NONE;
                    }
                    if let Some(type_editor_container) = self.type_editor(entity_info.clone()) {
                        type_editor_container.editor = type_editor_container.type_editor.create_ui(
                            InspectorTypeEditorContext {
                                entity_info,
                                ui,
                                resource_manager: &editor.engine.resource_manager,
                                message_sender: &editor.message_sender,
                            },
                        );
                        ui.send(
                            type_editor_container.editor,
                            WidgetMessage::LinkWith(self.head.to_base()),
                        );
                    }
                },
            );
        }
    }

    fn on_ui_message(&mut self, message: &mut UiMessage, editor: &mut Editor) {
        self.handle_ui_message_by_type_editors(message, editor);

        if let Some(msg) = message.data::<InspectorMessage>()
            && message.direction() == MessageDirection::FromWidget
        {
            self.on_inspector_message(msg, message, editor);
        } else if let Some(ButtonMessage::Click) = message.data_from(self.docs_button) {
            let entry = editor.scenes.current_scene_entry_mut();
            if let Some(doc) = entry
                .selection
                .provide_docs(&*entry.controller, &editor.engine)
            {
                editor.message_sender.send_any(ShowDocumentation(doc));
            }
        } else if let Some(ButtonMessage::Click) = message.data_from(self.expand_all) {
            let ui = editor.engine.user_interfaces.first();
            ui.send(self.inspector, InspectorMessage::ExpandAll);
        } else if let Some(ButtonMessage::Click) = message.data_from(self.collapse_all) {
            let ui = editor.engine.user_interfaces.first();
            ui.send(self.inspector, InspectorMessage::CollapseAll);
        } else if let Some(SearchBarMessage::Text(search_text)) = message.data_from(self.search_bar)
        {
            self.filter_text = search_text.to_lowercase();
            self.apply_filter(editor);
        } else if let Some(InspectorMessage::ContextChanged) = message.data_from(self.inspector) {
            self.apply_filter(editor);
        }
    }
}
