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
    Message,
    fyrox::{
        core::{pool::Handle, reflect::prelude::*},
        engine::Engine,
        graph::SceneGraph,
        gui::{
            BuildContext, Thickness, UserInterface,
            button::{Button, ButtonBuilder, ButtonMessage},
            grid::{Column, Grid, GridBuilder, Row},
            message::UiMessage,
            widget::{WidgetBuilder, WidgetMessage},
        },
        scene::navmesh::NavigationalMesh,
    },
    game_scene::{GameScene, Selection},
    message::MessageSender,
    plugins::navmesh::{
        self, command::ConnectNavmeshEdgesCommand, interaction::NavmeshInteractionMode,
    },
};

pub struct NavmeshPanel {
    pub root: Handle<Grid>,
    connect_edges: Handle<Button>,
    edit: Handle<Button>,
    sender: MessageSender,
}

impl NavmeshPanel {
    pub fn new(ctx: &mut BuildContext, sender: MessageSender) -> Self {
        let edit = ButtonBuilder::new(
            WidgetBuilder::new()
                .on_column(0)
                .with_height(26.0)
                .with_margin(Thickness::uniform(1.0)),
        )
        .with_text("Edit")
        .build(ctx);

        let connect_edges = ButtonBuilder::new(
            WidgetBuilder::new()
                .on_column(1)
                .with_height(26.0)
                .with_margin(Thickness::uniform(1.0)),
        )
        .with_text("Connect Edges")
        .build(ctx);

        let root = GridBuilder::new(
            WidgetBuilder::new()
                .with_child(edit)
                .with_child(connect_edges),
        )
        .add_row(Row::auto())
        .add_column(Column::stretch())
        .add_column(Column::stretch())
        .build(ctx);

        Self {
            root,
            sender,
            connect_edges,
            edit,
        }
    }

    pub fn handle_ui_message(
        &mut self,
        message: &UiMessage,
        message_sender: &MessageSender,
        editor_selection: &Selection,
    ) {
        if let Some(ButtonMessage::Click) = message.data_from(self.connect_edges) {
            if let Some(selection) = navmesh::fetch_selection(editor_selection) {
                let mut edges = selection.edges();
                if let (Some(first_edge), Some(second_edge)) = (edges.next(), edges.next()) {
                    self.sender.do_command(ConnectNavmeshEdgesCommand::new(
                        selection.navmesh_node(),
                        [*first_edge, *second_edge],
                    ));
                }
            }
        } else if let Some(ButtonMessage::Click) = message.data_from(self.edit) {
            message_sender.send(Message::SetInteractionMode(
                NavmeshInteractionMode::type_info().type_uuid,
            ))
        }
    }

    pub fn sync_to_model(
        &mut self,
        engine: &Engine,
        editor_selection: &Selection,
        game_scene: &GameScene,
    ) {
        let mut navmesh_selected = false;

        let graph = &engine.scenes[game_scene.scene].graph;
        if let Some(selection) = navmesh::fetch_selection(editor_selection) {
            navmesh_selected = graph
                .try_get_of_type::<NavigationalMesh>(selection.navmesh_node())
                .is_ok();
        }

        if navmesh_selected {
            let ui = engine.user_interfaces.first();

            ui.send(
                self.connect_edges,
                WidgetMessage::Enabled(
                    navmesh::fetch_selection(editor_selection)
                        .is_some_and(|s| s.edges().count() >= 2),
                ),
            );
        }
    }

    pub fn destroy(self, ui: &UserInterface) {
        ui.send(self.root, WidgetMessage::Remove);
    }
}
