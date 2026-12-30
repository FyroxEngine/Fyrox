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

//! Collider shape editing plugin.

mod ball;
mod ball2d;
mod capsule;
mod capsule2d;
mod cone;
mod cuboid;
mod cuboid2d;
mod cylinder;
mod dummy;
mod panel;
mod segment;
mod segment2d;
mod triangle;
mod triangle2d;

use super::inspector::InspectorPlugin;
use crate::interaction::{InteractionMode, make_interaction_mode_button};
use crate::scene::controller::SceneController;
use crate::{
    Editor, Message,
    command::SetPropertyCommand,
    fyrox::{
        core::uuid::Uuid, gui::button::Button, gui::widget::WidgetMessage, scene::camera::Camera,
        scene::pivot::Pivot,
    },
    fyrox::{
        core::{
            algebra::{UnitQuaternion, Vector2, Vector3},
            color::Color,
            math::{Matrix4Ext, plane::Plane},
            pool::Handle,
            reflect::prelude::*,
            some_or_return,
        },
        engine::Engine,
        graph::{NodeWrapper, SceneGraph},
        gui::{BuildContext, message::UiMessage},
        material::{
            Material, MaterialResource,
            shader::{ShaderResource, ShaderResourceExtension},
        },
        scene::{
            Scene,
            base::BaseBuilder,
            collider::{Collider, ColliderShape},
            dim2,
            node::Node,
            sprite::Sprite,
            sprite::SpriteBuilder,
        },
    },
    game_scene::camera::PickingOptions,
    game_scene::interaction::{
        calculate_gizmo_distance_scaling, gizmo::move_gizmo::MoveGizmo, plane::PlaneKind,
    },
    game_scene::{GameScene, Selection, commands::GameSceneContext},
    load_texture,
    message::MessageSender,
    plugin::EditorPlugin,
    plugins::collider::{
        ball::BallShapeGizmo, ball2d::Ball2DShapeGizmo, capsule::CapsuleShapeGizmo,
        capsule2d::Capsule2DShapeGizmo, cone::ConeShapeGizmo, cuboid::CuboidShapeGizmo,
        cuboid2d::Cuboid2DShapeGizmo, cylinder::CylinderShapeGizmo, dummy::DummyShapeGizmo,
        panel::ColliderControlPanel, segment::SegmentShapeGizmo, segment2d::Segment2DShapeGizmo,
        triangle::TriangleShapeGizmo, triangle2d::Triangle2DShapeGizmo,
    },
    settings::Settings,
};
use fyrox::gui::key::HotKey;
use std::fmt::{Debug, Formatter};
use std::sync::LazyLock;

fn try_get_collider_shape(collider: Handle<Node>, scene: &Scene) -> Option<ColliderShape> {
    scene
        .graph
        .try_get_of_type::<Collider>(collider)
        .ok()
        .map(|c| c.shape().clone())
}

fn try_get_collider_shape_mut(
    collider: Handle<Node>,
    scene: &mut Scene,
) -> Option<&mut ColliderShape> {
    scene
        .graph
        .try_get_mut_of_type::<Collider>(collider)
        .ok()
        .map(|c| c.shape_mut())
}

fn try_get_collider_shape_2d(
    collider: Handle<Node>,
    scene: &Scene,
) -> Option<dim2::collider::ColliderShape> {
    scene
        .graph
        .try_get_of_type::<dim2::collider::Collider>(collider)
        .ok()
        .map(|c| c.shape().clone())
}

fn try_get_collider_shape_mut_2d(
    collider: Handle<Node>,
    scene: &mut Scene,
) -> Option<&mut dim2::collider::ColliderShape> {
    scene
        .graph
        .try_get_mut_of_type::<dim2::collider::Collider>(collider)
        .ok()
        .map(|c| c.shape_mut())
}

trait ShapeGizmoTrait {
    fn for_each_handle(&self, func: &mut dyn FnMut(Handle<Sprite>));

    fn handle_local_position(
        &self,
        handle: Handle<Sprite>,
        collider: Handle<Node>,
        scene: &Scene,
    ) -> Option<Vector3<f32>>;

    fn handle_major_axis(
        &self,
        _handle: Handle<Sprite>,
        _collider: Handle<Node>,
        _scene: &Scene,
    ) -> Option<Vector3<f32>> {
        None
    }

