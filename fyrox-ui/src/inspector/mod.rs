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

//! Inspector is a widget, that allows you to generate visual representation for internal fields an arbitrary
//! structure or enumeration recursively. It's primary usage is provide unified and simple way of introspection.
//! See [`Inspector`] docs for more info and usage examples.

use crate::grid::{Grid, GridMessage};
use crate::thumb::ThumbMessage;
use crate::{
    BuildContext, Control, HorizontalAlignment, RcUiNodeHandle, Thickness, UiNode, UserInterface,
    VerticalAlignment,
    border::BorderBuilder,
    brush::Brush,
    check_box::{CheckBox, CheckBoxBuilder},
    clipboard::ClipboardContainer,
    core::{
        algebra::Vector2,
        err,
        log::Log,
        ok_or_return,
        pool::{Handle, ObjectOrVariant},
        reflect::{self, CastError, Reflect, ReflectPathError, prelude::*},
        visitor::prelude::*,
    },
    decorator::DecoratorBuilder,
    expander::{Expander, ExpanderBuilder, ExpanderMessage},
    formatted_text::WrapMode,
    grid::{Column, GridBuilder, Row},
    inspector::editors::{
        PropertyEditorBuildContext, PropertyEditorDefinitionContainer, PropertyEditorInstance,
        PropertyEditorMessageContext, PropertyEditorTranslationContext,
    },
    menu::{ContextMenuBuilder, MenuItem, MenuItemBuilder, MenuItemContent, MenuItemMessage},
    message::{CursorIcon, DeliveryMode, MessageData, MessageDirection, UiMessage},
    popup::{Popup, PopupBuilder, PopupMessage},
    stack_panel::{StackPanel, StackPanelBuilder},
    style::{Style, StyledProperty, resource::StyleResourceExt},
    text::{Text, TextBuilder},
    text_box::TextBox,
    thumb::{Thumb, ThumbBuilder},
    utils::{ArrowDirection, make_arrow, make_simple_tooltip},
    widget::{Widget, WidgetBuilder, WidgetMessage},
};
use copypasta::ClipboardProvider;
use fyrox_core::some_or_return;
use fyrox_graph::{
    SceneGraph,
    constructor::{ConstructorProvider, GraphNodeConstructor},
};
use std::{
    any::{Any, TypeId},
    fmt::{Debug, Display, Formatter},
    ops::Deref,
    sync::Arc,
};

pub mod editors;

pub const NAME_GRID_ID: &str = "FyroxNameGrid";
pub const SPLITTER_WIDTH: f32 = 4.0;

fn make_splitter_margin(name_column_width: f32) -> Thickness {
    Thickness::left(name_column_width - SPLITTER_WIDTH)
}

#[derive(Debug, Clone, PartialEq)]
pub enum HashMapAction {
    Insert {
        key: ObjectValue,
        value: ObjectValue,
    },
    Remove {
        key: ObjectValue,
    },
    KeyChanged {
        /// Old value of the key.
        key: ObjectValue,
        /// The action applied to the key, that changes it.
        action: FieldAction,
    },
    ValueChanged {
        /// Key of the value.
        key: ObjectValue,
        /// The action applied to the value at the key.
        action: FieldAction,
    },
}

/// Messages representing a change in a collection:
/// either adding an item, removing an item, or updating an existing item.
#[derive(Debug, Clone, PartialEq)]
pub enum CollectionAction {
    /// An item should be added in the collection.
    Add(ObjectValue),
    /// An item in the collection should be removed.
    Remove(usize),
    /// An item in the collection has changed one of its properties.
    ItemChanged {
        /// Index of an item in the collection.
        index: usize,
        /// The change to the item.
        action: FieldAction,
    },
}
impl MessageData for CollectionAction {}

/// Changes that can happen to inheritable variables.
#[derive(Debug, Clone)]
pub enum InheritableAction {
    /// Revert the variable to the value that it originally inherited.
    Revert,
}

/// An enum of the ways in which a property might be changed by an editor.
#[derive(Debug, Clone)]
pub enum FieldAction {
    /// A collection has been changed in the given way.
    CollectionAction(Box<CollectionAction>),
    /// A property of a nested object has been changed in the given way.
    InspectableAction(Box<PropertyChanged>),
    /// A new value is being assigned to the property.
    ObjectAction(ObjectValue),
    /// The state of an inheritable property is changing, such as being reverted
    /// to match the value in the original.
    InheritableAction(InheritableAction),
    HashMapAction(Box<HashMapAction>),
}

impl FieldAction {
    fn path(&self) -> String {
        match self {
            FieldAction::CollectionAction(collection_changed) => {
                if let CollectionAction::ItemChanged {
                    action: ref property,
                    index,
                } = **collection_changed
                {
                    match property {
                        FieldAction::InspectableAction(inspectable) => {
                            return format!("[{}]{}", index, inspectable.path());
                        }
                        _ => return format!("[{index}]"),
                    }
                }
            }
            FieldAction::InspectableAction(inspectable) => {
                return format!(".{}", inspectable.path());
            }
            FieldAction::ObjectAction(_) | FieldAction::InheritableAction { .. } => {}
            FieldAction::HashMapAction(action) => match **action {
                HashMapAction::KeyChanged { .. }
                | HashMapAction::Remove { .. }
                | HashMapAction::Insert { .. } => {}
                HashMapAction::ValueChanged {
                    ref key,
                    ref action,
                } => {
                    return format!("[{}]", reflect::make_hash_map_key(&*key.value))
                        + action.path().as_ref();
                }
            },
        }

        Default::default()
    }
}

/// An action for some property.
#[derive(Debug)]
pub enum PropertyAction {
    /// A property needs to be modified with given value.
    Modify {
        /// New value for a property.
        value: Box<dyn Reflect>,
    },
    /// An item needs to be added to a collection property.
    AddItem {
        /// New collection item.
        value: Box<dyn Reflect>,
    },
    InsertItemByKey {
        key: Box<dyn Reflect>,
        value: Box<dyn Reflect>,
    },
    /// An item needs to be removed from a collection property.
    RemoveItem {
        /// Index of an item.
        index: usize,
    },
    RemoveItemByKey {
        key: Box<dyn Reflect>,
    },
    /// Revert value to parent.
    Revert,
    KeyChanged {
        old_key: Box<dyn Reflect>,
        new_key: Box<dyn Reflect>,
    },
}

impl Display for PropertyAction {
    fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
        match self {
            PropertyAction::Modify { value } => write!(
                f,
                "A property needs to be modified with given value: {value:?}"
            ),
            PropertyAction::AddItem { value } => write!(
                f,
                "An item needs to be added to a collection property: {value:?}"
            ),
            PropertyAction::RemoveItem { index } => write!(
                f,
                "An item needs to be removed from a collection property. Index: {index}"
            ),
            PropertyAction::Revert => f.write_str("Revert value to parent"),
            PropertyAction::InsertItemByKey { key, value } => {
                write!(
                    f,
                    "A value {value:?} needs to be inserted in a hash map by {key:?}"
                )
            }
            PropertyAction::RemoveItemByKey { key } => {
                write!(
                    f,
                    "A value at the key {key:?} needs to be removed from a hash map."
                )
            }
            PropertyAction::KeyChanged { old_key, new_key } => {
                write!(
                    f,
                    "An old key {old_key:?} needs to be changed to the new key {new_key:?}."
                )
            }
        }
    }
}

impl PropertyAction {
    /// Creates action from a field definition. It is recursive action, it traverses the tree
    /// until there is either FieldKind::Object or FieldKind::Collection. FieldKind::Inspectable
    /// forces new iteration.
    pub fn from_field_action(field_action: &FieldAction) -> Self {
        match field_action {
            FieldAction::ObjectAction(value) => Self::Modify {
                value: value.clone().value,
            },
            FieldAction::CollectionAction(collection_changed) => match **collection_changed {
                CollectionAction::Add(ref value) => Self::AddItem {
                    value: value.clone().value,
                },
                CollectionAction::Remove(index) => Self::RemoveItem { index },
                CollectionAction::ItemChanged {
                    action: ref property,
                    ..
                } => Self::from_field_action(property),
            },
            FieldAction::InspectableAction(inspectable) => {
                Self::from_field_action(&inspectable.action)
            }
            FieldAction::InheritableAction { .. } => Self::Revert,
            FieldAction::HashMapAction(action) => match **action {
                HashMapAction::Insert { ref key, ref value } => Self::InsertItemByKey {
                    key: key.clone().value,
                    value: value.clone().value,
                },
                HashMapAction::Remove { ref key } => Self::RemoveItemByKey {
                    key: key.clone().value,
                },
                HashMapAction::KeyChanged {
                    ref key,
                    ref action,
                } => {
                    let mut new_key = key
                        .value
                        .try_clone_box()
                        .expect("the key must be cloneable!");
                    let key_action = PropertyAction::from_field_action(action);
                    key_action.apply_on_result(Ok(&mut *new_key), &mut |result| {
                        Log::verify(result);
                    });
                    Self::KeyChanged {
                        old_key: key.clone().value,
                        new_key,
                    }
                }
                HashMapAction::ValueChanged { ref action, .. } => Self::from_field_action(action),
            },
        }
    }

