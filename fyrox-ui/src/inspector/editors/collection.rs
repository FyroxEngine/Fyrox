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

use crate::inspector::FieldAction::InspectableAction;
use crate::inspector::{HEADER_MARGIN, InspectorEnvironmentContainer, LAYER_OFFSET};
use crate::{
    BuildContext, Control, HorizontalAlignment, Thickness, UiNode, UserInterface,
    VerticalAlignment,
    button::{Button, ButtonMessage},
    core::{
        PhantomDataSendSync, color::Color, pool::Handle, reflect::prelude::*, visitor::prelude::*,
    },
    expander::{Expander, ExpanderMessage},
    grid::{Column, GridBuilder, Row},
    inspector::{
        CollectionAction, FieldAction, InspectorError, ObjectValue, PropertyChanged,
        PropertyFilter,
        editors::{
            PropertyEditorBuildContext, PropertyEditorDefinition,
            PropertyEditorDefinitionContainer, PropertyEditorInstance,
            PropertyEditorMessageContext, PropertyEditorTranslationContext,
        },
        make_expander_container, make_property_margin,
    },
    message::{DeliveryMode, MessageData, MessageDirection, UiMessage},
    resources,
    stack_panel::{StackPanel, StackPanelBuilder},
    utils::ImageButtonBuilder,
    widget::{Widget, WidgetBuilder, WidgetMessage},
};
use fyrox_graph::SceneGraph;
use std::{
    any::TypeId,
    fmt::Debug,
    marker::PhantomData,
    ops::{Deref, DerefMut},
    sync::Arc,
};

#[derive(Clone, Debug, PartialEq, Default, Visit, Reflect)]
#[reflect(type_uuid = "88d3a376-37db-4dbb-bdaf-794f82970690")]
pub struct Item {
    editor_instance: Handle<UiNode>,
    container: Handle<UiNode>,
    remove: Handle<Button>,
}

pub trait CollectionItem: Clone + PartialEq + Reflect + Default + Send + 'static {}

impl<T> CollectionItem for T where T: Clone + PartialEq + Reflect + Default + Send + 'static {}

#[derive(Debug, Visit, PartialEq, Reflect)]
#[reflect(
    derived_type = "UiNode",
    type_uuid = "316b0319-f8ee-4b63-9ed9-3f59a857e2bc"
)]
pub struct CollectionEditor<T: CollectionItem> {
    pub widget: Widget,
    pub add: Handle<Button>,
    pub items: Vec<Item>,
    pub panel: Handle<StackPanel>,
    #[visit(skip)]
    #[reflect(hidden)]
    pub layer_index: usize,
    #[reflect(hidden)]
    #[visit(skip)]
    pub phantom: PhantomData<T>,
}

impl<T: CollectionItem> Clone for CollectionEditor<T> {
    fn clone(&self) -> Self {
        Self {
            widget: self.widget.clone(),
            add: self.add,
            items: self.items.clone(),
            panel: self.panel,
            layer_index: self.layer_index,
            phantom: PhantomData,
        }
    }
}

impl<T: CollectionItem> Deref for CollectionEditor<T> {
    type Target = Widget;

    fn deref(&self) -> &Self::Target {
        &self.widget
    }
}

impl<T: CollectionItem> DerefMut for CollectionEditor<T> {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.widget
    }
}

#[derive(Debug, PartialEq, Clone)]
pub enum CollectionEditorMessage {
    Items(Vec<Item>),
    ItemChanged { index: usize, message: UiMessage },
}
impl MessageData for CollectionEditorMessage {}

