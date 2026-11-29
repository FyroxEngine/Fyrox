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
    Editor, Message,
    fyrox::{
        core::{dyntype::DynTypeConstructorContainer, reflect::Reflect, some_or_return},
        graph::SceneGraph,
        gui::{inspector::editors::inspectable::InspectablePropertyEditorDefinition, key::HotKey},
        scene::terrain::{Brush, Terrain},
    },
    game_scene::GameScene,
    plugin::EditorPlugin,
    plugins::terrain::panel::{
        make_brush_mode_enum_property_editor_definition,
        make_brush_shape_enum_property_editor_definition,
        make_brush_target_enum_property_editor_definition,
    },
    settings::Settings,
};
use interaction::TerrainInteractionMode;
use settings::TerrainSettings;

pub mod command;
pub mod gizmo;
pub mod interaction;
pub mod panel;
mod settings;

#[derive(Default)]
pub struct TerrainPlugin {}

impl EditorPlugin for TerrainPlugin {
    fn on_register(&mut self, dyn_type_constructors: &DynTypeConstructorContainer) {
        dyn_type_constructors.add::<TerrainSettings, ()>("Terrain Settings");
    }

    fn on_settings_loaded(&mut self, settings: &mut Settings) {
        settings
            .modify()
            .register_plugin_settings::<TerrainSettings>();
    }

    fn on_start(&mut self, editor: &mut Editor) {
        editor
            .property_editors
            .insert(InspectablePropertyEditorDefinition::<TerrainSettings>::new());
        editor
            .property_editors
            .insert(InspectablePropertyEditorDefinition::<Brush>::new());
        editor
            .property_editors
            .insert(make_brush_mode_enum_property_editor_definition());
        editor
            .property_editors
            .insert(make_brush_target_enum_property_editor_definition());
        editor
            .property_editors
            .insert(make_brush_shape_enum_property_editor_definition());
    }

    fn on_message(&mut self, message: &Message, editor: &mut Editor) {
        let entry = editor.scenes.current_scene_entry_mut();
        let game_scene = some_or_return!(entry.controller.downcast_mut::<GameScene>());
        let scene = &mut editor.engine.scenes[game_scene.scene];

        if let Message::SelectionChanged { .. } = message {
            let selected_terrain = entry
                .selection
                .as_graph()
                .and_then(|s| {
                    s.nodes()
                        .iter()
                        .find(|h| scene.graph.is_or_has_field::<Terrain>(**h))
                        .cloned()
                })
                .or_else(|| entry.selection.as_navmesh().map(|s| s.navmesh_node()));

            if selected_terrain.is_some() {
                if entry
                    .interaction_modes
                    .of_type::<TerrainInteractionMode>()
                    .is_none()
                {
                    let settings = editor.settings.of_plugin::<TerrainSettings>();
                    entry.interaction_modes.add(TerrainInteractionMode::new(
                        game_scene,
                        &mut editor.engine,
                        editor.message_sender.clone(),
                        editor.scene_viewer.frame(),
                        settings,
                    ));
                }
            } else {
                if let Some(mode) = entry
                    .interaction_modes
                    .remove_typed::<TerrainInteractionMode>()
                {
                    let ui = editor.engine.user_interfaces.first_mut();
                    mode.destroy(&mut scene.graph, ui);
                }
            }
        }
    }

    fn on_hot_key_pressed(&mut self, hotkey: &HotKey, editor: &mut Editor) -> bool {
        let settings = editor.settings.of_plugin::<TerrainSettings>();
        if &settings.enable_hotkey == hotkey {
            editor.message_sender.send(Message::SetInteractionMode(
                TerrainInteractionMode::type_info().type_uuid,
            ));
            true
        } else {
            false
        }
    }
}