    fn apply_on_result(
        self,
        result: Result<&mut dyn Reflect, ReflectPathError>,
        result_callback: &mut dyn FnMut(Result<Option<Box<dyn Reflect>>, Self>),
    ) {
        match self {
            Self::Modify { value } => {
                let mut value = Some(value);
                if let Ok(field) = result {
                    if let Err(value) = field.set(value.take().unwrap()) {
                        result_callback(Err(Self::Modify { value }))
                    } else {
                        result_callback(Ok(None))
                    }
                } else {
                    result_callback(Err(Self::Modify {
                        value: value.take().unwrap(),
                    }))
                }
            }
            Self::AddItem { value } => {
                let mut value = Some(value);
                if let Ok(field) = result {
                    if let Some(list) = field.as_list_mut() {
                        if let Err(value) = list.reflect_push(value.take().unwrap()) {
                            result_callback(Err(Self::AddItem { value }))
                        } else {
                            result_callback(Ok(None))
                        }
                    } else {
                        result_callback(Err(Self::AddItem {
                            value: value.take().unwrap(),
                        }))
                    }
                } else {
                    result_callback(Err(Self::AddItem {
                        value: value.take().unwrap(),
                    }))
                }
            }
            Self::RemoveItem { index } => {
                if let Ok(field) = result {
                    if let Some(list) = field.as_list_mut() {
                        if let Some(value) = list.reflect_remove(index) {
                            result_callback(Ok(Some(value)))
                        } else {
                            result_callback(Err(Self::RemoveItem { index }))
                        }
                    } else {
                        result_callback(Err(Self::RemoveItem { index }))
                    }
                } else {
                    result_callback(Err(Self::RemoveItem { index }))
                }
            }
            Self::Revert => {
                // Unsupported due to lack of context (a reference to parent entity).
                result_callback(Err(Self::Revert))
            }
            Self::InsertItemByKey { key, value } => {
                if let Ok(field) = result {
                    if let Some(hash_map) = field.as_hash_map_mut() {
                        match hash_map.reflect_insert(key, value) {
                            Ok(old_value) => result_callback(Ok(old_value)),
                            Err((key, value)) => {
                                result_callback(Err(Self::InsertItemByKey { key, value }))
                            }
                        }
                    } else {
                        result_callback(Err(Self::InsertItemByKey { key, value }))
                    }
                } else {
                    result_callback(Err(Self::InsertItemByKey { key, value }))
                }
            }
            Self::RemoveItemByKey { key } => {
                if let Ok(field) = result {
                    if let Some(hash_map) = field.as_hash_map_mut() {
                        if let Some(value) = hash_map.reflect_remove(&*key) {
                            result_callback(Ok(Some(value)))
                        } else {
                            result_callback(Err(Self::RemoveItemByKey { key }))
                        }
                    } else {
                        result_callback(Err(Self::RemoveItemByKey { key }))
                    }
                } else {
                    result_callback(Err(Self::RemoveItemByKey { key }))
                }
            }
            Self::KeyChanged { old_key, new_key } => {
                if let Ok(field) = result {
                    if let Some(hash_map) = field.as_hash_map_mut() {
                        if let Err(new_key) = hash_map.reflect_replace_key(&*old_key, new_key) {
                            result_callback(Err(Self::KeyChanged { old_key, new_key }))
                        } else {
                            result_callback(Ok(None))
                        }
                    } else {
                        result_callback(Err(Self::KeyChanged { old_key, new_key }))
                    }
                } else {
                    result_callback(Err(Self::KeyChanged { old_key, new_key }))
                }
            }
        }
    }

    /// Tries to apply the action to a given target.
    #[allow(clippy::type_complexity)]
    pub fn apply(
        self,
        path: &str,
        target: &mut dyn Reflect,
        result_callback: &mut dyn FnMut(Result<Option<Box<dyn Reflect>>, Self>),
    ) {
        let mut opt_self = Some(self);
        target.resolve_path_mut(path, &mut move |result| {
            opt_self
                .take()
                .unwrap()
                .apply_on_result(result, result_callback)
        });
    }
}

/// Trait of values that can be edited by an Inspector through reflection.
pub trait Value: Reflect + Send {
    fn clone_box(&self) -> Box<dyn Value>;
}

impl<T> Value for T
where
    T: Reflect + Clone + Debug + Send,
{
    fn clone_box(&self) -> Box<dyn Value> {
        Box::new(self.clone())
    }
}

/// An untyped value that is created by an editor and sent in a message
/// to inform the inspected object that one of its properties should change.
#[derive(Debug)]
pub struct ObjectValue {
    pub value: Box<dyn Value>,
}

impl Clone for ObjectValue {
    fn clone(&self) -> Self {
        Self {
            value: self.value.clone_box(),
        }
    }
}

impl PartialEq for ObjectValue {
    fn eq(&self, other: &Self) -> bool {
        self.value.try_compare(&*other.value).unwrap_or_default()
    }
}

impl ObjectValue {
    pub fn new<T: Value>(value: T) -> Self {
        Self {
            value: Box::new(value),
        }
    }

    pub fn cast_value<T: Reflect>(&self) -> Option<&T> {
        (&*self.value as &dyn Reflect).downcast_ref::<T>()
    }

    pub fn cast_clone<T: Clone + Reflect>(&self) -> Option<T> {
        (&*self.value as &dyn Reflect).downcast_ref::<T>().cloned()
    }

    pub fn try_override<T: Clone + Reflect>(&self, value: &mut T) -> bool {
        if let Some(self_value) = (&*self.value as &dyn Reflect).downcast_ref::<T>() {
            *value = self_value.clone();
            true
        } else {
            false
        }
    }
}

impl PartialEq for FieldAction {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (FieldAction::CollectionAction(l), FieldAction::CollectionAction(r)) => {
                std::ptr::eq(&**l, &**r)
            }
            (FieldAction::InspectableAction(l), FieldAction::InspectableAction(r)) => {
                std::ptr::eq(&**l, &**r)
            }
            (FieldAction::ObjectAction(l), FieldAction::ObjectAction(r)) => l == r,
            _ => false,
        }
    }
}

impl FieldAction {
    pub fn object<T: Value>(value: T) -> Self {
        Self::ObjectAction(ObjectValue {
            value: Box::new(value),
        })
    }
}

/// The details of a change to some field of some object due to being edited in an inspector.
#[derive(Debug, Clone, PartialEq)]
pub struct PropertyChanged {
    /// The name of the edited property.
    pub name: String,
    /// The details of the change.
    pub action: FieldAction,
}

impl PropertyChanged {
    pub fn path(&self) -> String {
        self.name.clone() + self.action.path().as_ref()
    }

    pub fn is_inheritable(&self) -> bool {
        match self.action {
            FieldAction::CollectionAction(ref collection_changed) => match **collection_changed {
                CollectionAction::Add(_) => false,
                CollectionAction::Remove(_) => false,
                CollectionAction::ItemChanged { ref action, .. } => match action {
                    FieldAction::InspectableAction(inspectable) => inspectable.is_inheritable(),
                    FieldAction::InheritableAction(_) => true,
                    _ => false,
                },
            },
            FieldAction::InspectableAction(ref inspectable) => inspectable.is_inheritable(),
            FieldAction::ObjectAction(_) => false,
            FieldAction::InheritableAction(_) => true,
            FieldAction::HashMapAction(ref hash_map_action) => match **hash_map_action {
                HashMapAction::KeyChanged { ref action, .. }
                | HashMapAction::ValueChanged { ref action, .. } => match action {
                    FieldAction::InspectableAction(inspectable) => inspectable.is_inheritable(),
                    FieldAction::InheritableAction(_) => true,
                    _ => false,
                },
                _ => false,
            },
        }
    }
}

