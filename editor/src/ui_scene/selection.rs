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

use crate::game_scene::EntityInfo;
use crate::scene::controller::SceneController;
use crate::{
    command::{Command, CommandGroup, SetPropertyCommand, make_command},
    fyrox::{
        core::{pool::Handle, reflect::Reflect, some_or_return},
        engine::Engine,
        graph::{NodeWrapper, SceneGraph},
        gui::{UiNode, inspector::PropertyChanged},
        scene::SceneContainer,
    },
    game_scene::{SelectionContainer, commands::ChangeSelectionCommand},
    message::MessageSender,
    ui_scene::{
        UiScene,
        commands::{
            UiSceneContext, graph::DeleteWidgetsSubGraphCommand,
            widget::RevertWidgetPropertyCommand,
        },
    },
};

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct UiSelection {
    pub widgets: Vec<Handle<UiNode>>,
    pub flags: u32,
}

impl SelectionContainer for UiSelection {
    fn len(&self) -> usize {
        self.widgets.len()
    }

    fn first_selected_entity(
        &self,
        controller: &dyn SceneController,
        _scenes: &SceneContainer,
        callback: &mut dyn FnMut(EntityInfo),
    ) {
        let ui_scene = some_or_return!(controller.downcast_ref::<UiScene>());
        if let Some(first) = self.widgets.first()
            && let Ok(widget) = ui_scene.ui.try_get_node(*first)
        {
            (callback)(EntityInfo {
                selection_entity: first,
                entity: widget.inner_ref(),
                has_inheritance_parent: widget.has_inheritance_parent(),
                read_only: false,
            })
        }
    }

    fn on_property_changed(
        &mut self,
        controller: &mut dyn SceneController,
        args: &PropertyChanged,
        _engine: &mut Engine,
        sender: &MessageSender,
    ) {
        let ui_scene = some_or_return!(controller.downcast_ref::<UiScene>());
        let group = self
            .widgets
            .iter()
            .filter_map(|&node_handle| {
                let widget = ui_scene.ui.try_get_node(node_handle).ok()?;
                if args.is_inheritable() {
                    // Prevent reverting property value if there's no parent resource.
                    if widget.resource().is_some() {
                        Some(Command::new(RevertWidgetPropertyCommand::new(
                            args.path(),
                            node_handle,
                        )))
                    } else {
                        None
                    }
                } else {
                    make_command(args, move |ctx| {
                        ctx.get_mut::<UiSceneContext>().widget_mut(node_handle)
                    })
                }
            })
            .collect::<Vec<_>>();

        sender.do_command_group_with_inheritance(group, args);
    }

    fn paste_property(&mut self, path: &str, value: &dyn Reflect, sender: &MessageSender) {
        let group = self
            .widgets
            .iter()
            .filter_map(|&node_handle| {
                value.try_clone_box().map(|value| {
                    Command::new(SetPropertyCommand::new(
                        path.to_string(),
                        value,
                        move |ctx| ctx.get_mut::<UiSceneContext>().widget_mut(node_handle),
                    ))
                })
            })
            .collect::<Vec<_>>();

        sender.do_command_group(group);
    }

    fn make_delete_selection_command(
        &self,
        controller: &dyn SceneController,
        _engine: &Engine,
    ) -> Option<Command> {
        if self.is_empty() {
            return None;
        }

        let ui_scene = controller.downcast_ref::<UiScene>()?;

        let mut selection = self.clone();

        selection
            .widgets
            .retain(|n| ui_scene.ui.can_be_deleted(*n, ui_scene.ui.root()));

        if selection.is_empty() {
            return None;
        }

        // Change selection first.
        let root_nodes = ui_scene.ui.root_nodes(&selection.widgets);
        let command_group = CommandGroup::new()
            .with(ChangeSelectionCommand::new(Default::default()))
            .with_many(
                root_nodes
                    .into_iter()
                    .map(DeleteWidgetsSubGraphCommand::new),
            );
        Some(Command::new(command_group))
    }
}

impl UiSelection {
    /// Creates new selection as single if node handle is not none, and empty if it is.
    pub fn single_or_empty(node: Handle<UiNode>) -> Self {
        if node.is_none() {
            Self {
                widgets: Default::default(),
                flags: 0,
            }
        } else {
            Self {
                widgets: vec![node],
                flags: 0,
            }
        }
    }

    pub fn is_empty(&self) -> bool {
        self.widgets.is_empty()
    }

    pub fn len(&self) -> usize {
        self.widgets.len()
    }

    pub fn insert_or_exclude(&mut self, handle: Handle<UiNode>) {
        if let Some(position) = self.widgets.iter().position(|&h| h == handle) {
            self.widgets.remove(position);
        } else {
            self.widgets.push(handle);
        }
    }
}