impl<T: CollectionItem> Control for CollectionEditor<T> {
    fn handle_routed_message(&mut self, ui: &mut UserInterface, message: &mut UiMessage) {
        self.widget.handle_routed_message(ui, message);

        if let Some(ButtonMessage::Click) = message.data::<ButtonMessage>() {
            if let Some(index) = self
                .items
                .iter()
                .position(|i| message.destination() == i.remove)
            {
                ui.post(self.handle, CollectionAction::Remove(index));
            }
        } else if let Some(msg) = message.data::<CollectionEditorMessage>() {
            if message.destination == self.handle
                && let CollectionEditorMessage::Items(items) = msg
            {
                let views = create_item_views(items, &mut ui.build_ctx());

                for old_item in ui[self.panel].children() {
                    ui.send(*old_item, WidgetMessage::Remove);
                }

                for view in views {
                    ui.send(view, WidgetMessage::link_with(self.panel));
                }

                self.items.clone_from(items);
            }
        } else if let Some(index) = self
            .items
            .iter()
            .position(|i| i.editor_instance == message.destination())
        {
            ui.post(
                self.handle,
                CollectionEditorMessage::ItemChanged {
                    index,
                    message: message.clone(),
                },
            );
        }
    }

    fn preview_message(&self, ui: &UserInterface, message: &mut UiMessage) {
        if let Some(ButtonMessage::Click) = message.data::<ButtonMessage>()
            && message.destination() == self.add
        {
            ui.post(
                self.handle,
                CollectionAction::Add(ObjectValue {
                    value: Box::<T>::default(),
                }),
            )
        }
    }
}

pub struct CollectionEditorBuilder<'a, T, I>
where
    T: CollectionItem,
    I: IntoIterator<Item = &'a T>,
{
    widget_builder: WidgetBuilder,
    collection: Option<I>,
    environment: Option<InspectorEnvironmentContainer>,
    definition_container: Option<Arc<PropertyEditorDefinitionContainer>>,
    add: Handle<Button>,
    layer_index: usize,
    generate_property_string_values: bool,
    filter: PropertyFilter,
    immutable_collection: bool,
}

fn create_item_views(items: &[Item], ctx: &mut BuildContext) -> Vec<Handle<UiNode>> {
    items
        .iter()
        .map(|item| {
            GridBuilder::new(
                WidgetBuilder::new()
                    .with_child(item.container)
                    .with_child(item.remove),
            )
            .add_row(Row::stretch())
            .add_column(Column::stretch())
            .add_column(Column::auto())
            .build(ctx)
            .to_base()
        })
        .collect::<Vec<_>>()
}

fn create_items<'a, 'b, T, I>(
    iter: I,
    object: &'a dyn Reflect,
    environment: Option<InspectorEnvironmentContainer>,
    definition_container: Arc<PropertyEditorDefinitionContainer>,
    property_info: &FieldRef<'a, 'b>,
    ctx: &mut BuildContext,
    layer_index: usize,
    generate_property_string_values: bool,
    filter: PropertyFilter,
    immutable_collection: bool,
    name_column_width: f32,
    hide_name_column: bool,
    base_path: String,
    has_parent_object: bool,
) -> Result<Vec<Item>, InspectorError>
where
    T: CollectionItem,
    I: IntoIterator<Item = &'a T>,
{
    let mut items = Vec::new();

    for (index, item) in iter.into_iter().enumerate() {
        if let Some(definition) = definition_container.get::<T>() {
            let name = format!("{}[{index}]", property_info.name);
            let display_name = format!("{}[{index}]", property_info.display_name);

            let proxy_property_info = FieldRef {
                metadata: &FieldMetadata {
                    name: &name,
                    display_name: &display_name,
                    read_only: property_info.read_only,
                    immutable_collection: property_info.immutable_collection,
                    min_value: property_info.min_value,
                    max_value: property_info.max_value,
                    step: property_info.step,
                    precision: property_info.precision,
                    tag: property_info.tag,
                    doc: property_info.doc,
                },
                value: item,
            };

            let editor_instance =
                definition
                    .property_editor
                    .create_instance(PropertyEditorBuildContext {
                        root_object: object,
                        build_context: ctx,
                        property_info: &proxy_property_info,
                        environment: environment.clone(),
                        definition_container: definition_container.clone(),
                        layer_index: layer_index + 1,
                        generate_property_string_values,
                        filter: filter.clone(),
                        name_column_width,
                        hide_name_column,
                        base_path: format!("{base_path}[{index}]"),
                        has_parent_object,
                    })?;

            let remove = ImageButtonBuilder::default()
                .with_tooltip(format!("Remove {display_name} Item").as_str())
                .with_image_color(Color::opaque(200, 0, 0))
                .with_visibility(!immutable_collection)
                .with_vertical_alignment(VerticalAlignment::Stretch)
                .with_horizontal_alignment(HorizontalAlignment::Right)
                .on_column(1)
                .with_image_size(12.0)
                .with_width(18.0)
                .with_image(resources::REMOVE.resource_opt().into())
                .build_button(ctx);

            match editor_instance {
                PropertyEditorInstance::Simple { editor } => {
                    ctx[editor].set_margin(make_property_margin(
                        name_column_width - LAYER_OFFSET - HEADER_MARGIN.left,
                        0,
                    ));

                    let container = make_expander_container(
                        layer_index + 1,
                        display_name.as_str(),
                        property_info.doc,
                        remove,
                        editor_instance.container(),
                        name_column_width,
                        hide_name_column,
                        None,
                        item.type_info_ref().type_name,
                        ctx,
                    );

                    items.push(Item {
                        editor_instance: editor_instance.editor(),
                        container,
                        remove,
                    });
                }
                PropertyEditorInstance::Custom { container, editor } => {
                    items.push(Item {
                        editor_instance: editor,
                        container,
                        remove,
                    });
                }
            }
        } else {
            return Err(InspectorError::Custom(format!(
                "Missing property editor of type {}",
                std::any::type_name::<T>()
            )));
        }
    }

    Ok(items)
}