/// Messages to and from the inspector to keep the inspector and the inspected object in sync.
#[derive(Debug, Clone, PartialEq)]
pub enum InspectorMessage {
    /// Message sent to the inspector to replace the context of the inspector so it can inspect a new object.
    Context(InspectorContext),
    /// Message sent from the inspector to notify the world that the object has been edited according to the
    /// given PropertyChanged struct.
    PropertyChanged(PropertyChanged),
    /// The user opened a context menu on a property.
    PropertyContextMenuOpened {
        /// A path of the property at which the menu was opened.
        path: String,
    },
    /// Sets a new status of the context menu actions.
    PropertyContextMenuStatus {
        /// Defines whether the property value can be cloned.
        can_clone: bool,
        /// Defines whether a value can be pasted.
        can_paste: bool,
    },
    CopyValue {
        /// A path of the property from which the value should be copied.
        path: String,
    },
    /// A message that will be sent from this widget to a user when they click `Paste Value` in the
    /// context menu. The actual value pasting must be handled on the user side explicitly. The
    /// widget itself does not have any information about the object structure and a way to actually
    /// paste the value.
    PasteValue {
        /// A path of the property to which the cloned value should be pasted.
        dest: String,
    },
    /// Inspector context was changed.
    ContextChanged,
    /// Expands all collapsible areas in the inspector and all descendants.
    ExpandAll,
    /// Collapses all collapsible areas in the inspector and all descendants.
    CollapseAll,
    SyncVisuals,
    SyncVisualsInternal,
}
impl MessageData for InspectorMessage {}

/// This trait allows dynamically typed context information to be
/// passed to an [Inspector] widget.
/// Since an Inspector might be used in applications other than Fyroxed,
/// Inspector does not assume that InspectorEnvironment must always be
/// [fyroxed_base::inspector::EditorEnvironment](https://docs.rs/fyroxed_base/latest/fyroxed_base/inspector/struct.EditorEnvironment.html).
/// Instead, when a property editor needs to talk to the application using the Inspector,
/// it can attempt to cast InspectorEnvironment to whatever type it might be.
pub trait InspectorEnvironment: Send + Sync + Reflect {
    fn name(&self) -> String;
}

#[derive(Clone)]
pub struct InspectorEnvironmentContainer(pub Arc<dyn InspectorEnvironment>);

impl Debug for InspectorEnvironmentContainer {
    fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
        write!(f, "InspectorEnvironmentContainer")
    }
}

impl PartialEq for InspectorEnvironmentContainer {
    fn eq(&self, other: &Self) -> bool {
        self.0.try_compare(&*other.0).unwrap_or_default()
    }
}

impl Deref for InspectorEnvironmentContainer {
    type Target = dyn InspectorEnvironment;

    fn deref(&self) -> &Self::Target {
        &*self.0
    }
}

#[derive(Clone, PartialEq, Debug, Reflect)]
#[reflect(type_uuid = "d3339562-5452-4c01-9b37-b8fb1820e132")]
struct DragContext {
    position: Vector2<f32>,
    initial_width: f32,
}

/// Inspector is a widget, that allows you to generate visual representation for internal fields an arbitrary
/// structure or enumeration recursively. It's primary usage is provide unified and simple way of introspection.
///
/// ## Example
///
/// An instance of inspector widget could be created like so:
///
/// ```rust
/// # use fyrox_ui::{
/// #     core::{pool::Handle, reflect::prelude::*},
/// #     inspector::{
/// #         editors::{
/// #             enumeration::EnumPropertyEditorDefinition,
/// #             inspectable::InspectablePropertyEditorDefinition,
/// #             PropertyEditorDefinitionContainer,
/// #         },
/// #         InspectorBuilder, InspectorContext,
/// #     },
/// #     widget::WidgetBuilder,
/// #     BuildContext, UiNode,
/// # };
/// # use std::sync::Arc;
/// # use strum_macros::{AsRefStr, EnumString, VariantNames};
/// # use fyrox_ui::inspector::{Inspector, InspectorContextArgs};
///
/// #[derive(Reflect, Debug, PartialEq, Clone)]
/// #[reflect(type_uuid = "391b9424-8fe2-4525-a98e-3c930487fcf1")]
/// struct MyObject {
///     foo: String,
///     bar: u32,
///     stuff: MyEnum,
/// }
///
/// // Enumeration requires a bit more traits to be implemented. It must provide a way to turn
/// // enum into a string.
/// #[derive(Reflect, Debug, Clone, PartialEq, AsRefStr, EnumString, VariantNames)]
/// #[reflect(type_uuid = "a93ec1b5-e7c8-4919-ac19-687d8c99f6bd")]
/// enum MyEnum {
///     SomeVariant,
///     YetAnotherVariant { baz: f32 },
/// }
///
/// fn create_inspector(ctx: &mut BuildContext) -> Handle<Inspector> {
///     // Initialize an object first.
///     let my_object = MyObject {
///         foo: "Some string".to_string(),
///         bar: 42,
///         stuff: MyEnum::YetAnotherVariant { baz: 123.321 },
///     };
///
///     // Create a new property editors definition container.
///     let definition_container = PropertyEditorDefinitionContainer::with_default_editors();
///
///     // Add property editors for our structure and enumeration, so the inspector could use these
///     // property editors to generate visual representation for them.
///     definition_container.insert(InspectablePropertyEditorDefinition::<MyObject>::new());
///     definition_container.insert(EnumPropertyEditorDefinition::<MyEnum>::new());
///
///     // Generate a new inspector context - its visual representation, that will be used
///     // by the inspector.
///     let context = InspectorContext::from_object(InspectorContextArgs{
///         object: &my_object,
///         root_object: &my_object,
///         ctx,
///         definition_container: Arc::new(definition_container),
///         environment: None,
///         layer_index: 0,
///         generate_property_string_values: true,
///         filter: Default::default(),
///         hide_name_column: false,
///         base_path: Default::default(),
///         has_parent_object: false
///     });
///
///     InspectorBuilder::new(WidgetBuilder::new())
///         .with_context(context)
///         .build(ctx)
/// }
/// ```
#[derive(Default, Clone, Visit, PartialEq, Reflect, Debug)]
#[reflect(
    derived_type = "UiNode",
    type_uuid = "c599c0f5-f749-4033-afed-1a9949c937a1"
)]
pub struct Inspector {
    pub widget: Widget,
    pub thumb: Handle<Thumb>,
    #[reflect(hidden)]
    #[visit(skip)]
    drag_context: Option<DragContext>,
    #[reflect(hidden)]
    #[visit(skip)]
    pub context: InspectorContext,
    /// A width of the property name column.
    pub name_column_width: f32,
}

impl ConstructorProvider<UiNode, UserInterface> for Inspector {
    fn constructor() -> GraphNodeConstructor<UiNode, UserInterface> {
        GraphNodeConstructor::new::<Self>().with_variant("Inspector", |ui| {
            InspectorBuilder::new(WidgetBuilder::new().with_name("Inspector"))
                .build(&mut ui.build_ctx())
                .to_base()
                .into()
        })
    }
}

crate::define_widget_deref!(Inspector);