    fn value_by_handle(
        &self,
        handle: Handle<Sprite>,
        collider: Handle<Node>,
        scene: &Scene,
    ) -> Option<ShapeHandleValue>;

    fn set_value_by_handle(
        &self,
        handle: Handle<Sprite>,
        value: ShapeHandleValue,
        collider: Handle<Node>,
        scene: &mut Scene,
    );

    fn is_vector_handle(&self, _handle: Handle<Sprite>) -> bool {
        false
    }

    fn reset_handles(&self, scene: &mut Scene) {
        self.for_each_handle(&mut |handle| {
            scene.graph[handle].set_color(Color::MAROON);
        });
    }

    fn destroy(self: Box<Self>, scene: &mut Scene) {
        self.for_each_handle(&mut |handle| scene.graph.remove_node(handle));
    }

    fn has_handle(&self, handle: Handle<Sprite>) -> bool {
        let mut has_handle = false;
        self.for_each_handle(&mut |other_handle| {
            if other_handle == handle {
                has_handle = true
            }
        });
        has_handle
    }

    fn set_visibility(&self, scene: &mut Scene, visibility: bool) {
        self.for_each_handle(&mut |handle| {
            scene.graph[handle].set_visibility(visibility);
        })
    }

    fn try_sync_to_collider(
        &self,
        collider: Handle<Node>,
        camera: Handle<Camera>,
        scene: &mut Scene,
    ) -> bool {
        let mut is_ok = true;
        let transform = scene.graph[collider].global_transform();
        self.for_each_handle(&mut |handle| {
            if let Some(local_position) = self.handle_local_position(handle, collider, scene) {
                let scale = calculate_gizmo_distance_scaling(&scene.graph, camera, handle);

                let sprite = &mut scene.graph[handle];
                sprite
                    .local_transform_mut()
                    .set_position(transform.transform_point(&local_position.into()).coords)
                    .set_scale(scale)
                    .set_rotation(UnitQuaternion::from_matrix_eps(
                        &transform.basis(),
                        f32::EPSILON,
                        16,
                        Default::default(),
                    ));
                sprite.set_size(0.05 * scale.x);
            } else {
                is_ok = false;
            }
        });
        is_ok
    }
}

fn make_shape_gizmo(
    collider: Handle<Node>,
    scene: &mut Scene,
    root: Handle<Pivot>,
    visible: bool,
) -> Box<dyn ShapeGizmoTrait> {
    if let Ok(collider) = scene.graph.try_get_of_type::<Collider>(collider) {
        let shape = collider.shape().clone();
        use fyrox::scene::collider::ColliderShape;
        match shape {
            ColliderShape::Ball(_) => Box::new(BallShapeGizmo::new(root, visible, scene)),
            ColliderShape::Cylinder(_) => Box::new(CylinderShapeGizmo::new(visible, root, scene)),
            ColliderShape::Cone(_) => Box::new(ConeShapeGizmo::new(visible, root, scene)),
            ColliderShape::Cuboid(_) => Box::new(CuboidShapeGizmo::new(visible, root, scene)),
            ColliderShape::Capsule(_) => Box::new(CapsuleShapeGizmo::new(visible, root, scene)),
            ColliderShape::Segment(_) => Box::new(SegmentShapeGizmo::new(root, visible, scene)),
            ColliderShape::Triangle(_) => Box::new(TriangleShapeGizmo::new(root, visible, scene)),
            ColliderShape::Trimesh(_)
            | ColliderShape::Heightfield(_)
            | ColliderShape::Polyhedron(_) => Box::new(DummyShapeGizmo),
        }
    } else if let Ok(collider) = scene
        .graph
        .try_get_of_type::<dim2::collider::Collider>(collider)
    {
        let shape = collider.shape().clone();
        use dim2::collider::ColliderShape;
        match shape {
            ColliderShape::Ball(_) => Box::new(Ball2DShapeGizmo::new(root, visible, scene)),
            ColliderShape::Cuboid(_) => Box::new(Cuboid2DShapeGizmo::new(visible, root, scene)),
            ColliderShape::Capsule(_) => Box::new(Capsule2DShapeGizmo::new(visible, root, scene)),
            ColliderShape::Segment(_) => Box::new(Segment2DShapeGizmo::new(root, visible, scene)),
            ColliderShape::Triangle(_) => Box::new(Triangle2DShapeGizmo::new(root, visible, scene)),
            ColliderShape::Trimesh(_)
            | ColliderShape::Heightfield(_)
            | ColliderShape::TileMap(_) => Box::new(DummyShapeGizmo),
        }
    } else {
        Box::new(DummyShapeGizmo)
    }
}

