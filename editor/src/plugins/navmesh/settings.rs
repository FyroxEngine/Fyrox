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

use crate::fyrox::core::{reflect::prelude::*, visitor::prelude::*};
use fyrox::core::color::Color;
use fyrox::gui::key::HotKey;
use fyrox::gui::message::KeyCode;

#[derive(Visit, PartialEq, Clone, Debug, Reflect)]
#[reflect(type_uuid = "e2432bfe-3204-48e3-9cab-607443246e10")]
#[visit(optional)]
pub struct NavmeshSettings {
    /// Show all navigational meshes in scene. With this function turned off, only currently edited
    /// navmesh will be shown.
    pub draw_all: bool,

    /// Radius of a nav mesh vertex.
    pub vertex_radius: f32,

    pub active_color: Color,

    pub selection_color: Color,

    pub inactive_color: Color,

    pub enable_hotkey: HotKey,
}

impl Default for NavmeshSettings {
    fn default() -> Self {
        Self {
            draw_all: true,
            vertex_radius: 0.2,
            active_color: Color::opaque(0, 255, 0),
            selection_color: Color::opaque(255, 0, 0),
            inactive_color: Color::opaque(0, 180, 0),
            enable_hotkey: HotKey::from_key_code(KeyCode::Digit5),
        }
    }
}
