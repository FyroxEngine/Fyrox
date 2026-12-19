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

use crate::world::SceneItemIcon;
use crate::{
    command::CommandGroup,
    fyrox::{
        asset::manager::ResourceManager,
        core::{
            algebra::Vector3,
            futures::executor::block_on,
            make_relative_path,
            pool::{ErasedHandle, Handle},
        },
        graph::{NodeWrapper, SceneGraph},
        resource::model::{Model, ModelResourceExtension},
        scene::{Scene, node::Node},
    },
    game_scene::{
        GameScene, Selection,
        commands::{
            ChangeSelectionCommand,
            graph::SetGraphNodeChildPosition,
            graph::{AddModelCommand, LinkNodesCommand},
        },
    },
    message::MessageSender,
    scene_item_icon, world,
    world::{WorldViewerDataProvider, item::DropAnchor, selection::GraphSelection},
};
use fyrox::core::NameProvider;
use fyrox::core::color::Color;
use std::{borrow::Cow, path::Path, path::PathBuf};

pub struct EditorSceneWrapper<'a> {
    pub selection: &'a Selection,
    pub game_scene: &'a GameScene,
    pub scene: &'a mut Scene,
    pub path: Option<&'a Path>,
    pub sender: &'a MessageSender,
    pub resource_manager: &'a ResourceManager,
    pub instantiation_scale: Vector3<f32>,
}