#[cfg(feature = "backend_opengl")]
static GIZMO_SHADER: LazyLock<ShaderResource> = LazyLock::new(|| {
    ShaderResource::from_str(
        Uuid::new_v4(),
        include_str!("../../../resources/shaders/opengl/sprite_gizmo.shader"),
        Default::default(),
    )
    .unwrap()
});

#[cfg(not(feature = "backend_opengl"))]
static GIZMO_SHADER: LazyLock<ShaderResource> = LazyLock::new(|| {
    ShaderResource::from_str(
        Uuid::new_v4(),
        include_str!("../../../resources/shaders/wgpu/sprite_gizmo.shader"),
        Default::default(),
    )
    .unwrap()
});

fn make_handle(scene: &mut Scene, root: Handle<Pivot>, visible: bool) -> Handle<Sprite> {
    let mut material = Material::from_shader(GIZMO_SHADER.clone());

    material.bind(
        "diffuseTexture",
        load_texture!("../../../resources/circle.png"),
    );

    let handle = SpriteBuilder::new(BaseBuilder::new().with_visibility(visible))
        .with_material(MaterialResource::new_embedded(material))
        .with_size(0.05)
        .with_color(Color::MAROON)
        .build(&mut scene.graph);

    scene.graph.link_nodes(handle, root);

    handle
}

#[derive(Copy, Clone, PartialEq, Reflect, Debug)]
#[reflect(non_cloneable, type_uuid = "42b19406-299d-4c3d-a7e3-77b41817ae71")]
enum ShapeHandleValue {
    Scalar(f32),
    Vector(Vector3<f32>),
}

impl ShapeHandleValue {
    fn into_scalar(self) -> f32 {
        match self {
            ShapeHandleValue::Scalar(scalar) => scalar,
            ShapeHandleValue::Vector(_) => {
                unreachable!()
            }
        }
    }

    fn into_vector(self) -> Vector3<f32> {
        match self {
            ShapeHandleValue::Scalar(_) => unreachable!(),
            ShapeHandleValue::Vector(vector) => vector,
        }
    }
}

#[derive(Clone, PartialEq, Reflect, Debug)]
#[reflect(non_cloneable, type_uuid = "70d6130f-da5d-4f14-bbfd-0744927053a0")]
enum ColliderInitialShape {
    TwoD(dim2::collider::ColliderShape),
    ThreeD(ColliderShape),
}

#[derive(PartialEq, Reflect, Debug)]
#[reflect(non_cloneable, type_uuid = "e9aac4a5-0755-4d94-94ff-dfa37b40d5ca")]
struct DragContext {
    handle: Handle<Sprite>,
    initial_handle_position: Vector3<f32>,
    #[reflect(hidden)]
    plane: Plane,
    initial_value: ShapeHandleValue,
    handle_major_axis: Option<Vector3<f32>>,
    plane_kind: Option<PlaneKind>,
    initial_shape: ColliderInitialShape,
}

#[derive(Reflect)]
#[reflect(
    non_cloneable,
    non_comparable,
    type_uuid = "a012dd4c-ce6d-4e7e-8879-fd8eddaa9677"
)]
pub struct ColliderShapeInteractionMode {
    collider: Handle<Node>,
    #[reflect(hidden)]
    shape_gizmo: Box<dyn ShapeGizmoTrait>,
    move_gizmo: MoveGizmo,
    #[reflect(hidden)]
    drag_context: Option<DragContext>,
    selected_handle: Handle<Sprite>,
    message_sender: MessageSender,
}

impl Debug for ColliderShapeInteractionMode {
    fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
        write!(f, "ColliderShapeInteractionMode")
    }
}

