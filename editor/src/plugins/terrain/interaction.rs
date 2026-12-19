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

use super::{
    command::{
        ModifyTerrainHeightCommand, ModifyTerrainHolesCommand, ModifyTerrainLayerMaskCommand,
    },
    gizmo::BrushGizmo,
    panel::BrushPanel,
    settings::{TerrainSettings, TerrainSettingsExtension},
};
use crate::{
    fyrox::{
        core::{
            algebra::{Vector2, Vector3},
            arrayvec::ArrayVec,
            math::vector_to_quat,
            pool::Handle,
            reflect::prelude::*,
            uuid::{Uuid, uuid},
        },
        engine::Engine,
        gui::{
            BuildContext, HorizontalAlignment, Thickness, UserInterface, VerticalAlignment,
            button::Button,
            image::Image,
            key::HotKey,
            message::UiMessage,
            widget::WidgetMessage,
            window::{WindowAlignment, WindowMessage},
        },
        scene::{
            graph::Graph,
            node::Node,
            terrain::{
                Terrain, TerrainRayCastResult,
                brushstroke::{BrushMode, BrushShape, BrushStroke, BrushTarget},
                brushstroke::{BrushSender, BrushThreadMessage, UndoData},
            },
        },
    },
    game_scene::{GameScene, Selection, SelectionContainer},
    interaction::{InteractionMode, make_interaction_mode_button},
    message::MessageSender,
    scene::controller::SceneController,
    settings::Settings,
};
use fyrox::core::err;
use std::{
    fmt::{Debug, Formatter},
    sync::mpsc::channel,
};

fn modify_clamp(x: &mut f32, delta: f32, min: f32, max: f32) {
    *x = (*x + delta).clamp(min, max)
}

fn handle_undo_chunks(undo_chunks: UndoData, sender: &MessageSender) {
    match undo_chunks.target {
        BrushTarget::HeightMap => sender.do_command(ModifyTerrainHeightCommand::new(
            undo_chunks.node,
            undo_chunks.chunks,
        )),
        BrushTarget::HoleMask => sender.do_command(ModifyTerrainHolesCommand::new(
            undo_chunks.node,
            undo_chunks.chunks,
        )),
        BrushTarget::LayerMask { layer } => sender.do_command(ModifyTerrainLayerMaskCommand::new(
            undo_chunks.node,
            undo_chunks.chunks,
            layer,
        )),
    }
}

#[derive(PartialEq, Reflect)]
#[reflect(
    non_cloneable,
    type_uuid = "bc19eff3-3e3a-49c0-9a9d-17d36fccc34e",
    hide_all
)]
pub struct TerrainInteractionMode {
    message_sender: MessageSender,
    brush_sender: Option<BrushSender>,
    interacting: bool,
    brush_gizmo: BrushGizmo,
    prev_brush_position: Option<Vector2<f32>>,
    brush_position: Vector3<f32>,
    brush_value: f32,
    brush_panel: BrushPanel,
    scene_viewer_frame: Handle<Image>,
}

impl Debug for TerrainInteractionMode {
    fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
        write!(f, "TerrainInteractionMode")
    }
}

impl TerrainInteractionMode {
    pub fn new(
        game_scene: &GameScene,
        engine: &mut Engine,
        message_sender: MessageSender,
        scene_viewer_frame: Handle<Image>,
        terrain_settings: &TerrainSettings,
    ) -> Self {
        let brush_panel = BrushPanel::new(
            &mut engine.user_interfaces.first_mut().build_ctx(),
            &terrain_settings.brush,
        );

        Self {
            message_sender,
            brush_sender: None,
            brush_panel,
            brush_gizmo: BrushGizmo::new(game_scene, engine),
            interacting: false,
            brush_value: Default::default(),
            prev_brush_position: None,
            brush_position: Vector3::default(),
            scene_viewer_frame,
        }
    }

    pub fn destroy(mut self, graph: &mut Graph, ui: &UserInterface) {
        self.end_background_thread();
        self.brush_gizmo.destroy(graph);
        self.brush_panel.destroy(ui);
    }

    fn modify_brush_opacity(&mut self, direction: f32, settings: &mut Settings) {
        let settings = settings.modify().of_plugin_mut::<TerrainSettings>();
        modify_clamp(&mut settings.brush.alpha, 0.01 * direction, 0.0, 1.0);
    }

