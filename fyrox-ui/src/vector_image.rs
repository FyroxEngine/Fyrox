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

//! Vector image is used to create images, that consists from a fixed set of basic primitives, such as lines,
//! triangles, rectangles, etc. It could be used to create simple images that can be infinitely scaled without
//! aliasing issues. See [`VectorImage`] docs for more info and usage examples.

#![warn(missing_docs)]

use crate::{
    BuildContext, Control, UiNode, UserInterface,
    core::{
        algebra::Vector2, color::Color, math::Rect, math::Vector2Ext, pool::Handle,
        reflect::prelude::*, visitor::prelude::*,
    },
    draw::{CommandTexture, Draw, DrawingContext},
    message::UiMessage,
    widget::{Widget, WidgetBuilder},
};

use fyrox_core::variable::InheritableVariable;
use fyrox_graph::constructor::{ConstructorProvider, GraphNodeConstructor};
use strum_macros::{AsRefStr, EnumString, VariantNames};

/// Coordinate system for vector primitives.
#[derive(Clone, Debug, PartialEq, Default, Visit, Reflect, AsRefStr, EnumString, VariantNames)]
#[reflect(type_uuid = "62c38a81-fdc9-42b1-8622-28efabf6852a")]
pub enum Coordinates {
    /// Absolute coordinates in screen units.
    #[default]
    Absolute,
    /// Relative coordinates in fractions of the size of the parent widget.
    Relative,
}

/// Primitive is the simplest shape, that consists of one or multiple lines of the same thickness.
#[derive(Clone, Debug, PartialEq, Visit, Reflect, AsRefStr, EnumString, VariantNames)]
#[reflect(type_uuid = "766be1b3-6d1c-4466-bcf3-7093017c9e31")]
#[visit(optional)]
pub enum Primitive {
    /// Solid triangle primitive.
    Triangle {
        /// Points of the triangle in local coordinates.
        points: [Vector2<f32>; 3],
    },
    /// A line of fixed thickness between two points.
    Line {
        /// Beginning of the line in local coordinates.
        begin: Vector2<f32>,
        /// End of the line in local coordinates.
        end: Vector2<f32>,
        /// Thickness of the line in absolute units.
        thickness: f32,
    },
    /// Solid circle primitive.
    Circle {
        /// Center of the circle in local coordinates.
        center: Vector2<f32>,
        /// Radius of the circle in absolute units.
        radius: f32,
        /// Amount of segments that is used to approximate the circle using triangles. The higher the value, the smoother the
        /// circle and vice versa.
        segments: usize,
    },
    /// Solid circle primitive.
    WireCircle {
        /// Center of the circle in local coordinates.
        center: Vector2<f32>,
        /// Radius of the circle in absolute units.
        radius: f32,
        /// Thickness of the circle.
        thickness: f32,
        /// Amount of segments that is used to approximate the circle using triangles. The higher the value, the smoother the
        /// circle and vice versa.
        segments: usize,
    },
    /// Wireframe rectangle primitive.
    Rectangle {
        /// Rectangle bounds in local coordinates.
        rect: Rect<f32>,
        /// Thickness of the lines on the rectangle in absolute units.
        thickness: f32,
    },
    /// Solid rectangle primitive.
    RectangleFilled {
        /// Rectangle bounds in local coordinates.
        rect: Rect<f32>,
    },
}

impl Default for Primitive {
    fn default() -> Self {
        Self::Line {
            begin: Default::default(),
            end: Default::default(),
            thickness: 0.0,
        }
    }
}

fn line_thickness_vector(a: Vector2<f32>, b: Vector2<f32>, thickness: f32) -> Vector2<f32> {
    if let Some(dir) = (b - a).try_normalize(f32::EPSILON) {
        Vector2::new(dir.y, -dir.x).scale(thickness * 0.5)
    } else {
        Vector2::default()
    }
}