impl Inspector {
    pub fn apply_filter(&self, filter_text: &str, ui: &UserInterface) {
        fn find_inspectors_recursive(
            handle: Handle<UiNode>,
            ui: &UserInterface,
            inspectors: &mut Vec<Handle<UiNode>>,
        ) {
            let node = ok_or_return!(ui.try_get(handle));

            // We're interested only in one nesting layer of inspectors.
            if node.cast::<Inspector>().is_some() {
                inspectors.push(handle);
                return;
            }

            for child in node.children() {
                find_inspectors_recursive(*child, ui, inspectors)
            }
        }

        fn make_visible_recursive(inspector: Handle<UiNode>, ui: &UserInterface) {
            let inspector = ok_or_return!(ui.try_get_of_type::<Inspector>(inspector));
            for entry in inspector.context.entries.iter() {
                let mut inspectors = Vec::default();
                find_inspectors_recursive(entry.property_editor, ui, &mut inspectors);
                for sub_inspector in inspectors {
                    make_visible_recursive(sub_inspector, ui);
                }

                ui.send(entry.property_container, WidgetMessage::Visibility(true));
            }
        }

        fn filter(filter_text: &str, other: &str) -> bool {
            let other = other.to_lowercase();
            other.contains(filter_text)
                || rust_fuzzy_search::fuzzy_compare(filter_text, other.as_str()) >= 0.5
        }

        fn check_text(filter_text: &str, from: Handle<UiNode>, ui: &UserInterface) -> bool {
            for (_, n) in ui.traverse_iter(from) {
                if n.is_or_has_field::<Inspector>() {
                    break;
                }
                let text = if let Some(text) = n.cast::<Text>() {
                    Some(text.text())
                } else {
                    n.cast::<TextBox>().map(|text_box| text_box.text())
                };
                if let Some(text) = text
                    && filter(filter_text, &text)
                {
                    return true;
                }
            }
            false
        }

        fn filter_recursive(
            filter_text: &str,
            inspector: Handle<UiNode>,
            ui: &UserInterface,
        ) -> bool {
            let inspector = ok_or_return!(ui.try_get_of_type::<Inspector>(inspector), false);

            let mut is_any_match = false;
            for entry in inspector.context.entries.iter() {
                let mut is_visible =
                    filter_text.is_empty() || filter(filter_text, &entry.property_display_name);

                if !is_visible {
                    is_visible |= check_text(filter_text, entry.property_container, ui);
                }

                if !is_visible {
                    let mut inspectors = Vec::default();
                    find_inspectors_recursive(entry.property_editor, ui, &mut inspectors);
                    for sub_inspector in inspectors {
                        is_visible |= filter_recursive(filter_text, sub_inspector, ui);
                    }
                }

                if !is_visible {
                    ui.send(
                        entry.property_container,
                        WidgetMessage::Visibility(is_visible),
                    );
                }

                is_any_match |= is_visible;
            }

            is_any_match
        }

        make_visible_recursive(self.handle, ui);
        filter_recursive(filter_text, self.handle, ui);
    }

    pub fn handle_context_menu_message(
        inspector: Handle<Inspector>,
        message: &UiMessage,
        ui: &mut UserInterface,
        object: &mut dyn Reflect,
        clipboard: &mut ClipboardContainer,
    ) {
        if let Some(inspector_message) = message.data::<InspectorMessage>()
            && ui.has_descendant_or_equal(message.destination(), inspector)
        {
            Inspector::handle_context_menu_message_ex(
                inspector,
                inspector_message,
                ui,
                object,
                clipboard,
            );
        }
    }

    pub fn handle_context_menu_message_ex(
        inspector: Handle<Inspector>,
        msg: &InspectorMessage,
        ui: &mut UserInterface,
        object: &mut dyn Reflect,
        clipboard: &mut ClipboardContainer,
    ) {
        let object_type_name = object.type_info_ref().type_name;

        match msg {
            InspectorMessage::PropertyContextMenuOpened { path } => {
                let mut can_clone = false;
                let mut can_paste = false;

                object.resolve_path(path, &mut |result| {
                    if let Ok(field) = result {
                        can_clone = field.try_clone_box().is_some();

                        if let Some(clipboard_value) = clipboard.content_ref_raw() {
                            can_paste = field.type_id() == clipboard_value.type_id();
                        }
                    }
                });

                ui.send(
                    inspector,
                    InspectorMessage::PropertyContextMenuStatus {
                        can_clone,
                        can_paste,
                    },
                );
            }
            InspectorMessage::CopyValue { path } => {
                object.resolve_path(path, &mut |field| {
                    if let Ok(field) = field {
                        if let Some(field) = field.try_clone_box() {
                            clipboard.set_content_raw(field);
                        } else {
                            err!(
                                "Unable to clone the field {}, because it is non-cloneable! \
                            Field type is: {}",
                                path,
                                field.type_info_ref().type_name
                            );
                        }
                    } else {
                        err!(
                            "There's no {} field in the object of type {}!",
                            path,
                            object_type_name
                        );
                    }
                });
            }
            InspectorMessage::PasteValue { dest } => {
                let mut pasted = false;

                if let Some(value) = clipboard.content_ref_raw() {
                    if let Some(value) = value.try_clone_box() {
                        let mut value = Some(value);
                        object.resolve_path_mut(dest, &mut |field| {
                            if let Ok(field) = field {
                                if field.set(value.take().unwrap()).is_err() {
                                    err!(
                                    "Unable to paste a value from the clipboard to the field {}, \
                                types don't match!",
                                    dest
                                )
                                } else {
                                    pasted = true;
                                }
                            } else {
                                err!(
                                    "There's no {} field in the object of type {}!",
                                    dest,
                                    object_type_name
                                );
                            }
                        });
                    } else {
                        err!(
                            "Unable to clone the field {}, because it is non-cloneable! \
                            Field type is: {}",
                            dest,
                            value.type_info_ref().type_name
                        );
                    }
                } else {
                    err!("Nothing to paste!");
                }

                if pasted && let Ok(inspector_ref) = ui.try_get(inspector) {
                    let ctx = inspector_ref.context.clone();

                    if let Err(errs) = ctx.sync(SyncArgs::from_object(object, inspector, ui)) {
                        for err in errs {
                            Log::err(err.to_string());
                        }
                    }
                }
            }
            _ => (),
        }
    }

    pub fn context(&self) -> &InspectorContext {
        &self.context
    }

    fn find_property_container(
        &self,
        from: Handle<UiNode>,
        ui: &UserInterface,
    ) -> Option<&ContextEntry> {
        let mut parent_handle = from;

        while let Ok(parent) = ui.try_get_node(parent_handle) {
            for entry in self.context.entries.iter() {
                if entry.property_container == parent_handle {
                    return Some(entry);
                }
            }

            parent_handle = parent.parent;
        }

        None
    }

    fn apply_name_column_width(&self, ui: &mut UserInterface, width: f32) {
        if !self.context.is_root() {
            return;
        }
        let sender = ui.sender();
        for (handle, node) in ui.traverse_iter_mut(self.context.stack_panel) {
            if let Some(grid) = node.cast::<Grid>()
                && grid.name.as_str() == NAME_GRID_ID
            {
                Log::verify(
                    sender.send(
                        UiMessage::with_data(GridMessage::Column {
                            index: 0,
                            column: Column::strict(width),
                        })
                        .with_destination(handle.transmute())
                        .with_direction(MessageDirection::ToWidget),
                    ),
                );
            } else if let Some(inspector) = node.cast_mut::<Inspector>() {
                inspector.name_column_width = width;
            }
        }
        ui.send(
            self.thumb,
            WidgetMessage::Margin(make_splitter_margin(width)),
        );
    }

    fn on_thumb_drag_started(&mut self, position: Vector2<f32>) {
        self.drag_context = Some(DragContext {
            position,
            initial_width: self.name_column_width,
        });
    }

    fn on_thumb_drag_delta(&mut self, ui: &mut UserInterface, offset: Vector2<f32>) {
        let context = some_or_return!(self.drag_context.as_ref());
        self.apply_name_column_width(ui, context.initial_width + offset.x)
    }

    fn on_thumb_drag_completed(&mut self, position: Vector2<f32>) {
        if let Some(context) = self.drag_context.take() {
            let delta = position - context.position;
            self.name_column_width += delta.x;
        }
    }
}

/// Default margins for editor containers.
pub const HEADER_MARGIN: Thickness = Thickness {
    left: 2.0,
    top: 1.0,
    right: 4.0,
    bottom: 1.0,
};

pub const LAYER_OFFSET: f32 = 10.0;

/// An error that may be produced by an Inspector.
#[derive(Debug)]
pub enum InspectorError {
    /// An error occurred due to reflection when some value did not have its expected type.
    CastError(CastError),
    /// The object type has changed and the inspector context is no longer valid.
    OutOfSync,
    /// An error message produced by some editor with specialized details unique to that editor.
    /// For example, an array editor might complain if there is no editor definition for the type
    /// of its elements.
    Custom(String),
    /// As an inspector contains multiple editors, it can potentially produce multiple errors.
    Group(Vec<InspectorError>),
}

impl std::error::Error for InspectorError {}

impl Display for InspectorError {
    fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
        match self {
            InspectorError::CastError(cast_error) => Display::fmt(cast_error, f),
            InspectorError::OutOfSync => f.write_str(
                "The object type has changed and the inspector context is no longer valid.",
            ),
            InspectorError::Custom(message) => f.write_str(message),
            InspectorError::Group(inspector_errors) => {
                f.write_str("Multiple errors:\n")?;
                for err in inspector_errors {
                    writeln!(f, "  {err}")?;
                }
                Ok(())
            }
        }
    }
}

impl From<CastError> for InspectorError {
    fn from(e: CastError) -> Self {
        Self::CastError(e)
    }
}