    fn start_background_thread(&mut self) {
        let (sender, receiver) = channel::<BrushThreadMessage>();
        self.brush_sender = Some(BrushSender::new(sender));
        let sender_clone = self.message_sender.clone();
        let mut stroke = BrushStroke::with_chunk_handler(Box::new(move |undo_chunks| {
            handle_undo_chunks(undo_chunks, &sender_clone)
        }));
        match std::thread::Builder::new()
            .name("Terrain Brush".into())
            .spawn(move || stroke.accept_messages(receiver))
        {
            Ok(_) => (),
            Err(_) => {
                err!("Brush thread failed to start.");
                self.brush_sender = None;
            }
        }
    }
    fn end_background_thread(&mut self) {
        self.brush_sender = None;
    }
    fn start_stroke(
        &self,
        terrain: &mut Terrain,
        handle: Handle<Node>,
        shift: bool,
        settings: &Settings,
    ) {
        let settings = settings.of_plugin::<TerrainSettings>();
        let mut brush = settings.brush.clone();
        // Ignore stroke with a non-existent layer index.
        if let BrushTarget::LayerMask { layer } = brush.target
            && layer >= terrain.layers().len()
        {
            return;
        }
        // Reverse the behavior of a brush when shift is held.
        if shift {
            match &mut brush.mode {
                BrushMode::Raise { amount } => {
                    *amount *= -1.0;
                }
                BrushMode::Assign { value } => {
                    *value = 1.0 - *value;
                }
                _ => (),
            }
        }
        let data = terrain.texture_data(brush.target);
        if let Some(sender) = &self.brush_sender {
            sender.start_stroke(brush, handle, data);
        } else {
            err!("Brush thread failure");
        }
    }
    fn draw(&mut self, terrain: &mut Terrain, settings: &Settings) {
        let Some(position) = terrain.project(self.brush_position) else {
            return;
        };
        let settings = settings.of_plugin::<TerrainSettings>();
        let position = match settings.brush.target {
            BrushTarget::HeightMap => terrain.local_to_height_pixel(position),
            BrushTarget::LayerMask { .. } => terrain.local_to_mask_pixel(position),
            BrushTarget::HoleMask => terrain.local_to_hole_pixel(position),
        };
        let scale = match settings.brush.target {
            BrushTarget::HeightMap => terrain.height_grid_scale(),
            BrushTarget::LayerMask { .. } => terrain.mask_grid_scale(),
            BrushTarget::HoleMask => terrain.hole_grid_scale(),
        };
        if let Some(sender) = &self.brush_sender {
            if let Some(start) = self.prev_brush_position.take() {
                settings.brush.smear(start, position, scale, |p, a| {
                    sender.draw_pixel(p, a, self.brush_value)
                });
            } else {
                settings.brush.stamp(position, scale, |p, a| {
                    sender.draw_pixel(p, a, self.brush_value)
                });
            }
            self.prev_brush_position = Some(position);
        }
    }
}

impl InteractionMode for TerrainInteractionMode {
    fn on_left_mouse_button_down(
        &mut self,
        editor_selection: &Selection,
        controller: &mut dyn SceneController,
        engine: &mut Engine,
        mouse_pos: Vector2<f32>,
        frame_size: Vector2<f32>,
        settings: &Settings,
    ) {
        let Some(game_scene) = controller.downcast_mut::<GameScene>() else {
            return;
        };

        let terrain_settings = settings.of_plugin::<TerrainSettings>();

        if let Some(selection) = editor_selection.as_graph()
            && selection.is_single_selection()
        {
            let shift = engine
                .user_interfaces
                .first_mut()
                .keyboard_modifiers()
                .shift;
            let graph = &mut engine.scenes[game_scene.scene].graph;
            let handle = selection.nodes()[0];
            let ray = graph[game_scene.camera_controller.camera].make_ray(mouse_pos, frame_size);
            if let Some(terrain) = graph[handle].cast_mut::<Terrain>() {
                // Pick height value at the point of interaction.
                if let BrushMode::Flatten = &terrain_settings.brush.mode {
                    let mut intersections = ArrayVec::<TerrainRayCastResult, 128>::new();
                    terrain.raycast(ray, &mut intersections, true);

                    let first = intersections.first();
                    if let (Some(closest), BrushTarget::HeightMap) =
                        (first, terrain_settings.brush.target)
                    {
                        self.brush_value = closest.height;
                    } else if let Some(closest) = first {
                        let p = terrain.project(closest.position);
                        self.brush_value = if let Some(position) = p {
                            terrain.interpolate_value(position, terrain_settings.brush.target)
                        } else {
                            0.0
                        };
                    } else {
                        self.brush_value = 0.0;
                    }
                }
                if terrain_settings.brush.target == BrushTarget::HoleMask
                    && !terrain.holes_enabled()
                {
                    err!("Invalid brush stroke. Holes are not enabled on terrain.");
                    return;
                }
                self.start_stroke(terrain, handle, shift, settings);
                self.prev_brush_position = None;
                self.draw(terrain, settings);
                self.interacting = true;
            }
        }
    }

