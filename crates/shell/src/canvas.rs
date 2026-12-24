//! Draws the browser's own parts, and lets them move when they answer someone.
//!
//! This is what `egui_glow::EguiGlow` does, but it still knows its last picture. So a movement needs
//! no memory while nothing moves, and its steps need no new layout.

use std::sync::Arc;
use std::time::Instant;

use egui::{
    ClippedPrimitive, Context, FullOutput, Rect, TexturesDelta, Ui, ViewportId, ViewportInfo,
};
use egui_glow::{Painter, glow};
use winit::event::WindowEvent;
use winit::event_loop::ActiveEventLoop;
use winit::window::Window;

use crate::dissolve::Dissolve;
use crate::motion::Motion;

pub struct Canvas {
    pub egui_ctx: Context,
    pub egui_winit: egui_winit::State,
    pub motion: Motion,
    painter: Painter,
    viewport: ViewportInfo,
    dissolve: Option<Dissolve>,
    /// What is in the window now, without what moves over it.
    picture: Vec<ClippedPrimitive>,
    scale: f32,
    /// What the next picture is made of.
    output: Option<(Vec<egui::epaint::ClippedShape>, f32)>,
    textures: TexturesDelta,
    /// Where the next letter goes in the field that someone types in.
    caret: Option<Rect>,
    /// Whether the last picture is kept already, so that something can move away from it.
    is_kept: bool,
    last_step: Instant,
}

impl Canvas {
    pub fn new(event_loop: &ActiveEventLoop, gl: Arc<glow::Context>) -> Result<Self, String> {
        let painter =
            Painter::new(gl.clone(), "", None, false).map_err(|error| error.to_string())?;
        let egui_ctx = Context::default();
        let egui_winit = egui_winit::State::new(
            egui_ctx.clone(),
            ViewportId::ROOT,
            event_loop,
            None,
            event_loop.system_theme(),
            Some(painter.max_texture_side()),
        );
        Ok(Self {
            egui_ctx,
            egui_winit,
            motion: Motion::default(),
            painter,
            viewport: ViewportInfo::default(),
            dissolve: Dissolve::new(gl),
            picture: Vec::new(),
            scale: 1.0,
            output: None,
            textures: TexturesDelta::default(),
            caret: None,
            is_kept: false,
            last_step: Instant::now(),
        })
    }

    pub fn on_window_event(
        &mut self,
        window: &Window,
        event: &WindowEvent,
    ) -> egui_winit::EventResponse {
        self.egui_winit.on_window_event(window, event)
    }

    /// Lays everything out. [`Self::paint`] shows it.
    pub fn run(&mut self, window: &Window, show: impl FnMut(&mut Ui)) {
        let input = self.egui_winit.take_egui_input(window);
        let output = self.egui_ctx.run_ui(input, show);
        let FullOutput {
            platform_output,
            textures_delta,
            shapes,
            pixels_per_point,
            viewport_output,
        } = output;
        for (_, viewport) in viewport_output {
            let (ctx, info) = (&self.egui_ctx, &mut self.viewport);
            let mut others = Vec::new();
            egui_winit::process_viewport_commands(
                ctx,
                info,
                viewport.commands,
                window,
                &mut others,
            );
        }
        self.caret = platform_output.ime.map(|field| field.cursor_rect);
        self.egui_winit.handle_platform_output(window, platform_output);
        self.output = Some((shapes, pixels_per_point));
        self.textures.append(textures_delta);
    }

    /// Draws what [`Self::run`] laid out. `page` is where the page is, if there is one.
    pub fn paint(&mut self, window: &Window, page: Option<Rect>) {
        if self.motion.watch(&self.egui_ctx, self.caret, page) {
            self.keep(window);
        }
        for (id, changes) in self.textures.set.drain() {
            for change in changes {
                self.painter.set_texture(id, &change);
            }
        }
        if let Some((shapes, scale)) = self.output.take() {
            self.picture = self.egui_ctx.tessellate(shapes, scale);
            self.scale = scale;
        }
        self.draw(window, true);
        for id in self.textures.free.drain() {
            self.painter.free_texture(id);
        }
        self.is_kept = false;
    }

    /// Draws the same once more, with the next step of what moves.
    pub fn paint_again(&mut self, window: &Window) {
        self.draw(window, true);
    }

    /// `begins` says whether what is new begins to move with this picture.
    fn draw(&mut self, window: &Window, begins: bool) {
        let size: [u32; 2] = window.inner_size().into();
        self.painter.paint_primitives(size, self.scale, &self.picture);
        self.last_step = Instant::now();
        let steps = self.motion.steps(self.last_step, begins);
        let Some(dissolve) = &mut self.dissolve else { return self.motion.stop() };
        if steps.is_empty() {
            dissolve.forget();
        } else {
            dissolve.show(size, self.scale, &steps);
        }
    }

    /// Keeps the picture that is in the window, before something changes that moves then. The window
    /// has to be drawn again after this.
    pub fn keep(&mut self, window: &Window) {
        if self.dissolve.is_none() || std::mem::replace(&mut self.is_kept, true) {
            return;
        }
        self.draw(window, false);
        if let Some(dissolve) = &mut self.dissolve {
            dissolve.keep(window.inner_size().into());
        }
    }

    /// When the next step of what moves is due.
    pub fn next_step(&self) -> Option<Instant> {
        self.motion.next(self.last_step)
    }

    /// Call this before the window goes.
    pub fn destroy(&mut self) {
        if let Some(dissolve) = &mut self.dissolve {
            dissolve.destroy();
        }
        self.painter.destroy();
    }
}