impl ColliderShapeInteractionMode {
    fn set_visibility(
        &mut self,
        controller: &dyn SceneController,
        engine: &mut Engine,
        visibility: bool,
    ) {
        let Some(game_scene) = controller.downcast_ref::<GameScene>() else {
            return;
        };

        let scene = &mut engine.scenes[game_scene.scene];

        self.set_scene_visibility(scene, visibility);
    }

    fn set_scene_visibility(&mut self, scene: &mut Scene, visibility: bool) {
        self.shape_gizmo.set_visibility(scene, visibility);
        self.move_gizmo.set_visible(
            &mut scene.graph,
            visibility && self.shape_gizmo.is_vector_handle(self.selected_handle),
        );
    }

    pub fn destroy(self, scene: &mut Scene) {
        self.shape_gizmo.destroy(scene);
        self.move_gizmo.destroy(&mut scene.graph);
    }
}

impl InteractionMode for ColliderShapeInteractionMode {
    fn on_left_mouse_button_down(
        &mut self,
        _editor_selection: &Selection,
        controller: &mut dyn SceneController,
        engine: &mut Engine,
        mouse_position: Vector2<f32>,
        _frame_size: Vector2<f32>,
        settings: &Settings,
    ) {
        let Some(game_scene) = controller.downcast_mut::<GameScene>() else {
            return;
        };

        let scene = &mut engine.scenes[game_scene.scene];

        if let Some(result) = game_scene.camera_controller.pick(
            &scene.graph,
            PickingOptions {
                cursor_pos: mouse_position,
                editor_only: true,
                filter: Some(&mut |handle, _| handle != self.move_gizmo.origin),
                ignore_back_faces: false,
                use_picking_loop: false,
                method: Default::default(),
                settings: &settings.selection,
            },
        ) {
            let initial_position = scene.graph[result.node].global_position();
            let camera_view_dir = scene.graph[game_scene.camera_controller.camera]
                .look_vector()
                .try_normalize(f32::EPSILON)
                .unwrap_or_default();
            let plane = Plane::from_normal_and_point(&-camera_view_dir, &initial_position)
                .unwrap_or_default();
            let collider_node = &scene.graph[self.collider];

            let initial_shape =
                if let Some(collider) = collider_node.self_or_field_ref::<Collider>() {
                    ColliderInitialShape::ThreeD(collider.shape().clone())
                } else if let Some(collider_2d) =
                    collider_node.self_or_field_ref::<dim2::collider::Collider>()
                {
                    ColliderInitialShape::TwoD(collider_2d.shape().clone())
                } else {
                    unreachable!();
                };

            let handle = result.node.to_variant();
            if let Some(handle_value) =
                self.shape_gizmo
                    .value_by_handle(handle, self.collider, scene)
            {
                self.selected_handle = handle;

                self.drag_context = Some(DragContext {
                    handle: result.node.to_variant(),
                    initial_handle_position: initial_position,
                    plane,
                    handle_major_axis: self.shape_gizmo.handle_major_axis(
                        self.selected_handle,
                        self.collider,
                        scene,
                    ),
                    initial_value: handle_value,
                    plane_kind: None,
                    initial_shape,
                })
            } else if let Some(plane_kind) =
                self.move_gizmo.handle_pick(result.node, &mut scene.graph)
                && let Some(handle_value) =
                    self.shape_gizmo
                        .value_by_handle(self.selected_handle, self.collider, scene)
            {
                self.drag_context = Some(DragContext {
                    handle: self.selected_handle,
                    initial_handle_position: initial_position,
                    plane,
                    handle_major_axis: None,
                    initial_value: handle_value,
                    plane_kind: Some(plane_kind),
                    initial_shape,
                })
            }
        }
    }