    fn on_left_mouse_button_up(
        &mut self,
        _editor_selection: &Selection,
        _controller: &mut dyn SceneController,
        _engine: &mut Engine,
        _mouse_pos: Vector2<f32>,
        _frame_size: Vector2<f32>,
        _settings: &Settings,
    ) {
        if self.interacting {
            if let Some(s) = &self.brush_sender {
                s.end_stroke()
            }
            self.interacting = false;
        }
    }

    fn on_mouse_move(
        &mut self,
        _mouse_offset: Vector2<f32>,
        mouse_position: Vector2<f32>,
        editor_selection: &Selection,
        controller: &mut dyn SceneController,
        engine: &mut Engine,
        frame_size: Vector2<f32>,
        settings: &Settings,
    ) {
        let Some(game_scene) = controller.downcast_mut::<GameScene>() else {
            return;
        };
        let graph = &mut engine.scenes[game_scene.scene].graph;

        let mut gizmo_visible = false;

        if let Some(selection) = editor_selection.as_graph()
            && selection.is_single_selection()
        {
            let handle = selection.nodes()[0];

            let camera = &graph[game_scene.camera_controller.camera];

            let ray = camera.make_ray(mouse_position, frame_size);
            if let Some(terrain) = graph[handle].cast_mut::<Terrain>() {
                let mut intersections = ArrayVec::<TerrainRayCastResult, 128>::new();
                terrain.raycast(ray, &mut intersections, true);

                if let Some(closest) = intersections.first() {
                    self.brush_position = closest.position;
                    gizmo_visible = true;

                    if self.interacting {
                        self.draw(terrain, settings);
                    }

                    let scale = match settings.of_plugin::<TerrainSettings>().brush.shape {
                        BrushShape::Circle { radius } => {
                            Vector3::new(radius * 2.0, radius * 2.0, 1.0)
                        }
                        BrushShape::Rectangle { width, length } => Vector3::new(width, length, 1.0),
                    };

                    graph[self.brush_gizmo.brush]
                        .local_transform_mut()
                        .set_position(closest.position)
                        .set_scale(scale)
                        .set_rotation(vector_to_quat(closest.normal));
                }
            }
        }
        let gizmo = &mut graph[self.brush_gizmo.brush];
        if gizmo.visibility() != gizmo_visible {
            gizmo.set_visibility(gizmo_visible);
        }
    }

    fn activate(
        &mut self,
        controller: &dyn SceneController,
        engine: &mut Engine,
        settings: &mut Settings,
    ) {
        let Some(game_scene) = controller.downcast_ref::<GameScene>() else {
            return;
        };

        self.start_background_thread();

        self.brush_gizmo
            .set_visible(&mut engine.scenes[game_scene.scene].graph, true);

        self.brush_panel.sync_to_model(
            engine.user_interfaces.first_mut(),
            &settings.of_plugin::<TerrainSettings>().brush,
        );

        engine.user_interfaces.first_mut().send(
            self.brush_panel.window,
            WindowMessage::Open {
                alignment: WindowAlignment::Relative {
                    relative_to: self.scene_viewer_frame.to_base(),
                    horizontal_alignment: HorizontalAlignment::Right,
                    vertical_alignment: VerticalAlignment::Top,
                    margin: Thickness::top_right(5.0),
                },
                modal: false,
                focus_content: false,
            },
        );
    }

    fn deactivate(
        &mut self,
        controller: &dyn SceneController,
        engine: &mut Engine,
        _settings: &mut Settings,
    ) {
        let Some(game_scene) = controller.downcast_ref::<GameScene>() else {
            return;
        };

        self.end_background_thread();

        self.brush_gizmo
            .set_visible(&mut engine.scenes[game_scene.scene].graph, false);

        engine
            .user_interfaces
            .first()
            .send(self.brush_panel.window, WindowMessage::Close);
    }

