//! Shared headless workspace harness for native-layout and keyboard tests.
use crate::{
    command_adapter::UiAction,
    controls::Controls,
    input_locale::contract::{fixture, key},
    workspace::{Layout, center_slot, studio},
};
use egui::{Event, FullOutput, Key, Modifiers, PointerButton, Pos2, Rect};
use texelith_core::{CommandRequest, Extent, NodeId, WorkspaceMode};

use super::{TempDir, photo_controls, unique_temp_dir};

pub(crate) struct Studio {
    pub(crate) controls: Controls,
    pub(crate) context: egui::Context,
    pub(crate) bounds: Rect,
    ergonomics: bool,
    _fixture: TempDir,
}

impl Studio {
    pub(crate) fn new_mix(size: [f32; 2], scale: f32) -> Self {
        let mut studio = Self::new(size, scale);
        studio.start_mix();
        studio
    }

    pub(crate) fn start_mix(&mut self) {
        self.controls
            .start_mix(Some(crate::library::SOLIDS[0].1), 2048);
        self.settle();
    }

    pub(crate) fn new(size: [f32; 2], scale: f32) -> Self {
        let mut controls = photo_controls(11, Extent::new(64, 64).unwrap()).unwrap();
        let fixture = unique_temp_dir("workspace-studio");
        controls.export_options_mut().destination = fixture.join("material");
        let context = egui::Context::default();
        studio::theme(&context);
        context.all_styles_mut(|style| style.animation_time = 0.);
        context.set_pixels_per_point(scale);
        let mut studio = Self {
            controls,
            context,
            bounds: Rect::from_min_size(Pos2::ZERO, egui::Vec2::from(size) / scale),
            ergonomics: false,
            _fixture: fixture,
        };
        studio.settle();
        studio
    }

    pub(crate) fn ergonomics() -> Self {
        let context = egui::Context::default();
        studio::theme(&context);
        let mut studio = Self {
            controls: fixture().unwrap(),
            context,
            bounds: Rect::from_min_size(Pos2::ZERO, egui::vec2(1440., 900.)),
            ergonomics: true,
            _fixture: unique_temp_dir("workspace-ergonomics"),
        };
        studio.settle();
        studio
    }

    pub(crate) fn frame(&mut self, events: Vec<Event>) -> FullOutput {
        self.draw(events, |_| {})
    }

    pub(crate) fn draw(
        &mut self,
        events: Vec<Event>,
        mut extra: impl FnMut(&mut egui::Ui),
    ) -> FullOutput {
        let control = &mut self.controls;
        let mut output = self.context.run_ui(
            egui::RawInput {
                focused: true,
                screen_rect: Some(self.bounds),
                events,
                ..Default::default()
            },
            |root| {
                control.show(root);
                if self.ergonomics {
                    control.show_workspace_center(root, |_| {});
                    extra(root);
                    return;
                }
                let center = center_slot(root, |ui| {
                    if control.start_screen {
                        control.show_start_screen(ui);
                        return;
                    }
                    if control.pack_active() {
                        control.show_pack_center(ui);
                        return;
                    }
                    if control.atlas_canvas(ui) {
                        return;
                    }
                    control.viewport_controls(ui);
                    ui.allocate_space(ui.available_size());
                });
                control.workspace.layout.center = Some(center.response.rect);
            },
        );
        output.textures_delta.clear();
        output
    }

    pub(crate) fn settle(&mut self) -> FullOutput {
        for _ in 0..if self.ergonomics { 2 } else { 3 } {
            self.frame(Vec::new());
        }
        self.frame(Vec::new())
    }

    pub(crate) fn click(&mut self, pos: Pos2) {
        self.frame(vec![Event::PointerMoved(pos)]);
        self.press(pos, true);
        self.press(pos, false);
    }

    pub(crate) fn secondary_click(&mut self, pos: Pos2) {
        self.frame(vec![Event::PointerMoved(pos)]);
        for pressed in [true, false] {
            self.frame(vec![
                Event::PointerMoved(pos),
                Event::PointerButton {
                    pos,
                    button: PointerButton::Secondary,
                    pressed,
                    modifiers: Modifiers::NONE,
                },
            ]);
        }
    }

    /// Accept the open New Mix dialog with its defaults (Enter).
    pub(crate) fn confirm_new_mix(&mut self) {
        self.settle();
        assert!(self.controls.input.new_mix.is_some(), "New Mix dialog");
        self.key(Key::Enter, Modifiers::NONE);
        self.settle();
    }

    pub(crate) fn press(&mut self, pos: Pos2, pressed: bool) -> FullOutput {
        self.frame(vec![
            Event::PointerMoved(pos),
            Event::PointerButton {
                pos,
                button: PointerButton::Primary,
                pressed,
                modifiers: Modifiers::NONE,
            },
        ])
    }

    pub(crate) fn key(&mut self, key_code: Key, modifiers: Modifiers) -> FullOutput {
        if self.ergonomics {
            let event = key(key_code, modifiers);
            let mut release = event.clone();
            if let Event::Key { pressed, .. } = &mut release {
                *pressed = false;
            }
            return self.frame(vec![event, release]);
        }
        let mut output = FullOutput::default();
        for pressed in [true, false] {
            output = self.frame(vec![Event::Key {
                key: key_code,
                physical_key: None,
                pressed,
                repeat: false,
                modifiers,
            }]);
        }
        output
    }

    pub(crate) fn open_property_section(&mut self, index: usize) {
        self.settle();
        let (section, open) = self.layout().property_sections[index].expect("property section");
        if !open {
            self.scroll_property_into_view(section);
            let section = self.layout().property_sections[index].unwrap().0;
            self.click(section.center());
            self.settle();
            assert!(self.layout().property_sections[index].unwrap().1);
        }
    }

    pub(crate) fn scroll_property_into_view(&mut self, rect: Rect) {
        let Some(panel) = self.layout().mix_panel.or(self.layout().layer_list_area) else {
            return;
        };
        if !panel.y_range().contains(rect.center().y) {
            self.frame(vec![
                Event::PointerMoved(panel.center()),
                Event::MouseWheel {
                    unit: egui::MouseWheelUnit::Point,
                    phase: egui::TouchPhase::Move,
                    source: egui::MouseWheelSource::Unknown,
                    delta: egui::vec2(0., panel.center().y - rect.center().y),
                    modifiers: Modifiers::NONE,
                },
            ]);
            self.settle();
        }
    }

    pub(crate) fn layout(&self) -> &Layout {
        self.controls.workspace_layout()
    }

    pub(crate) fn mode(&mut self, mode: WorkspaceMode) {
        self.controls
            .action(UiAction::Request(CommandRequest::SetWorkspace { mode }));
    }

    pub(crate) fn add_layer(&mut self) -> NodeId {
        self.controls.add_paint_layer();
        self.controls.session.view_state().selected_layer.unwrap()
    }
}