    fn on_left_mouse_button_up(
        &mut self,
        _editor_selection: &Selection,
        controller: &mut dyn SceneController,
        engine: &mut Engine,
        _mouse_pos: Vector2<f32>,
        _frame_size: Vector2<f32>,
        _settings: &Settings,
    ) {
        let Some(game_scene) = controller.downcast_mut::<GameScene>() else {
            return;
        };

        let scene = &mut engine.scenes[game_scene.scene];

        if let Some(drag_context) = self.drag_context.take() {
            let collider = self.collider;

            let value = if let (Ok(collider), ColliderInitialShape::ThreeD(shape)) = (
                scene.graph.try_get_mut_of_type::<Collider>(collider),
                drag_context.initial_shape.clone(),
            ) {
                Box::new(std::mem::replace(collider.shape_mut(), shape)) as Box<dyn Reflect>
            } else if let (Ok(collider), ColliderInitialShape::TwoD(shape)) = (
                scene
                    .graph
                    .try_get_mut_of_type::<dim2::collider::Collider>(collider),
                drag_context.initial_shape.clone(),
            ) {
                Box::new(std::mem::replace(collider.shape_mut(), shape)) as Box<dyn Reflect>
            } else {
                unreachable!();
            };

            let command = SetPropertyCommand::new("shape".into(), value, move |ctx| {
                ctx.get_mut::<GameSceneContext>()
                    .scene
                    .graph
                    .try_get_node_mut(collider)
                    .ok()
                    .map(|n| n as &mut dyn Reflect)
            });
            self.message_sender.do_command(command);
        }
    }

    fn on_mouse_move(
        &mut self,
        mouse_offset: Vector2<f32>,
        mouse_position: Vector2<f32>,
        _editor_selection: &Selection,
        controller: &mut dyn SceneController,
        engine: &mut Engine,
        frame_size: Vector2<f32>,
        settings: &Settings,
    ) {
        let Some(game_scene) = controller.downcast_mut::<GameScene>() else {
            return;
        };

        let scene = &mut engine.scenes[game_scene.scene];

        self.shape_gizmo.reset_handles(scene);
        self.move_gizmo.reset_state(&mut scene.graph);

        if let Some(result) = game_scene.camera_controller.pick(
            &scene.graph,
            PickingOptions {
                cursor_pos: mouse_position,
                editor_only: true,
                filter: Some(&mut |handle, _| handle != self.move_gizmo.origin),
                ignore_back_faces: false,
                use_picking_loop: false,
                method: Default::default(),
                settings: &settings.selection,
            },
        ) {
            if self.shape_gizmo.has_handle(result.node.to_variant()) {
                scene.graph[result.node]
                    .as_sprite_mut()
                    .set_color(Color::RED);
            }

            self.move_gizmo.handle_pick(result.node, &mut scene.graph);
        }

        if let Some(drag_context) = self.drag_context.as_ref() {
            match drag_context.initial_value {
                ShapeHandleValue::Scalar(initial_value) => {
                    let camera = &scene.graph[game_scene.camera_controller.camera];
                    let ray = camera.make_ray(mouse_position, frame_size);
                    if let Some(intersection) = ray.plane_intersection_point(&drag_context.plane) {
                        let inv_transform = scene.graph[self.collider]
                            .global_transform()
                            .try_inverse()
                            .unwrap_or_default();
                        let local_space_drag_dir = inv_transform.transform_vector(
                            &(intersection - drag_context.initial_handle_position),
                        );
                        let sign = local_space_drag_dir
                            .dot(&drag_context.handle_major_axis.unwrap_or_default())
                            .signum();
                        let delta = sign
                            * drag_context
                                .initial_handle_position
                                .metric_distance(&intersection);

                        self.shape_gizmo.set_value_by_handle(
                            drag_context.handle,
                            ShapeHandleValue::Scalar(initial_value + delta),
                            self.collider,
                            scene,
                        );
                    }
                }
                ShapeHandleValue::Vector(_) => {
                    if let Some(plane_kind) = drag_context.plane_kind {
                        let value = self
                            .shape_gizmo
                            .value_by_handle(drag_context.handle, self.collider, scene)
                            .unwrap()
                            .into_vector();

                        let global_offset = self.move_gizmo.calculate_offset(
                            &scene.graph,
                            game_scene.camera_controller.camera,
                            mouse_offset,
                            mouse_position,
                            frame_size,
                            plane_kind,
                        );

                        let local_offset = scene.graph[self.collider]
                            .global_transform()
                            .try_inverse()
                            .unwrap_or_default()
                            .transform_vector(&global_offset);

                        self.shape_gizmo.set_value_by_handle(
                            drag_context.handle,
                            ShapeHandleValue::Vector(value + local_offset),
                            self.collider,
                            scene,
                        );
                    }
                }
            }
        }
    }