/// Stores the association between a field in an object and an editor widget in an [Inspector].
#[derive(Clone, Debug)]
pub struct ContextEntry {
    /// The name of the field being edited, as found in [FieldMetadata::name].
    pub property_name: String,
    /// The name of the field being edited, as found in [FieldMetadata::display_name].
    pub property_display_name: String,
    /// The name of the field being edited, as found in [FieldMetadata::tag].
    pub property_tag: String,
    /// The type of the property being edited, as found in [PropertyEditorDefinition::value_type_id](editors::PropertyEditorDefinition::value_type_id).
    pub property_value_type_id: TypeId,
    /// The list of property editor definitions being used by the inspector.
    pub property_editor_definition_container: Arc<PropertyEditorDefinitionContainer>,
    /// The handle of the widget that is editing the property.
    pub property_editor: Handle<UiNode>,
    /// The result of `format!("{:?}", field)`, if generated. Otherwise, this string is empty.
    /// Generating these strings is controlled by the `generate_property_string_values` parameter in [InspectorContext::from_object].
    pub property_debug_output: String,
    /// The widget that contains the editor widget. It provides a label to identify which property is being edited.
    /// Storing the handle here allows us to which editor the user is indicating if the mouse is over the area
    /// surrounding the editor instead of the editor itself.
    pub property_container: Handle<UiNode>,
    pub property_path: String,
}

impl PartialEq for ContextEntry {
    fn eq(&self, other: &Self) -> bool {
        self.property_editor == other.property_editor
            && self.property_name == other.property_name
            && self.property_value_type_id == other.property_value_type_id
            && Arc::ptr_eq(
                &self.property_editor_definition_container,
                &other.property_editor_definition_container,
            )
    }
}

/// The handles of a context menu when right-clicking on an [Inspector].
#[derive(Default, Clone)]
pub struct Menu {
    /// The handle of the "Copy Value as String" menu item.
    pub copy_value_as_string: Handle<MenuItem>,
    pub copy_value: Handle<MenuItem>,
    pub paste_value: Handle<MenuItem>,
    /// The reference-counted handle of the menu as a whole.
    pub menu: Option<RcUiNodeHandle>,
}

/// The widget handle and associated information that represents what an [Inspector] is currently displaying.
#[derive(Clone)]
pub struct InspectorContext {
    /// The handle of a UI node containing property editor widgets.
    /// This would usually be a vertical Stack widget, but any widget will sever the same purpose
    /// so long as it produces messages that are recognized by the
    /// [PropertyEditorDefinitions](crate::inspector::editors::PropertyEditorDefinition)
    /// contained in [InspectorContext::property_definitions].
    ///
    /// To ensure this, the widget should be composed of widgets produced by
    /// [PropertyEditorDefinition::create_instance](crate::inspector::editors::PropertyEditorDefinition::create_instance).
    pub stack_panel: Handle<StackPanel>,
    /// The context menu that opens when right-clicking on the inspector.
    pub menu: Menu,
    /// List of the editors in this inspector, in order, with each entry giving the editor widget handle, the name of the field being edited,
    /// and so on.
    pub entries: Vec<ContextEntry>,
    /// List if property definitions that are by [sync](InspectorContext::sync) to update the widgets of [stack_panel](InspectorContext::stack_panel),
    /// with the current values of properties that may have changed.
    pub property_definitions: Arc<PropertyEditorDefinitionContainer>,
    /// Untyped information from the application that is using the inspector. This can be used by editors that may be
    /// supplied by that application, if those editors know the actual type of this value to be able to successfully cast it.
    pub environment: Option<InspectorEnvironmentContainer>,
    /// Type id of the object for which the context was created.
    pub object_type_id: TypeId,
    pub object_id: u64,
    pub hide_name_column: bool,
    /// A flag, that defines whether the inspectable object has a parent object from which it can
    /// obtain initial property values when clicking on "Revert" button. This flag is used only for
    /// [`crate::core::variable::InheritableVariable`] properties, primarily to hide "Revert" button
    /// when it does nothing (when there's no parent object).
    pub has_parent_object: bool,
    pub layer_index: usize,
}

impl PartialEq for InspectorContext {
    fn eq(&self, other: &Self) -> bool {
        self.entries == other.entries
    }
}

fn object_type_id(object: &dyn Reflect) -> TypeId {
    object.type_id()
}

impl Default for InspectorContext {
    fn default() -> Self {
        Self {
            stack_panel: Default::default(),
            menu: Default::default(),
            entries: Default::default(),
            property_definitions: Arc::new(
                PropertyEditorDefinitionContainer::with_default_editors(),
            ),
            environment: None,
            object_type_id: ().type_id(),
            object_id: 0,
            hide_name_column: false,
            has_parent_object: false,
            layer_index: 0,
        }
    }
}

impl Debug for InspectorContext {
    fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
        writeln!(f, "InspectorContext")
    }
}

/// Convert a layer_index into a margin thickness.
/// An editor's layer_index indicates how deeply nested it is within other editors.
/// For example, an array editor will contain nested editors for each element of the array,
/// and those nested editors will have the array editors index_layer + 1.
/// Deeper layer_index values correspond to a thicker left margin.
pub fn make_property_margin(offset: f32, layer_index: usize) -> Thickness {
    let mut margin = HEADER_MARGIN;
    margin.left += offset + LAYER_OFFSET + layer_index as f32 * LAYER_OFFSET;
    margin
}

fn make_expander_margin(layer_index: usize) -> Thickness {
    let mut margin = HEADER_MARGIN;
    margin.left += layer_index as f32 * LAYER_OFFSET;
    margin
}

fn make_expander_check_box(
    layer_index: usize,
    property_name: &str,
    property_description: &str,
    hide_name: bool,
    text_brush: Option<Brush>,
    type_name: &str,
    ctx: &mut BuildContext,
) -> Handle<CheckBox> {
    let handle = CheckBoxBuilder::new(
        WidgetBuilder::new()
            .with_vertical_alignment(VerticalAlignment::Center)
            .with_margin(make_expander_margin(layer_index)),
    )
    .with_background(
        BorderBuilder::new(
            WidgetBuilder::new()
                .with_vertical_alignment(VerticalAlignment::Center)
                .with_min_size(Vector2::new(4.0, 4.0)),
        )
        .with_stroke_thickness(Thickness::zero().into())
        .build(ctx),
    )
    .with_content(if hide_name {
        Handle::NONE
    } else {
        let description = if property_description.is_empty() {
            format!("{property_name} ({type_name})")
        } else {
            format!("{property_name} ({type_name})\n\n{property_description}")
        };
        TextBuilder::new(
            WidgetBuilder::new()
                .with_foreground(
                    text_brush
                        .map(StyledProperty::from)
                        .unwrap_or_else(|| ctx.style.property(Style::BRUSH_TEXT)),
                )
                .with_opt_tooltip(make_tooltip(ctx, &description))
                .with_height(16.0)
                .with_margin(Thickness::left(2.0)),
        )
        .with_vertical_text_alignment(VerticalAlignment::Center)
        .with_text(property_name)
        .build(ctx)
    })
    .checked(Some(true))
    .with_check_mark(make_arrow(ctx, ArrowDirection::Bottom, 8.0))
    .with_uncheck_mark(make_arrow(ctx, ArrowDirection::Right, 8.0))
    .build(ctx);

    // Explicitly state that this expander should **not** be included in the tab navigation.
    ctx[handle].accepts_input = false;

    handle
}

/// Build an [`Expander`] widget to contain an editor.
/// * layer_index: How deeply nested is the editor? This controls the width of the left margine.
/// * property_name: The name to use as the label for the expander.
/// * description: The tooltip for the editor.
/// * header: See [`Expander`] docs for an explanation of expander headers.
/// * content: The editor widget to be shown or hidden.
/// * ctx: The [`BuildContext`] to make it possible to create the widget.
pub fn make_expander_container(
    layer_index: usize,
    property_name: &str,
    description: &str,
    header: Handle<impl ObjectOrVariant<UiNode>>,
    content: Handle<impl ObjectOrVariant<UiNode>>,
    hide_name_column: bool,
    text_brush: Option<Brush>,
    type_name: &str,
    ctx: &mut BuildContext,
) -> Handle<UiNode> {
    ExpanderBuilder::new(WidgetBuilder::new())
        .with_checkbox(make_expander_check_box(
            layer_index,
            property_name,
            description,
            hide_name_column,
            text_brush,
            type_name,
            ctx,
        ))
        .with_expander_name(NAME_GRID_ID)
        .with_expanded(true)
        .with_header(header)
        .with_content(content)
        .build(ctx)
        .to_base()
}