    fn handle_ui_message(
        &mut self,
        message: &UiMessage,
        editor_selection: &Selection,
        _controller: &mut dyn SceneController,
        _engine: &mut Engine,
        settings: &mut Settings,
    ) {
        if let Some(selection) = editor_selection.as_graph()
            && selection.is_single_selection()
        {
            self.brush_panel.handle_ui_message(message, settings);
        }
    }

    fn on_drop(&mut self, engine: &mut Engine) {
        engine
            .user_interfaces
            .first()
            .send(self.brush_panel.window, WidgetMessage::Remove);
    }

    fn on_hot_key_pressed(
        &mut self,
        hotkey: &HotKey,
        _controller: &mut dyn SceneController,
        engine: &mut Engine,
        settings: &mut Settings,
    ) -> bool {
        let mut processed = false;

        let key_bindings = &settings.of_plugin::<TerrainSettings>().key_bindings;
        if hotkey == &key_bindings.draw_on_mask_mode {
            settings.set_terrain_setting(|s| s.brush.target = BrushTarget::LayerMask { layer: 0 });
            processed = true;
        } else if hotkey == &key_bindings.modify_height_map_mode {
            settings.set_terrain_setting(|s| s.brush.target = BrushTarget::HeightMap);
            processed = true;
        } else if hotkey == &key_bindings.flatten_slopes_mode {
            settings.set_terrain_setting(|s| s.brush.mode = BrushMode::Flatten);
            processed = true;
        } else if hotkey == &key_bindings.increase_brush_size {
            settings.set_terrain_setting(|s| match &mut s.brush.shape {
                BrushShape::Circle { radius } => modify_clamp(radius, 0.05, 0.0, f32::MAX),
                BrushShape::Rectangle { width, length } => {
                    modify_clamp(width, 0.05, 0.0, f32::MAX);
                    modify_clamp(length, 0.05, 0.0, f32::MAX);
                }
            });
            processed = true;
        } else if hotkey == &key_bindings.decrease_brush_size {
            settings.set_terrain_setting(|s| match &mut s.brush.shape {
                BrushShape::Circle { radius } => modify_clamp(radius, -0.05, 0.0, f32::MAX),
                BrushShape::Rectangle { width, length } => {
                    modify_clamp(width, -0.05, 0.0, f32::MAX);
                    modify_clamp(length, -0.05, 0.0, f32::MAX);
                }
            });
            processed = true;
        } else if hotkey == &key_bindings.decrease_brush_opacity {
            self.modify_brush_opacity(-1.0, settings);
            processed = true;
        } else if hotkey == &key_bindings.increase_brush_opacity {
            self.modify_brush_opacity(1.0, settings);
            processed = true;
        } else if hotkey == &key_bindings.prev_layer {
            settings.set_terrain_setting(|s| {
                if let BrushTarget::LayerMask { layer, .. } = &mut s.brush.target {
                    *layer = layer.saturating_sub(1);
                }
            });
            processed = true;
        } else if hotkey == &key_bindings.next_layer {
            settings.set_terrain_setting(|s| {
                if let BrushTarget::LayerMask { layer, .. } = &mut s.brush.target {
                    *layer = layer.saturating_add(1);
                }
            });
            processed = true;
        }

        if processed {
            self.brush_panel.sync_to_model(
                engine.user_interfaces.first_mut(),
                &settings.of_plugin::<TerrainSettings>().brush,
            );
        }

        processed
    }

    fn activation_hotkey(&self, settings: &Settings) -> Option<HotKey> {
        Some(settings.of_plugin::<TerrainSettings>().enable_hotkey)
    }

    fn make_button(&mut self, ctx: &mut BuildContext, selected: bool) -> Handle<Button> {
        let terrain_mode_tooltip = "Edit Terrain - Shortcut: [6]\n\nTerrain edit mode allows you to modify selected \
        terrain.";

        make_interaction_mode_button(
            ctx,
            include_bytes!("../../../resources/terrain.png"),
            terrain_mode_tooltip,
            selected,
        )
    }

    fn uuid(&self) -> Uuid {
        Self::type_info().type_uuid
    }
}