impl<'a, T, I> CollectionEditorBuilder<'a, T, I>
where
    T: CollectionItem,
    I: IntoIterator<Item = &'a T>,
{
    pub fn new(widget_builder: WidgetBuilder) -> Self {
        Self {
            widget_builder,
            collection: None,
            environment: None,
            definition_container: None,
            add: Default::default(),
            layer_index: 0,
            generate_property_string_values: false,
            filter: Default::default(),
            immutable_collection: false,
        }
    }

    pub fn with_collection(mut self, collection: I) -> Self {
        self.collection = Some(collection);
        self
    }

    pub fn with_environment(mut self, environment: Option<InspectorEnvironmentContainer>) -> Self {
        self.environment = environment;
        self
    }

    pub fn with_add(mut self, add: Handle<Button>) -> Self {
        self.add = add;
        self
    }

    pub fn with_definition_container(
        mut self,
        definition_container: Arc<PropertyEditorDefinitionContainer>,
    ) -> Self {
        self.definition_container = Some(definition_container);
        self
    }

    pub fn with_layer_index(mut self, layer_index: usize) -> Self {
        self.layer_index = layer_index;
        self
    }

    pub fn with_generate_property_string_values(
        mut self,
        generate_property_string_values: bool,
    ) -> Self {
        self.generate_property_string_values = generate_property_string_values;
        self
    }

    pub fn with_filter(mut self, filter: PropertyFilter) -> Self {
        self.filter = filter;
        self
    }

    pub fn with_immutable_collection(mut self, immutable_collection: bool) -> Self {
        self.immutable_collection = immutable_collection;
        self
    }

    pub fn build(
        self,
        ctx: &mut BuildContext,
        object: &'a dyn Reflect,
        property_info: &FieldRef<'a, '_>,
        name_column_width: f32,
        hide_name_column: bool,
        base_path: String,
        has_parent_object: bool,
    ) -> Result<Handle<CollectionEditor<T>>, InspectorError> {
        let definition_container = self
            .definition_container
            .unwrap_or_else(|| Arc::new(PropertyEditorDefinitionContainer::with_default_editors()));

        let environment = self.environment;
        let items = if let Some(collection) = self.collection {
            create_items(
                collection,
                object,
                environment,
                definition_container,
                property_info,
                ctx,
                self.layer_index,
                self.generate_property_string_values,
                self.filter,
                self.immutable_collection,
                name_column_width,
                hide_name_column,
                base_path,
                has_parent_object,
            )?
        } else {
            Vec::new()
        };

        let panel = StackPanelBuilder::new(
            WidgetBuilder::new().with_children(create_item_views(&items, ctx)),
        )
        .build(ctx);

        let ce = CollectionEditor::<T> {
            widget: self
                .widget_builder
                .with_preview_messages(true)
                .with_child(panel)
                .build(ctx),
            add: self.add,
            items,
            panel,
            layer_index: self.layer_index,
            phantom: PhantomData,
        };

        Ok(ctx.add(ce))
    }
}