impl WorldViewerDataProvider for EditorSceneWrapper<'_> {
    fn root_node(&self) -> ErasedHandle {
        self.game_scene.scene_content_root.into()
    }

    fn path(&self) -> Option<&Path> {
        self.path
    }

    fn children_of(&self, node: ErasedHandle) -> Vec<ErasedHandle> {
        self.scene
            .graph
            .try_get_node(node.into())
            .map(|n| {
                n.children()
                    .iter()
                    .map(|h| ErasedHandle::from(*h))
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default()
    }

    fn child_count_of(&self, node: ErasedHandle) -> usize {
        self.scene
            .graph
            .try_get_node(node.into())
            .map_or(0, |node| node.children().len())
    }

    fn nth_child(&self, node: ErasedHandle, i: usize) -> ErasedHandle {
        self.scene
            .graph
            .node(node.into())
            .children()
            .get(i)
            .cloned()
            .unwrap_or_default()
            .into()
    }

    fn is_node_has_child(&self, node: ErasedHandle, child: ErasedHandle) -> bool {
        self.scene
            .graph
            .try_get_node(node.into())
            .ok()
            .is_some_and(|node| node.children().contains(&child.into()))
    }

    fn parent_of(&self, node: ErasedHandle) -> ErasedHandle {
        self.scene
            .graph
            .try_get_node(node.into())
            .map(|node| node.parent().into())
            .unwrap_or_default()
    }

    fn name_of(&self, node: ErasedHandle) -> Option<Cow<str>> {
        self.scene.graph.try_get_node(node.into()).ok().map(|n| {
            if let Some(resource) = n.resource()
                && let Some(path) = self.resource_manager.resource_path(resource.as_ref())
                && let Some(file_name) = path.file_name()
            {
                let name = format!("{} <{}>", n.name(), file_name.display());
                return Cow::Owned(name);
            }
            Cow::Borrowed(n.name())
        })
    }

    fn is_valid_handle(&self, node: ErasedHandle) -> bool {
        self.scene.graph.is_valid_handle(Handle::<Node>::from(node))
    }

    fn icon_of(&self, node: ErasedHandle) -> Option<SceneItemIcon> {
        let node = self.scene.graph.try_get_node(node.into()).unwrap();
        if node.is_point_light() || node.is_directional_light() || node.is_spot_light() {
            scene_item_icon!("../../resources/light.png", Color::hex("#FFC312"))
        } else if node.is_joint() || node.is_joint2d() {
            scene_item_icon!("../../resources/joint.png", Color::hex("#A3CB38"))
        } else if node.is_rigid_body() || node.is_rigid_body2d() {
            scene_item_icon!("../../resources/rigid_body.png", Color::hex("#009432"))
        } else if node.is_collider() || node.is_collider2d() {
            scene_item_icon!("../../resources/collider.png", Color::hex("#D980FA"))
        } else if node.is_sound() {
            scene_item_icon!("../../resources/sound_source.png", Color::hex("#ED4C67"))
        } else {
            scene_item_icon!("../../resources/cube.png", Color::SILVER)
        }
    }

    fn is_instance(&self, node: ErasedHandle) -> bool {
        self.scene
            .graph
            .try_get_node(node.into())
            .ok()
            .is_some_and(|n| n.resource().is_some())
    }

    fn selection(&self) -> Vec<ErasedHandle> {
        if let Some(graph_selection) = self.selection.as_graph() {
            graph_selection
                .nodes
                .iter()
                .map(|h| ErasedHandle::from(*h))
                .collect::<Vec<_>>()
        } else {
            Default::default()
        }
    }

    fn selection_flags(&self) -> u32 {
        self.selection
            .as_graph()
            .map(|s| s.flags)
            .unwrap_or_default()
    }

    fn on_change_hierarchy_request(
        &self,
        child: ErasedHandle,
        parent: ErasedHandle,
        anchor: DropAnchor,
    ) {
        let child: Handle<Node> = child.into();
        let parent: Handle<Node> = parent.into();

        if let Some(selection) = self.selection.as_graph()
            && selection.nodes.contains(&child)
        {
            let mut commands = CommandGroup::default();

            'selection_loop: for &node_handle in selection.nodes.iter() {
                // Make sure we won't create any loops - child must not have parent in its
                // descendants.
                let mut p = parent;
                while p.is_some() {
                    if p == node_handle {
                        continue 'selection_loop;
                    }
                    p = self.scene.graph[p].parent();
                }

                match anchor {
                    DropAnchor::Side { index_offset, .. } => {
                        if let Some((parents_parent, position)) =
                            self.scene.graph.relative_position(parent, index_offset)
                        {
                            if let Ok(node) = self.scene.graph.try_get_node(node_handle)
                                && node.parent() != parents_parent
                            {
                                commands.push(LinkNodesCommand::new(node_handle, parents_parent));
                            }

                            commands.push(SetGraphNodeChildPosition {
                                node: parents_parent,
                                child: node_handle,
                                position,
                            });
                        }
                    }
                    DropAnchor::OnTop => {
                        commands.push(LinkNodesCommand::new(node_handle, parent));
                    }
                }
            }

            if !commands.is_empty() {
                self.sender.do_command(commands);
            }
        }
    }

    fn on_asset_dropped(&mut self, path: PathBuf, node: ErasedHandle) {
        if let Ok(relative_path) = make_relative_path(path)
            && let Some(model) = self
                .resource_manager
                .try_request::<Model>(relative_path)
                .and_then(|m| block_on(m).ok())
        {
            // Instantiate the model.
            let instance = model.instantiate(self.scene);

            self.scene.graph[instance]
                .local_transform_mut()
                .set_scale(self.instantiation_scale);

            let sub_graph = self.scene.graph.take_reserve_sub_graph(instance);

            let group = CommandGroup::new()
                .with(AddModelCommand::new(sub_graph))
                .with(LinkNodesCommand::new(instance, node.into()))
                .with(ChangeSelectionCommand::new(Selection::new(
                    GraphSelection::single_or_empty(instance),
                )));
            self.sender.do_command(group);
        }
    }

    fn validate(&self) -> Vec<(ErasedHandle, Result<(), String>)> {
        self.scene
            .graph
            .pair_iter()
            .map(|(handle, node)| (handle.into(), node.validate(self.scene)))
            .collect()
    }

    fn on_selection_changed(&self, selection: &[ErasedHandle], from_tree: bool) {
        let mut new_selection = Selection::default();
        for &selected_item in selection {
            match new_selection.as_graph_mut() {
                Some(selection) => selection.insert_or_exclude(selected_item.into()),
                None => {
                    let mut graph_selection = GraphSelection::single_or_empty(selected_item.into());
                    if from_tree {
                        graph_selection.flags = world::TREE_SELECTION_FLAG;
                    }
                    new_selection = Selection::new(graph_selection);
                }
            }
        }

        if &new_selection != self.selection {
            self.sender
                .do_command(ChangeSelectionCommand::new(new_selection));
        }
    }
}