fn create_header(
    ctx: &mut BuildContext,
    text: &str,
    offset: f32,
    text_brush: Option<Brush>,
    layer_index: usize,
) -> Handle<Text> {
    TextBuilder::new(
        WidgetBuilder::new()
            .with_foreground(
                text_brush
                    .map(StyledProperty::from)
                    .unwrap_or_else(|| ctx.style.property(Style::BRUSH_TEXT)),
            )
            .with_margin(make_property_margin(offset, layer_index)),
    )
    .with_text(text)
    .with_vertical_text_alignment(VerticalAlignment::Center)
    .build(ctx)
}

fn make_tooltip(ctx: &mut BuildContext, text: &str) -> Option<RcUiNodeHandle> {
    if text.is_empty() {
        None
    } else {
        Some(make_simple_tooltip(ctx, text))
    }
}

fn make_simple_property_container(
    title: Handle<Text>,
    editor: Handle<impl ObjectOrVariant<UiNode>>,
    description: &str,
    ctx: &mut BuildContext,
) -> Handle<UiNode> {
    ctx[editor.to_base()].set_row(0).set_column(1);

    if title.is_some() {
        let tooltip = make_tooltip(ctx, description);
        ctx[title].set_tooltip(tooltip);
    }

    GridBuilder::new(
        WidgetBuilder::new()
            .with_name(NAME_GRID_ID)
            .with_child(title)
            .with_child(editor),
    )
    .add_row(Row::auto())
    .add_columns(vec![Column::auto(), Column::stretch()])
    .build(ctx)
    .to_base()
}

/// Filter function for determining which fields of an object should be included in an Inspector.
/// Return true to include a field. If None, then all fields are included.
#[derive(Default, Clone)]
pub struct PropertyFilter(pub Option<Arc<dyn Fn(&dyn Reflect) -> bool + Send + Sync>>);

impl PartialEq for PropertyFilter {
    fn eq(&self, other: &Self) -> bool {
        if let (Some(a), Some(b)) = (self.0.as_ref(), other.0.as_ref()) {
            Arc::ptr_eq(a, b)
        } else {
            false
        }
    }
}

impl PropertyFilter {
    pub fn new<T>(func: T) -> Self
    where
        T: Fn(&dyn Reflect) -> bool + 'static + Send + Sync,
    {
        Self(Some(Arc::new(func)))
    }

    pub fn pass(&self, value: &dyn Reflect) -> bool {
        match self.0.as_ref() {
            None => true,
            Some(filter) => (filter)(value),
        }
    }
}

fn assign_tab_indices(container: Handle<impl ObjectOrVariant<UiNode>>, ui: &mut UserInterface) {
    let mut counter = 0;
    let mut widgets_list = Vec::new();
    for (descendant_handle, descendant_ref) in ui.traverse_iter(container) {
        if descendant_ref.accepts_input {
            widgets_list.push((descendant_handle, counter));
            counter += 1;
        }
    }

    for (descendant, tab_index) in widgets_list {
        ui.node_mut(descendant)
            .tab_index
            .set_value_and_mark_modified(Some(counter - tab_index));
    }
}

pub struct SyncArgs<'a, 'b> {
    /// The object to take the property values from.
    pub object: &'a dyn Reflect,
    /// The UserInterface to include in the [PropertyEditorMessageContext].
    pub ui: &'b mut UserInterface,
    /// The root object from which syncing was started. Typically, it is the same as `object`
    /// in the top-level call of [`InspectorContext::sync`], but any descendant [`Inspector`]
    /// (for compound properties) will have different `object` pointing to only a portion
    /// of the data.
    pub root_object: &'a dyn Reflect,
    /// The depth of the nesting of this inspector.
    pub layer_index: usize,
    /// if any editors within this inspector contain inner inspectors, should those inspectors
    /// generate strings for their properties?
    pub generate_property_string_values: bool,
    /// Filter function for the fields of `object` and for any inspectors within the editors of this inspector.
    pub filter: PropertyFilter,
    /// The path from which the syncing was started. Top-level call of [`InspectorContext::sync`]
    /// should leave parameter empty.
    pub base_path: String,
    pub inspector: Handle<Inspector>,
}

impl<'a, 'b> SyncArgs<'a, 'b> {
    pub fn next_layer<'c, 'd>(
        object: &'a dyn Reflect,
        inspector: Handle<Inspector>,
        ctx: PropertyEditorMessageContext<'c, 'a, 'd>,
    ) -> Self
    where
        'a: 'b,
    {
        Self {
            object,
            ui: ctx.ui,
            root_object: ctx.root_object,
            layer_index: ctx.layer_index + 1,
            generate_property_string_values: ctx.generate_property_string_values,
            filter: ctx.filter,
            base_path: ctx.base_path.clone(),
            inspector,
        }
    }

    pub fn from_object(
        object: &'a dyn Reflect,
        inspector: Handle<Inspector>,
        ui: &'b mut UserInterface,
    ) -> Self {
        Self {
            object,
            ui,
            root_object: object,
            layer_index: 0,
            generate_property_string_values: true,
            filter: Default::default(),
            base_path: Default::default(),
            inspector,
        }
    }
}

pub struct InspectorContextArgs<'a, 'b, 'c> {
    /// Must be equal to `object` when `layer_index==0`.
    pub root_object: &'a dyn Reflect,
    pub object: &'a dyn Reflect,
    pub ctx: &'b mut BuildContext<'c>,
    pub definition_container: Arc<PropertyEditorDefinitionContainer>,
    pub environment: Option<InspectorEnvironmentContainer>,
    pub layer_index: usize,
    pub generate_property_string_values: bool,
    pub filter: PropertyFilter,
    pub hide_name_column: bool,
    pub base_path: String,
    /// A flag, that defines whether the inspectable object has a parent object from which it can
    /// obtain initial property values when clicking on "Revert" button. This flag is used only for
    /// [`crate::core::variable::InheritableVariable`] properties, primarily to hide "Revert" button
    /// when it does nothing (when there's no parent object).
    pub has_parent_object: bool,
}

fn fat_ptr_to_addr(object: &dyn Reflect) -> u64 {
    object as *const dyn Reflect as *const () as u64
}

