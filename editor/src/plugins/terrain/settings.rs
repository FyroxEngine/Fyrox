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

use crate::settings::Settings;
use fyrox::{
    core::{reflect::prelude::*, visitor::prelude::*},
    gui::{key::HotKey, message::KeyCode},
    scene::terrain::Brush,
};

#[derive(Visit, Reflect, PartialEq, Clone, Debug)]
#[reflect(type_uuid = "84b05c03-a0f2-4713-b42c-95f009699c6a")]
pub struct TerrainSettings {
    pub brush: Brush,
    pub enable_hotkey: HotKey,
}

impl Default for TerrainSettings {
    fn default() -> Self {
        Self {
            brush: Default::default(),
            enable_hotkey: HotKey::from_key_code(KeyCode::Digit6),
        }
    }
}

pub trait TerrainSettingsExtension {
    fn set_terrain_setting<F: FnOnce(&mut TerrainSettings)>(&mut self, func: F);
}

impl TerrainSettingsExtension for Settings {
    fn set_terrain_setting<F: FnOnce(&mut TerrainSettings)>(&mut self, func: F) {
        func(self.modify().of_plugin_mut::<TerrainSettings>());
    }
}
