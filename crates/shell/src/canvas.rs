//! Draws the browser's own parts, and lets them move when they answer someone.
//!
//! This is what `egui_glow::EguiGlow` does, but it still knows its last picture. So a movement needs
//! no memory while nothing moves, and its steps need no new layout. And if everything still looks the
//! same after a layout, the window stays as it is.

use std::sync::Arc;
use std::time::Instant;

use egui::epaint::Primitive;
use egui::{
    ClippedPrimitive, Context, Event, FullOutput, Pos2, Rect, TexturesDelta, Ui, ViewportId,
    ViewportInfo,
};
use egui_glow::{Painter, glow};
use winit::event::WindowEvent;
use winit::event_loop::ActiveEventLoop;
use winit::window::Window;

use crate::dissolve::Dissolve;
use crate::motion::Motion;
use crate::pointer::Pointer;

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
    /// Whether the window shows exactly that. It doesn't if something moves over it.
    is_shown: bool,
    pointer: Pointer,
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
            is_shown: false,
            pointer: Pointer::default(),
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

    /// Tells egui about a move of the pointer. It hears only of the last one in a row, because
    /// some mice send a thousand each second.
    pub fn pointer_moved(&mut self, window: &Window, event: &WindowEvent) {
        let _ = self.on_window_event(window, event);
        let events = &mut self.egui_winit.egui_input_mut().events;
        if let [.., Event::PointerMoved(_), Event::PointerMoved(_)] = events[..] {
            events.swap_remove(events.len() - 2);
        }
    }

    /// Lays everything out. [`Self::paint`] shows it.
    pub fn run(&mut self, window: &Window, show: impl FnMut(&mut Ui)) {
        let input = self.egui_winit.take_egui_input(window);
        let output = self.pointer.run(&self.egui_ctx, input, show);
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

    /// Whether the window looks the same if the pointer goes to `pos`, so that nobody has to lay it
    /// out for that.
    pub fn stays(&self, pos: Pos2) -> bool {
        self.pointer.stays(&self.egui_ctx, pos)
    }

    /// The window lost its picture, or has another size.
    pub fn lose_picture(&mut self) {
        self.is_shown = false;
    }

    /// Draws what [`Self::run`] laid out, unless it is what the window shows already. Returns whether
    /// it drew something. `page` is where the page is, if there is one, and `is_page_new` says
    /// whether it looks different.
    pub fn paint(&mut self, window: &Window, page: Option<Rect>, is_page_new: bool) -> bool {
        if self.motion.watch(&self.egui_ctx, self.caret, page) {
            self.keep(window);
        }
        self.is_shown &= !is_page_new && self.textures.set.is_empty();
        for (id, changes) in self.textures.set.drain() {
            for change in changes {
                self.painter.set_texture(id, &change);
            }
        }
        if let Some((shapes, scale)) = self.output.take() {
            let before =
                std::mem::replace(&mut self.picture, self.egui_ctx.tessellate(shapes, scale));
            self.is_shown &= self.scale == scale && looks_same(&before, &self.picture);
            self.scale = scale;
        }
        let draws = !self.is_shown || self.motion.is_moving();
        if draws {
            self.draw(window, true);
        }
        for id in self.textures.free.drain() {
            self.painter.free_texture(id);
        }
        self.is_kept = false;
        draws
    }

    /// Draws the same once more, with the next step of what moves and the next picture of the page.
    pub fn paint_again(&mut self, window: &Window) {
        self.draw(window, true);
    }

    /// `begins` says whether what is new begins to move with this picture.
    fn draw(&mut self, window: &Window, begins: bool) {
        let size: [u32; 2] = window.inner_size().into();
        self.painter.paint_primitives(size, self.scale, &self.picture);
        self.last_step = Instant::now();
        let steps = self.motion.steps(self.last_step, begins);
        self.is_shown = steps.is_empty() || self.dissolve.is_none();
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
        self.lose_picture();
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

/// Whether two pictures of the window look the same, apart from the page in them.
pub fn looks_same(one: &[ClippedPrimitive], other: &[ClippedPrimitive]) -> bool {
    one.len() == other.len()
        && one.iter().zip(other).all(|(one, other)| {
            one.clip_rect == other.clip_rect
                && match (&one.primitive, &other.primitive) {
                    (Primitive::Mesh(one), Primitive::Mesh(other)) => one == other,
                    (Primitive::Callback(one), Primitive::Callback(other)) => {
                        one.rect == other.rect
                    }
                    _ => false,
                }
        })
}