impl InspectorContext {
    /// Build the widgets for an Inspector to represent the given object by accessing
    /// the object's fields through reflection.
    /// * object: The object to inspect.
    /// * ctx: The general context for widget creation.
    /// * definition_container: The list of property editor definitions that will create the editors
    /// based on the type of each field.
    /// * environment: Untyped optional generic information about the application using the inspector,
    /// which may be useful to some editors. Often this will be Fyroxed's EditorEnvironment.
    /// * layer_index: Inspectors can be nested within the editors of other inspectors.
    /// The layer_index is the count of how deeply nested this inspector will be.
    /// * generate_property_string_values: Should we use `format!("{:?}", field)` to construct string representations
    /// for each property?
    /// * filter: A filter function that controls whether each field will be included in the inspector.
    pub fn from_object(context: InspectorContextArgs) -> Self {
        let InspectorContextArgs {
            root_object,
            object,
            ctx,
            definition_container,
            environment,
            layer_index,
            generate_property_string_values,
            filter,
            hide_name_column,
            base_path,
            has_parent_object,
        } = context;

        let mut entries = Vec::new();

        let mut editors = Vec::new();
        object.fields_ref(&mut |fields_ref| {
            for (i, info) in fields_ref.iter().enumerate() {
                let field_text = if generate_property_string_values {
                    format!("{:?}", info.value)
                } else {
                    Default::default()
                };

                if !filter.pass(info.value) {
                    continue;
                }

                let description = info.description(info.value.type_info_ref().type_name);

                if let Some(definition) = definition_container
                    .definitions()
                    .get(&info.value.type_id())
                {
                    let property_path = if base_path.is_empty() {
                        info.name.to_string()
                    } else {
                        format!("{}.{}", base_path, info.name)
                    };

                    let editor = match definition.property_editor.create_instance(
                        PropertyEditorBuildContext {
                            root_object,
                            build_context: ctx,
                            property_info: info,
                            environment: environment.clone(),
                            definition_container: definition_container.clone(),
                            layer_index,
                            generate_property_string_values,
                            filter: filter.clone(),
                            hide_name_column,
                            base_path: property_path.clone(),
                            has_parent_object,
                        },
                    ) {
                        Ok(instance) => {
                            let (container, editor) = match instance {
                                PropertyEditorInstance::Simple { editor } => (
                                    make_simple_property_container(
                                        if hide_name_column {
                                            Handle::NONE
                                        } else {
                                            create_header(
                                                ctx,
                                                info.display_name,
                                                0.0,
                                                None,
                                                layer_index,
                                            )
                                        },
                                        editor,
                                        &description,
                                        ctx,
                                    ),
                                    editor,
                                ),
                                PropertyEditorInstance::Custom { container, editor } => {
                                    (container, editor)
                                }
                            };

                            entries.push(ContextEntry {
                                property_editor: editor,
                                property_value_type_id: definition.property_editor.value_type_id(),
                                property_editor_definition_container: definition_container.clone(),
                                property_name: info.name.to_string(),
                                property_display_name: info.display_name.to_string(),
                                property_tag: info.tag.to_string(),
                                property_debug_output: field_text.clone(),
                                property_container: container,
                                property_path,
                            });

                            if info.read_only {
                                ctx[editor].set_enabled(false);
                            }

                            container
                        }
                        Err(e) => {
                            err!("Unable to create property editor instance: Reason {e:?}");
                            make_simple_property_container(
                                create_header(ctx, info.display_name, 0.0, None, layer_index),
                                TextBuilder::new(WidgetBuilder::new().on_row(i).on_column(1))
                                    .with_wrap(WrapMode::Word)
                                    .with_vertical_text_alignment(VerticalAlignment::Center)
                                    .with_text(format!(
                                        "Unable to create property \
                                                    editor instance: Reason {e:?}"
                                    ))
                                    .build(ctx),
                                &description,
                                ctx,
                            )
                        }
                    };

                    editors.push(editor);
                } else {
                    editors.push(make_simple_property_container(
                        create_header(ctx, info.display_name, 0.0, None, layer_index),
                        TextBuilder::new(WidgetBuilder::new().on_row(i).on_column(1))
                            .with_wrap(WrapMode::Word)
                            .with_vertical_text_alignment(VerticalAlignment::Center)
                            .with_text(format!(
                                "Property Editor Is Missing For Type {}!",
                                info.value.type_info_ref().type_name
                            ))
                            .build(ctx),
                        &description,
                        ctx,
                    ));
                }
            }
        });

        let copy_value_as_string;
        let copy_value;
        let paste_value;
        let menu = ContextMenuBuilder::new(
            PopupBuilder::new(WidgetBuilder::new().with_visibility(false))
                .with_content(
                    StackPanelBuilder::new(
                        WidgetBuilder::new()
                            .with_child({
                                copy_value_as_string = MenuItemBuilder::new(WidgetBuilder::new())
                                    .with_content(MenuItemContent::text("Copy Value as String"))
                                    .build(ctx);
                                copy_value_as_string
                            })
                            .with_child({
                                copy_value = MenuItemBuilder::new(WidgetBuilder::new())
                                    .with_content(MenuItemContent::text("Copy Value"))
                                    .build(ctx);
                                copy_value
                            })
                            .with_child({
                                paste_value = MenuItemBuilder::new(WidgetBuilder::new())
                                    .with_content(MenuItemContent::text("Paste Value"))
                                    .build(ctx);
                                paste_value
                            }),
                    )
                    .build(ctx),
                )
                .with_restrict_picking(false),
        )
        .build(ctx);
        let menu = RcUiNodeHandle::new(menu, ctx.sender());

        let stack_panel = StackPanelBuilder::new(
            WidgetBuilder::new()
                .with_context_menu(menu.clone())
                .with_children(editors),
        )
        .build(ctx);

        // Assign tab indices for every widget that can accept user input.
        if layer_index == 0 {
            assign_tab_indices(stack_panel, ctx.inner_mut());
        }

        Self {
            stack_panel,
            menu: Menu {
                copy_value_as_string,
                copy_value,
                paste_value,
                menu: Some(menu),
            },
            entries,
            property_definitions: definition_container,
            environment,
            object_type_id: object_type_id(object),
            object_id: fat_ptr_to_addr(object),
            hide_name_column,
            has_parent_object,
            layer_index,
        }
    }

    /// Update the widgets to reflect the value of the given object.
    /// We will iterate through the fields and find the appropriate [PropertyEditorDefinition](editors::PropertyEditorDefinition)
    /// for each field. We call [create_message](editors::PropertyEditorDefinition::create_message) to get each property editor
    /// definition to generate the appropriate message to get the editor widget to update itself.
    pub fn sync(&self, args: SyncArgs) -> Result<(), Vec<InspectorError>> {
        let SyncArgs {
            object,
            ui,
            root_object,
            layer_index,
            generate_property_string_values,
            filter,
            base_path,
            inspector,
        } = args;

        if object_type_id(object) != self.object_type_id
            || fat_ptr_to_addr(object) != self.object_id
        {
            return Err(vec![InspectorError::OutOfSync]);
        }

        let mut sync_errors = Vec::new();

        object.fields_ref(&mut |fields_ref| {
            for info in fields_ref {
                if !filter.pass(info.value) {
                    continue;
                }

                if let Some(constructor) = self
                    .property_definitions
                    .definitions()
                    .get(&info.value.type_id())
                {
                    if let Some(property_editor) = self.find_property_editor(info.name) {
                        let ctx = PropertyEditorMessageContext {
                            root_object,
                            instance: property_editor.property_editor,
                            ui,
                            property_info: info,
                            definition_container: self.property_definitions.clone(),
                            layer_index,
                            environment: self.environment.clone(),
                            generate_property_string_values,
                            filter: filter.clone(),
                            hide_name_column: self.hide_name_column,
                            base_path: base_path.clone(),
                            has_parent_object: self.has_parent_object,
                        };

                        match constructor.property_editor.create_message(ctx) {
                            Ok(message) => {
                                if let Some(mut message) = message {
                                    message.delivery_mode = DeliveryMode::SyncOnly;
                                    ui.send_message(message);
                                }
                            }
                            Err(e) => sync_errors.push(e),
                        }
                    } else {
                        sync_errors.push(InspectorError::OutOfSync);
                    }
                }
            }
        });

        if layer_index == 0 {
            // The stack panel could not exist, if the inspector context was invalidated. This
            // happens when the context is discarded by the inspector widget.
            if ui.is_valid_handle(self.stack_panel) {
                assign_tab_indices(self.stack_panel, ui);
            }
            ui.send(inspector, InspectorMessage::SyncVisuals);
        }

        if sync_errors.is_empty() {
            Ok(())
        } else {
            Err(sync_errors)
        }
    }

    /// Iterates through every property.
    pub fn property_editors(&self) -> impl Iterator<Item = &ContextEntry> + '_ {
        self.entries.iter()
    }

    /// Return the entry for the property with the given name.
    pub fn find_property_editor(&self, name: &str) -> Option<&ContextEntry> {
        self.entries.iter().find(|e| e.property_name == name)
    }

    /// Return the entry for the property with the given tag.
    pub fn find_property_editor_by_tag(&self, tag: &str) -> Option<&ContextEntry> {
        self.entries.iter().find(|e| e.property_tag == tag)
    }

    /// Shortcut for getting the editor widget from the property with the given name.
    /// Returns `Handle::NONE` if there is no property with that name.
    pub fn find_property_editor_widget(&self, name: &str) -> Handle<UiNode> {
        self.find_property_editor(name)
            .map(|e| e.property_editor)
            .unwrap_or_default()
    }

    pub fn is_root(&self) -> bool {
        self.layer_index == 0
    }
}