impl Primitive {
    /// Returns current bounds of the primitive as `min, max` tuple.
    pub fn bounds(&self) -> (Vector2<f32>, Vector2<f32>) {
        match self {
            Primitive::Triangle { points } => {
                let min = points[0]
                    .per_component_min(&points[1])
                    .per_component_min(&points[2]);
                let max = points[0]
                    .per_component_max(&points[1])
                    .per_component_max(&points[2]);
                (min, max)
            }
            Primitive::Line {
                begin,
                end,
                thickness,
            } => {
                let tv = line_thickness_vector(*begin, *end, *thickness);
                let mut min = begin + tv;
                let mut max = min;
                for v in &[begin - tv, end + tv, end - tv] {
                    min = min.per_component_min(v);
                    max = max.per_component_max(v);
                }
                (min, max)
            }
            Primitive::Circle { radius, center, .. }
            | Primitive::WireCircle { radius, center, .. } => {
                let radius = Vector2::new(*radius, *radius);
                (center - radius, center + radius)
            }
            Primitive::Rectangle { rect, .. } | Primitive::RectangleFilled { rect } => {
                (rect.left_top_corner(), rect.right_bottom_corner())
            }
        }
    }
}

/// Vector image is used to create images, that consists from a fixed set of basic primitives, such as lines,
/// triangles, rectangles, etc. It could be used to create simple images that can be infinitely scaled without
/// aliasing issues.
///
/// ## Examples
///
/// The following example creates a cross shape with given size and thickness:
///
/// ```rust
/// # use fyrox_ui::{
/// #     core::{algebra::Vector2, pool::Handle},
/// #     vector_image::{Primitive, VectorImageBuilder},
/// #     widget::WidgetBuilder,
/// #     BuildContext, UiNode,
/// # };
/// # use fyrox_ui::style::resource::StyleResourceExt;
/// # use fyrox_ui::style::Style;
/// # use fyrox_ui::vector_image::VectorImage;
/// #
/// fn make_cross_vector_image(
///     ctx: &mut BuildContext,
///     size: f32,
///     thickness: f32,
/// ) -> Handle<VectorImage> {
///     VectorImageBuilder::new(
///         WidgetBuilder::new()
///             // The color of the image is defined by the foreground brush of the base widget.
///             .with_foreground(ctx.style.property(Style::BRUSH_BRIGHT)),
///     )
///     .with_primitives(vec![
///         Primitive::Line {
///             begin: Vector2::new(0.0, 0.0),
///             end: Vector2::new(size, size),
///             thickness,
///         },
///         Primitive::Line {
///             begin: Vector2::new(size, 0.0),
///             end: Vector2::new(0.0, size),
///             thickness,
///         },
///     ])
///     .build(ctx)
/// }
/// ```
///
/// Keep in mind that all primitives located in local coordinates. The color of the vector image can be changed by
/// setting a new foreground brush.
#[derive(Default, Clone, Visit, PartialEq, Reflect, Debug)]
#[reflect(
    derived_type = "UiNode",
    type_uuid = "7e535b65-0178-414e-b310-e208afc0eeb5"
)]
pub struct VectorImage {
    /// Base widget of the image.
    pub widget: Widget,
    /// The current set of primitives that will be drawn.
    pub primitives: InheritableVariable<Vec<Primitive>>,
    /// Coordinate system for the primitives.
    coordinates: InheritableVariable<Coordinates>,
}

impl VectorImage {
    fn map_point(&self, coords: Vector2<f32>) -> Vector2<f32> {
        match *self.coordinates {
            Coordinates::Absolute => coords,
            Coordinates::Relative => {
                let bounds = self.bounding_rect();
                // Local bounding box has its left-top corner always at zero, so we don't
                // need to do +bounds.position.x/y here.
                Vector2::new(bounds.size.x * coords.x, bounds.size.y * coords.y)
            }
        }
    }

    fn map_rect(&self, rect: &Rect<f32>) -> Rect<f32> {
        Rect::from_points(
            self.map_point(rect.left_top_corner()),
            self.map_point(rect.right_bottom_corner()),
        )
    }
}

impl ConstructorProvider<UiNode, UserInterface> for VectorImage {
    fn constructor() -> GraphNodeConstructor<UiNode, UserInterface> {
        GraphNodeConstructor::new::<Self>()
            .with_variant("Vector Image", |ui| {
                VectorImageBuilder::new(WidgetBuilder::new())
                    .build(&mut ui.build_ctx())
                    .to_base()
                    .into()
            })
            .with_group("Visual")
    }
}