    fn update(
        &mut self,
        _editor_selection: &Selection,
        controller: &mut dyn SceneController,
        engine: &mut Engine,
        _settings: &mut Settings,
    ) {
        let Some(game_scene) = controller.downcast_mut::<GameScene>() else {
            return;
        };

        let scene = &mut engine.scenes[game_scene.scene];

        if !self.shape_gizmo.try_sync_to_collider(
            self.collider,
            game_scene.camera_controller.camera,
            scene,
        ) {
            let new_gizmo =
                make_shape_gizmo(self.collider, scene, game_scene.editor_objects_root, true);

            let old_gizmo = std::mem::replace(&mut self.shape_gizmo, new_gizmo);

            old_gizmo.destroy(scene);
        }

        self.move_gizmo.set_visible(
            &mut scene.graph,
            self.shape_gizmo.is_vector_handle(self.selected_handle),
        );
        let scale = calculate_gizmo_distance_scaling(
            &scene.graph,
            game_scene.camera_controller.camera,
            self.move_gizmo.origin,
        );
        if let Some(handle_local_position) =
            self.shape_gizmo
                .handle_local_position(self.selected_handle, self.collider, scene)
        {
            let transform = scene.graph[self.collider].global_transform();
            let position = transform
                .transform_point(&handle_local_position.into())
                .coords;
            self.move_gizmo
                .transform(&mut scene.graph)
                .set_position(position)
                .set_scale(scale);
        }
    }

    fn activate(
        &mut self,
        controller: &dyn SceneController,
        engine: &mut Engine,
        _settings: &mut Settings,
    ) {
        self.set_visibility(controller, engine, true)
    }

    fn deactivate(
        &mut self,
        controller: &dyn SceneController,
        engine: &mut Engine,
        _settings: &mut Settings,
    ) {
        self.set_visibility(controller, engine, false)
    }

    fn activation_hotkey(&self, _settings: &Settings) -> Option<HotKey> {
        // TODO.
        None
    }

    fn make_button(&mut self, ctx: &mut BuildContext, selected: bool) -> Handle<Button> {
        make_interaction_mode_button(
            ctx,
            include_bytes!("../../../resources/triangle.png"),
            "Edit Collider Shape",
            selected,
        )
    }

    fn uuid(&self) -> Uuid {
        Self::type_info().type_uuid
    }
}

#[derive(Default)]
pub struct ColliderPlugin {
    panel: Option<ColliderControlPanel>,
}

impl ColliderPlugin {
    fn on_selection(&mut self, editor: &mut Editor) -> bool {
        let mut needs_panel = false;
        let entry = editor.scenes.current_scene_entry_mut();
        let game_scene = some_or_return!(entry.controller.downcast_mut::<GameScene>(), false);
        let scene = &mut editor.engine.scenes[game_scene.scene];
        if let Some(mode) = entry
            .interaction_modes
            .remove_typed::<ColliderShapeInteractionMode>()
        {
            mode.destroy(scene);
        }

        let first_selected_collider = entry.selection.as_graph().and_then(|n| {
            n.nodes().iter().find(|h| {
                scene.graph.is_or_has_field::<Collider>(**h)
                    || scene.graph.is_or_has_field::<dim2::collider::Collider>(**h)
            })
        });

        if let Some(first_selected_collider) = first_selected_collider {
            needs_panel = true;
            let shape_gizmo = make_shape_gizmo(
                *first_selected_collider,
                scene,
                game_scene.editor_objects_root,
                false,
            );

            let move_gizmo = MoveGizmo::new(game_scene, &mut editor.engine);

            entry.interaction_modes.add(ColliderShapeInteractionMode {
                collider: *first_selected_collider,
                shape_gizmo,
                move_gizmo,
                drag_context: None,
                selected_handle: Default::default(),
                message_sender: editor.message_sender.clone(),
            });
        }
        needs_panel
    }
}

impl EditorPlugin for ColliderPlugin {
    fn on_ui_message(&mut self, message: &mut UiMessage, editor: &mut Editor) {
        let entry = editor.scenes.current_scene_entry_mut();
        let game_scene = some_or_return!(entry.controller.downcast_mut::<GameScene>());
        let panel = some_or_return!(self.panel.as_mut());
        panel.handle_ui_message(
            message,
            &editor.engine,
            game_scene,
            &entry.selection,
            &editor.message_sender,
        );
    }