#[derive(Debug)]
pub struct VecCollectionPropertyEditorDefinition<T>
where
    T: CollectionItem,
{
    #[allow(dead_code)]
    phantom: PhantomDataSendSync<T>,
}

impl<T> VecCollectionPropertyEditorDefinition<T>
where
    T: CollectionItem,
{
    pub fn new() -> Self {
        Self::default()
    }
}

impl<T> Default for VecCollectionPropertyEditorDefinition<T>
where
    T: CollectionItem,
{
    fn default() -> Self {
        Self {
            phantom: Default::default(),
        }
    }
}

impl<T> PropertyEditorDefinition for VecCollectionPropertyEditorDefinition<T>
where
    T: CollectionItem,
{
    fn value_type_id(&self) -> TypeId {
        TypeId::of::<Vec<T>>()
    }

    fn create_instance(
        &self,
        ctx: PropertyEditorBuildContext,
    ) -> Result<PropertyEditorInstance, InspectorError> {
        let value = ctx.property_info.cast_value::<Vec<T>>()?;

        let add = ImageButtonBuilder::default()
            .with_margin(Thickness {
                left: 1.0,
                top: 1.0,
                right: 2.0,
                bottom: 1.0,
            })
            .with_tooltip("Add Item")
            .with_image_color(Color::opaque(0, 200, 0))
            .with_visibility(!ctx.property_info.immutable_collection)
            .with_horizontal_alignment(HorizontalAlignment::Right)
            .on_column(1)
            .with_image_size(12.0)
            .with_size(18.0)
            .with_image(resources::ADD.resource_opt().into())
            .build_button(ctx.build_context);

        let editor =
            CollectionEditorBuilder::new(WidgetBuilder::new().with_margin(Thickness::uniform(1.0)))
                .with_add(add)
                .with_collection(value.iter())
                .with_environment(ctx.environment.clone())
                .with_layer_index(ctx.layer_index + 1)
                .with_definition_container(ctx.definition_container.clone())
                .with_generate_property_string_values(ctx.generate_property_string_values)
                .with_filter(ctx.filter)
                .with_immutable_collection(ctx.property_info.immutable_collection)
                .build(
                    ctx.build_context,
                    ctx.root_object,
                    ctx.property_info,
                    ctx.name_column_width,
                    ctx.hide_name_column,
                    ctx.base_path.clone(),
                    ctx.has_parent_object,
                )?;

        let container = make_expander_container(
            ctx.layer_index + 1,
            ctx.property_info.display_name,
            ctx.property_info.doc,
            add,
            editor,
            ctx.name_column_width,
            ctx.hide_name_column,
            None,
            value.type_info_ref().type_name,
            ctx.build_context,
        );

        Ok(PropertyEditorInstance::Custom {
            container,
            editor: editor.to_base(),
        })
    }

    fn create_message(
        &self,
        ctx: PropertyEditorMessageContext,
    ) -> Result<Option<UiMessage>, InspectorError> {
        let PropertyEditorMessageContext {
            root_object,
            instance,
            ui,
            property_info,
            definition_container,
            layer_index,
            environment,
            generate_property_string_values,
            filter,
            name_column_width,
            hide_name_column,
            base_path,
            has_parent_object,
        } = ctx;

        let instance_ref = if let Some(instance) = ui.node(instance).cast::<CollectionEditor<T>>() {
            instance
        } else {
            return Err(InspectorError::Custom(
                "Property editor is not CollectionEditor!".to_string(),
            ));
        };

        let value = property_info.cast_value::<Vec<T>>()?;

        if value.len() != instance_ref.items.len() {
            let expanded_states: Vec<Option<bool>> = instance_ref
                .items
                .iter()
                .map(|item| {
                    ui.try_get_node(item.container)
                        .ok()
                        .and_then(|node| node.cast::<Expander>())
                        .map(|expander| *expander.is_expanded)
                })
                .collect();

            // Re-create items.
            let items = create_items(
                value.iter(),
                ctx.root_object,
                environment,
                definition_container,
                property_info,
                &mut ui.build_ctx(),
                layer_index,
                generate_property_string_values,
                filter,
                property_info.immutable_collection,
                name_column_width,
                hide_name_column,
                base_path,
                has_parent_object,
            )?;

            for (item, expanded) in items.iter().zip(expanded_states) {
                if expanded == Some(false) {
                    ui.send_sync(item.container, ExpanderMessage::Expand(false));
                }
            }

            Ok(Some(UiMessage::for_widget(
                instance,
                CollectionEditorMessage::Items(items),
            )))
        } else {
            if let Some(definition) = definition_container.get::<T>() {
                for (index, (item, obj)) in instance_ref
                    .items
                    .clone()
                    .iter()
                    .zip(value.iter())
                    .enumerate()
                {
                    let name = format!("{}[{index}]", property_info.name);
                    let display_name = format!("{}[{index}]", property_info.display_name);

                    let proxy_property_info = FieldRef {
                        metadata: &FieldMetadata {
                            name: &name,
                            display_name: &display_name,
                            read_only: property_info.read_only,
                            immutable_collection: property_info.immutable_collection,
                            min_value: property_info.min_value,
                            max_value: property_info.max_value,
                            step: property_info.step,
                            precision: property_info.precision,
                            tag: property_info.tag,
                            doc: property_info.doc,
                        },
                        value: obj,
                    };

                    if let Some(message) =
                        definition
                            .property_editor
                            .create_message(PropertyEditorMessageContext {
                                root_object,
                                property_info: &proxy_property_info,
                                environment: environment.clone(),
                                definition_container: definition_container.clone(),
                                instance: item.editor_instance,
                                layer_index: layer_index + 1,
                                ui,
                                generate_property_string_values,
                                filter: filter.clone(),
                                name_column_width,
                                hide_name_column,
                                base_path: format!("{base_path}[{index}]"),
                                has_parent_object,
                            })?
                    {
                        // TODO: Refactor `create_message` into `create_messages` to support multiple
                        // messages. Otherwise this looks like a hack.
                        ui.send_message(message.with_delivery_mode(DeliveryMode::SyncOnly))
                    }
                }
            }

            Ok(None)
        }
    }

    fn translate_message(&self, ctx: PropertyEditorTranslationContext) -> Option<PropertyChanged> {
        if ctx.message.direction() == MessageDirection::FromWidget {
            if let Some(collection_changed) = ctx.message.data::<CollectionAction>() {
                return Some(PropertyChanged {
                    name: ctx.name.to_string(),
                    action: FieldAction::CollectionAction(Box::new(collection_changed.clone())),
                });
            } else if let Some(CollectionEditorMessage::ItemChanged { index, message }) =
                ctx.message.data()
                && let Some(definition) = ctx.definition_container.get::<T>()
            {
                let item_action = definition.property_editor.translate_message(
                    PropertyEditorTranslationContext {
                        environment: ctx.environment.clone(),
                        name: "",
                        message,
                        definition_container: ctx.definition_container.clone(),
                    },
                )?;

                return Some(PropertyChanged {
                    name: ctx.name.to_string(),
                    action: FieldAction::CollectionAction(Box::new(
                        CollectionAction::ItemChanged {
                            index: *index,
                            action: InspectableAction(Box::new(item_action)),
                        },
                    )),
                });
            }
        }

        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::algebra::Vector2;
    use crate::inspector::editors::inspectable::InspectablePropertyEditorDefinition;

    #[derive(Clone, Debug, Default, PartialEq, Reflect)]
    #[reflect(type_uuid = "e2b79c6d-1f45-4c8d-9a3b-6d5e4f3a2b1c")]
    struct TestItem {
        value: i32,
    }

    #[derive(Clone, Debug, Default, PartialEq, Reflect)]
    #[reflect(type_uuid = "f3c8ad7e-2e56-4d9e-ab4c-7e6f5a4b3c2d")]
    struct TestOwner {
        items: Vec<TestItem>,
    }

    fn drain_messages(ui: &mut UserInterface) {
        ui.update(Vector2::new(800.0, 600.0), 1.0 / 60.0, &Default::default());
        while ui.poll_message().is_some() {}
    }

    #[test]
    fn preserves_expanded_state_when_adding_item() {
        let mut ui = UserInterface::new(Vector2::new(800.0, 600.0));
        let definitions = PropertyEditorDefinitionContainer::with_default_editors();
        definitions.insert(InspectablePropertyEditorDefinition::<TestItem>::new());
        definitions.insert(VecCollectionPropertyEditorDefinition::<TestItem>::new());
        let definitions = Arc::new(definitions);

        let owner_one = TestOwner {
            items: vec![TestItem { value: 1 }],
        };
        let metadata = FieldMetadata {
            name: "items",
            display_name: "Items",
            read_only: false,
            immutable_collection: false,
            min_value: None,
            max_value: None,
            step: None,
            precision: None,
            tag: "",
            doc: "",
        };
        let field_one = FieldRef {
            metadata: &metadata,
            value: &owner_one.items,
        };

        let def = VecCollectionPropertyEditorDefinition::<TestItem>::new();
        let instance = def
            .create_instance(PropertyEditorBuildContext {
                root_object: &owner_one,
                build_context: &mut ui.build_ctx(),
                property_info: &field_one,
                environment: None,
                definition_container: definitions.clone(),
                layer_index: 0,
                generate_property_string_values: false,
                filter: PropertyFilter::default(),
                name_column_width: 150.0,
                hide_name_column: false,
                base_path: String::new(),
                has_parent_object: false,
            })
            .unwrap();

        let editor = instance.editor();
        let first_container = ui
            .node(editor)
            .cast::<CollectionEditor<TestItem>>()
            .unwrap()
            .items[0]
            .container;
        assert!(
            *ui.node(first_container)
                .cast::<Expander>()
                .unwrap()
                .is_expanded
        );

        ui.send(first_container, ExpanderMessage::Expand(false));
        drain_messages(&mut ui);
        assert!(
            !*ui.node(first_container)
                .cast::<Expander>()
                .unwrap()
                .is_expanded
        );

        let owner_two = TestOwner {
            items: vec![TestItem { value: 1 }, TestItem { value: 2 }],
        };
        let field_two = FieldRef {
            metadata: &metadata,
            value: &owner_two.items,
        };
        let msg = def
            .create_message(PropertyEditorMessageContext {
                root_object: &owner_two,
                property_info: &field_two,
                environment: None,
                definition_container: definitions,
                instance: editor,
                layer_index: 0,
                ui: &mut ui,
                generate_property_string_values: false,
                filter: PropertyFilter::default(),
                name_column_width: 150.0,
                hide_name_column: false,
                base_path: String::new(),
                has_parent_object: false,
            })
            .unwrap()
            .expect("expected CollectionEditorMessage::Items");

        ui.send_message(msg);
        drain_messages(&mut ui);

        let items = &ui
            .node(editor)
            .cast::<CollectionEditor<TestItem>>()
            .unwrap()
            .items;
        assert_eq!(items.len(), 2);
        assert!(
            !*ui.node(items[0].container)
                .cast::<Expander>()
                .unwrap()
                .is_expanded
        );
        assert!(
            *ui.node(items[1].container)
                .cast::<Expander>()
                .unwrap()
                .is_expanded
        );
    }
}