impl Control for Inspector {
    fn handle_routed_message(&mut self, ui: &mut UserInterface, message: &mut UiMessage) {
        self.widget.handle_routed_message(ui, message);

        fn set_expanders_expanded_state(from: Handle<UiNode>, ui: &UserInterface, expanded: bool) {
            for (h, w) in ui.traverse_iter(from) {
                if w.self_or_field_ref::<Expander>().is_some() {
                    ui.send(h, ExpanderMessage::Expand(expanded));
                }
            }
        }

        if let Some(msg) = message.data_for::<InspectorMessage>(self.handle) {
            match msg {
                InspectorMessage::Context(ctx) => {
                    // Remove previous content.
                    for child in self.children() {
                        if *child != self.thumb {
                            ui.send(*child, WidgetMessage::Remove);
                        }
                    }

                    // Link new panel.
                    ui.send(ctx.stack_panel, WidgetMessage::LinkWith(self.handle));

                    self.context = ctx.clone();

                    ui.post(self.handle, InspectorMessage::ContextChanged);
                    ui.send(
                        self.thumb,
                        WidgetMessage::Visibility(
                            self.context.is_root() && !self.context.entries.is_empty(),
                        ),
                    );
                    ui.send(self.handle, InspectorMessage::SyncVisuals);
                }
                InspectorMessage::SyncVisuals => {
                    ui.send(self.handle, InspectorMessage::SyncVisualsInternal);
                }
                InspectorMessage::SyncVisualsInternal => {
                    ui.send(
                        self.thumb,
                        WidgetMessage::Margin(make_splitter_margin(self.name_column_width)),
                    );
                    self.apply_name_column_width(ui, self.name_column_width);
                }
                InspectorMessage::PropertyContextMenuStatus {
                    can_clone,
                    can_paste,
                } => {
                    ui.send(
                        self.context.menu.copy_value,
                        WidgetMessage::Enabled(*can_clone),
                    );
                    ui.send(
                        self.context.menu.paste_value,
                        WidgetMessage::Enabled(*can_paste),
                    );
                }
                InspectorMessage::ExpandAll => {
                    set_expanders_expanded_state(self.context.stack_panel.to_base(), ui, true);
                }
                InspectorMessage::CollapseAll => {
                    set_expanders_expanded_state(self.context.stack_panel.to_base(), ui, false);
                }
                _ => (),
            }
        } else if let Some(ThumbMessage::DragStarted { position }) = message.data_from(self.thumb) {
            self.on_thumb_drag_started(*position);
        } else if let Some(ThumbMessage::DragDelta { offset }) = message.data_from(self.thumb) {
            self.on_thumb_drag_delta(ui, *offset);
        } else if let Some(ThumbMessage::DragCompleted { position }) = message.data_from(self.thumb)
        {
            self.on_thumb_drag_completed(*position);
        }

        if let Some(PopupMessage::RelayedMessage(popup_message)) = message.data()
            && let Some(mut clipboard) = ui.clipboard_mut()
            && let Some(MenuItemMessage::Click) = popup_message.data()
        {
            if popup_message.destination() == self.context.menu.copy_value_as_string {
                if let Some(entry) = self.find_property_container(message.destination(), ui) {
                    Log::verify(clipboard.set_contents(entry.property_debug_output.clone()));
                }
            } else if popup_message.destination() == self.context.menu.copy_value {
                if let Some(entry) = self.find_property_container(message.destination(), ui) {
                    ui.post(
                        self.handle,
                        InspectorMessage::CopyValue {
                            path: entry.property_path.clone(),
                        },
                    );
                }
            } else if popup_message.destination() == self.context.menu.paste_value
                && let Some(entry) = self.find_property_container(message.destination(), ui)
            {
                ui.post(
                    self.handle,
                    InspectorMessage::PasteValue {
                        dest: entry.property_path.clone(),
                    },
                );
            }
        }

        // Check each message from descendant widget and try to translate it to
        // PropertyChanged message.
        if message.delivery_mode != DeliveryMode::SyncOnly {
            let env = self.context.environment.clone();
            for entry in self.context.entries.iter() {
                if message.destination() == entry.property_editor
                    && let Some(args) = entry
                        .property_editor_definition_container
                        .definitions()
                        .get(&entry.property_value_type_id)
                        .and_then(|e| {
                            e.property_editor
                                .translate_message(PropertyEditorTranslationContext {
                                    environment: env.clone(),
                                    name: &entry.property_name,
                                    message,
                                    definition_container: self.context.property_definitions.clone(),
                                })
                        })
                {
                    ui.post(self.handle, InspectorMessage::PropertyChanged(args));
                }
            }
        }
    }

    fn preview_message(&self, ui: &UserInterface, message: &mut UiMessage) {
        if let Some(PopupMessage::Open) = message.data()
            && let Some(menu) = self.context.menu.menu.clone()
            && message.direction() == MessageDirection::FromWidget
            && menu.handle() == message.destination()
            && let Ok(popup) = ui.try_get_of_type::<Popup>(menu.handle())
            && let Some(entry) = self.find_property_container(popup.owner, ui)
        {
            ui.post(
                self.handle,
                InspectorMessage::PropertyContextMenuOpened {
                    path: entry.property_path.clone(),
                },
            );
        }
    }
}

/// Build an Inspector from a [WidgetBuilder] and an [InspectorContext].
pub struct InspectorBuilder {
    widget_builder: WidgetBuilder,
    context: InspectorContext,
    name_column_width: f32,
}

impl InspectorBuilder {
    pub fn new(widget_builder: WidgetBuilder) -> Self {
        Self {
            widget_builder,
            context: Default::default(),
            name_column_width: 150.0,
        }
    }

    /// Sets the context for the created [Inspector].
    pub fn with_context(mut self, context: InspectorContext) -> Self {
        self.context = context;
        self
    }

    /// If given an inspector context, sets the context for the created inspector.
    /// If given None, does nothing.
    pub fn with_opt_context(mut self, context: Option<InspectorContext>) -> Self {
        if let Some(context) = context {
            self.context = context;
        }
        self
    }

    pub fn with_name_column_width(mut self, name_column_width: f32) -> Self {
        self.name_column_width = name_column_width;
        self
    }

    pub fn build(self, ctx: &mut BuildContext) -> Handle<Inspector> {
        let thumb = if self.context.is_root() {
            ThumbBuilder::new(
                WidgetBuilder::new()
                    .with_horizontal_alignment(HorizontalAlignment::Left)
                    .with_margin(make_splitter_margin(self.name_column_width))
                    .with_child(
                        DecoratorBuilder::new(BorderBuilder::new(
                            WidgetBuilder::new()
                                .with_width(SPLITTER_WIDTH)
                                .with_cursor(Some(CursorIcon::Grab))
                                .with_foreground(ctx.style.property(Style::BRUSH_DARKER)),
                        ))
                        .with_pressable(false)
                        .with_selected(false)
                        .with_normal_brush(ctx.style.property(Style::BRUSH_DARK))
                        .with_hover_brush(ctx.style.property(Style::BRUSH_DARKEST))
                        .build(ctx),
                    ),
            )
            .build(ctx)
        } else {
            Handle::NONE
        };

        let inspector = Inspector {
            widget: self
                .widget_builder
                .with_preview_messages(true)
                .with_child(self.context.stack_panel)
                .with_child(thumb)
                .build(ctx),
            thumb,
            drag_context: None,
            context: self.context,
            name_column_width: self.name_column_width,
        };
        inspector.apply_name_column_width(ctx.inner_mut(), self.name_column_width);
        ctx.add(inspector)
    }
}

#[cfg(test)]
mod test {
    use crate::{
        core::reflect::prelude::*,
        inspector::{FieldAction, HashMapAction, InspectorBuilder, ObjectValue, PropertyAction},
        test::test_widget_deletion,
        widget::WidgetBuilder,
    };
    use fxhash::FxHashMap;

    #[test]
    fn test_deletion() {
        test_widget_deletion(|ctx| InspectorBuilder::new(WidgetBuilder::new()).build(ctx));
    }

    #[test]
    fn test_hash_map_property_action() {
        #[derive(Reflect, Debug, Clone, PartialEq)]
        #[reflect(type_uuid = "4bc11ac7-a87c-4c86-80fe-93660d50ea33")]
        struct MyStruct {
            hash_map: FxHashMap<String, u32>,
        }

        let mut my_struct = MyStruct {
            hash_map: Default::default(),
        };

        // Insert value.
        let key = String::from("stuff");
        let value = 123u32;
        let field_action = FieldAction::HashMapAction(Box::new(HashMapAction::Insert {
            key: ObjectValue::new(key.clone()),
            value: ObjectValue::new(value),
        }));
        PropertyAction::from_field_action(&field_action).apply(
            "hash_map",
            &mut my_struct,
            &mut |result| {
                assert!(result.is_ok());
            },
        );
        assert_eq!(my_struct.hash_map.get(&key), Some(&value));

        // Change key.
        let new_key = String::from("foobar");
        let field_action = FieldAction::HashMapAction(Box::new(HashMapAction::KeyChanged {
            key: ObjectValue::new(key.clone()),
            action: FieldAction::ObjectAction(ObjectValue::new(new_key.clone())),
        }));
        PropertyAction::from_field_action(&field_action).apply(
            "hash_map",
            &mut my_struct,
            &mut |result| {
                assert!(result.is_ok());
            },
        );
        assert_eq!(my_struct.hash_map.get(&key), None);
        assert_eq!(my_struct.hash_map.get(&new_key), Some(&value));
    }
}