    fn on_message(&mut self, message: &Message, editor: &mut Editor) {
        if !matches!(message, Message::SelectionChanged { .. }) {
            return;
        }
        let needs_panel = self.on_selection(editor);
        if needs_panel && self.panel.is_none() {
            let inspector = editor.plugins.get::<InspectorPlugin>();
            let ui = editor.engine.user_interfaces.first_mut();
            let panel = ColliderControlPanel::new(&mut ui.build_ctx());
            ui.send(panel.root_widget, WidgetMessage::link_with(inspector.head));
            self.panel = Some(panel);
        } else if !needs_panel && let Some(panel) = self.panel.take() {
            let ui = editor.engine.user_interfaces.first();
            panel.destroy(ui);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use fyrox::scene::{pivot::PivotBuilder, sprite::SpriteBuilder};
    use std::sync::mpsc::channel;

    struct TestShapeGizmo {
        handle: Handle<Sprite>,
        vector_handle: bool,
    }

    impl ShapeGizmoTrait for TestShapeGizmo {
        fn for_each_handle(&self, func: &mut dyn FnMut(Handle<Sprite>)) {
            func(self.handle);
        }

        fn handle_local_position(
            &self,
            _handle: Handle<Sprite>,
            _collider: Handle<Node>,
            _scene: &Scene,
        ) -> Option<Vector3<f32>> {
            None
        }

        fn value_by_handle(
            &self,
            _handle: Handle<Sprite>,
            _collider: Handle<Node>,
            _scene: &Scene,
        ) -> Option<ShapeHandleValue> {
            None
        }

        fn set_value_by_handle(
            &self,
            _handle: Handle<Sprite>,
            _value: ShapeHandleValue,
            _collider: Handle<Node>,
            _scene: &mut Scene,
        ) {
        }

        fn is_vector_handle(&self, handle: Handle<Sprite>) -> bool {
            self.vector_handle && handle == self.handle
        }
    }

    fn make_mode(
        scene: &mut Scene,
        vector_handle: bool,
    ) -> (ColliderShapeInteractionMode, Handle<Pivot>, Handle<Sprite>) {
        let root = PivotBuilder::new(BaseBuilder::new()).build(&mut scene.graph);
        let sprite = SpriteBuilder::new(BaseBuilder::new()).build(&mut scene.graph);
        let move_gizmo = MoveGizmo::new_in_graph(root, &mut scene.graph);
        let move_origin = move_gizmo.origin;
        let (sender, _receiver) = channel();
        let mode = ColliderShapeInteractionMode {
            collider: Handle::NONE,
            shape_gizmo: Box::new(TestShapeGizmo {
                handle: sprite,
                vector_handle,
            }),
            move_gizmo,
            drag_context: None,
            selected_handle: sprite,
            message_sender: MessageSender(sender),
        };
        (mode, move_origin, sprite)
    }

    #[test]
    fn destroy_removes_both_shape_and_move_gizmos() {
        let mut scene = Scene::new();
        let (mode, move_origin, sprite) = make_mode(&mut scene, true);
        assert!(scene.graph.is_valid_handle(move_origin));
        assert!(scene.graph.is_valid_handle(sprite));

        mode.destroy(&mut scene);

        assert!(!scene.graph.is_valid_handle(move_origin));
        assert!(!scene.graph.is_valid_handle(sprite));
    }

    #[test]
    fn set_scene_visibility_hides_move_gizmo_on_deactivate() {
        let mut scene = Scene::new();
        let (mut mode, move_origin, _sprite) = make_mode(&mut scene, true);

        mode.set_scene_visibility(&mut scene, true);
        assert!(scene.graph[move_origin].visibility());

        mode.set_scene_visibility(&mut scene, false);
        assert!(!scene.graph[move_origin].visibility());
    }

    #[test]
    fn set_scene_visibility_keeps_move_gizmo_hidden_without_vector_handle() {
        let mut scene = Scene::new();
        let (mut mode, move_origin, _sprite) = make_mode(&mut scene, false);

        mode.set_scene_visibility(&mut scene, true);
        assert!(!scene.graph[move_origin].visibility());
    }
}
