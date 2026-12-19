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

use crate::fyrox::{
    core::visitor::prelude::*,
    core::{algebra::Vector2, reflect::prelude::*},
    gui::dock::config::DockingManagerLayoutDescriptor,
};
use fyrox::gui::dock::config::TileDescriptor;

#[derive(Visit, PartialEq, Debug, Clone, Reflect)]
#[reflect(type_uuid = "80cc6a63-e128-4a74-8c79-987ee5fee6e2")]
pub struct WindowsSettings {
    pub window_position: Vector2<f32>,
    pub window_size: Vector2<f32>,
    pub window_maximized: bool,
    #[reflect(hidden)]
    pub layout: DockingManagerLayoutDescriptor,
}

impl WindowsSettings {
    pub const WORLD_VIEWER_TILE: &'static str = "WorldViewerWindow";
    pub const SCENE_VIEWER_TILE: &'static str = "SceneViewerWindow";
    pub const INSPECTOR_TILE: &'static str = "InspectorWindow";
    pub const ASSET_BROWSER_TILE: &'static str = "AssetBrowserWindow";
    pub const COMMAND_STACK_TILE: &'static str = "CommandStackWindow";
    pub const LOG_TILE: &'static str = "LogWindow";
    pub const AUDIO_TILE: &'static str = "AudioWindow";

    pub fn default_layout() -> DockingManagerLayoutDescriptor {
        DockingManagerLayoutDescriptor {
            floating_windows: vec![],
            root_tile_descriptor: Some(TileDescriptor::new_vertical_tiles(
                0.75,
                TileDescriptor::new_horizontal_tiles(
                    0.25,
                    TileDescriptor::new_window(Self::WORLD_VIEWER_TILE),
                    TileDescriptor::new_horizontal_tiles(
                        0.66,
                        TileDescriptor::new_window(Self::SCENE_VIEWER_TILE),
                        TileDescriptor::new_window(Self::INSPECTOR_TILE),
                    ),
                ),
                TileDescriptor::new_horizontal_tiles(
                    0.66,
                    TileDescriptor::new_horizontal_tiles(
                        0.8,
                        TileDescriptor::new_window(Self::ASSET_BROWSER_TILE),
                        TileDescriptor::new_window(Self::COMMAND_STACK_TILE),
                    ),
                    TileDescriptor::new_horizontal_tiles(
                        0.5,
                        TileDescriptor::new_window(Self::LOG_TILE),
                        TileDescriptor::new_window(Self::AUDIO_TILE),
                    ),
                ),
            )),
        }
    }
}

impl Default for WindowsSettings {
    fn default() -> Self {
        Self {
            window_position: Vector2::new(0.0, 0.0),
            window_size: Vector2::new(1024.0, 768.0),
            window_maximized: true,
            layout: Self::default_layout(),
        }
    }
}