crate::define_widget_deref!(VectorImage);

impl Control for VectorImage {
    fn measure_override(&self, _ui: &UserInterface, available_size: Vector2<f32>) -> Vector2<f32> {
        if self.primitives.is_empty() {
            Default::default()
        } else {
            match *self.coordinates {
                Coordinates::Absolute => {
                    let mut max = Vector2::new(-f32::MAX, -f32::MAX);
                    let mut min = Vector2::new(f32::MAX, f32::MAX);

                    for primitive in self.primitives.iter() {
                        let (pmin, pmax) = primitive.bounds();
                        min = min.per_component_min(&pmin);
                        max = max.per_component_max(&pmax);
                    }

                    max - min
                }
                Coordinates::Relative => available_size,
            }
        }
    }

    fn draw(&self, drawing_context: &mut DrawingContext) {
        for primitive in self.primitives.iter() {
            match primitive {
                Primitive::Triangle { points } => {
                    let pts = [
                        self.map_point(points[0]),
                        self.map_point(points[1]),
                        self.map_point(points[2]),
                    ];

                    drawing_context.push_triangle_filled(pts);
                }
                Primitive::Line {
                    begin,
                    end,
                    thickness,
                } => {
                    drawing_context.push_line(
                        self.map_point(*begin),
                        self.map_point(*end),
                        *thickness,
                    );
                }
                Primitive::Circle {
                    center,
                    radius,
                    segments,
                } => drawing_context.push_circle_filled(
                    self.map_point(*center),
                    *radius,
                    *segments,
                    Color::WHITE,
                ),
                Primitive::WireCircle {
                    center,
                    radius,
                    thickness,
                    segments,
                } => drawing_context.push_circle(
                    self.map_point(*center),
                    *radius,
                    *segments,
                    *thickness,
                ),
                Primitive::RectangleFilled { rect } => {
                    drawing_context.push_rect_filled(&self.map_rect(rect), None)
                }
                Primitive::Rectangle { rect, thickness } => {
                    drawing_context.push_rect(&self.map_rect(rect), *thickness)
                }
            }
        }
        drawing_context.commit(
            self.clip_bounds(),
            self.widget.foreground(),
            CommandTexture::None,
            &self.material,
            None,
        );
    }

    fn handle_routed_message(&mut self, ui: &mut UserInterface, message: &mut UiMessage) {
        self.widget.handle_routed_message(ui, message);
    }
}

/// Vector image builder creates [`VectorImage`] instances and adds them to the user interface.
pub struct VectorImageBuilder {
    widget_builder: WidgetBuilder,
    primitives: Vec<Primitive>,
    coordinates: Coordinates,
}

impl VectorImageBuilder {
    /// Creates new vector image builder.
    pub fn new(widget_builder: WidgetBuilder) -> Self {
        Self {
            widget_builder,
            primitives: Default::default(),
            coordinates: Default::default(),
        }
    }

    /// Sets the desired set of primitives.
    pub fn with_primitives(mut self, primitives: Vec<Primitive>) -> Self {
        self.primitives = primitives;
        self
    }

    /// Builds the vector image widget.
    pub fn build_vector_image(self, ctx: &BuildContext) -> VectorImage {
        VectorImage {
            widget: self.widget_builder.build(ctx),
            primitives: self.primitives.into(),
            coordinates: self.coordinates.into(),
        }
    }

    /// Builds the vector image widget.
    pub fn build_node(self, ctx: &BuildContext) -> UiNode {
        UiNode::new(self.build_vector_image(ctx))
    }

    /// Finishes vector image building and adds it to the user interface.
    pub fn build(self, ctx: &mut BuildContext) -> Handle<VectorImage> {
        ctx.add(self.build_vector_image(ctx))
    }
}

#[cfg(test)]
mod test {
    use crate::vector_image::VectorImageBuilder;
    use crate::{test::test_widget_deletion, widget::WidgetBuilder};

    #[test]
    fn test_deletion() {
        test_widget_deletion(|ctx| VectorImageBuilder::new(WidgetBuilder::new()).build(ctx));
    }
}
