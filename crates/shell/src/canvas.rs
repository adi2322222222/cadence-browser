//! Draws the browser's own parts, and lets them move when they answer someone.
//!
//! This is what `egui_glow::EguiGlow` does, but it still knows its last picture. So a movement needs
//! no memory while nothing moves, and its steps need no new layout. And only the parts of the window
//! that look different after a layout are drawn again. Without a graphics card, the processor has to
//! paint every pixel, so that is most of the work.

use std::sync::Arc;
use std::time::Instant;

use egui::{
    ClippedPrimitive, Context, Event, FullOutput, Pos2, Rect, TextureId, TexturesDelta, Ui,
    ViewportId, ViewportInfo, pos2, vec2,
};
use egui_glow::{Painter, glow};
use winit::event::WindowEvent;
use winit::event_loop::ActiveEventLoop;
use winit::window::Window;

use crate::changes::{self, Parts};
use crate::dissolve::{self, Dissolve};
use crate::motion::{Motion, Step};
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
    /// What doesn't look like that yet.
    old: Parts,
    /// Where something moved over it in the last picture.
    moved: Parts,
    /// What was drawn since the window showed a picture the last time.
    drawn: Parts,
    /// Whether everything that was drawn before is still there. Otherwise, a part isn't enough.
    is_whole: bool,
    /// Whether to compare every part with a picture that is drawn from the beginning.
    pub checks: bool,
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
            old: Parts::everything(),
            moved: Parts::default(),
            drawn: Parts::default(),
            is_whole: false,
            checks: false,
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

    /// The window may have lost its picture, or has another size.
    pub fn lose_picture(&mut self) {
        self.old = Parts::everything();
    }

    /// Call this before drawing. `is_there` says whether the last picture is still in the window
    /// that is drawn now.
    pub fn begin(&mut self, is_there: bool) {
        self.is_whole &= is_there;
    }

    /// Draws what [`Self::run`] laid out, as far as the window doesn't show it already. Returns
    /// whether it drew something. `page` is where the page is, if there is one, and `is_page_new`
    /// says whether it looks different.
    pub fn paint(&mut self, window: &Window, page: Option<Rect>, is_page_new: bool) -> bool {
        if self.motion.watch(&self.egui_ctx, self.caret, page) {
            let mut parts = Parts::default();
            self.motion.parts().for_each(|part| parts.add(part * self.scale));
            self.keep_parts(window, &parts);
        }
        if let Some((shapes, scale)) = self.output.take() {
            let picture = self.egui_ctx.tessellate(shapes, scale);
            if self.scale == scale {
                changes::find(&mut self.old, &self.picture, &picture, scale);
            } else {
                self.lose_picture();
            }
            (self.picture, self.scale) = (picture, scale);
        }
        for (id, changes) in self.textures.set.drain() {
            // New letters go beside the others, which stay as they are.
            let is_more = id == TextureId::default() && changes.iter().all(|new| new.pos.is_some());
            if !is_more {
                let parts = changes::made_of(&self.picture, id);
                parts.for_each(|part| self.old.add(part * self.scale));
            }
            for change in changes {
                self.painter.set_texture(id, &change);
            }
        }
        let draws = self.paint_again(window, is_page_new);
        for id in self.textures.free.drain() {
            self.painter.free_texture(id);
        }
        self.is_kept = false;
        draws
    }

    /// Draws the next step of what moves and the next picture of the page. Everything else stays
    /// as it is. Returns whether it drew something.
    pub fn paint_again(&mut self, window: &Window, is_page_new: bool) -> bool {
        if is_page_new {
            changes::page(&self.picture).for_each(|part| self.old.add(part * self.scale));
        }
        let draws = !self.old.is_empty() || !self.moved.is_empty() || self.motion.is_moving();
        if draws {
            self.draw(window, true);
        }
        draws
    }

    /// Draws every part that looks different. `begins` says whether what is new begins to move with
    /// this picture.
    fn draw(&mut self, window: &Window, begins: bool) {
        let size: [u32; 2] = window.inner_size().into();
        self.last_step = Instant::now();
        if self.dissolve.is_none() {
            self.motion.stop();
        }
        let steps = self.motion.steps(self.last_step, begins);
        // What moved needs its next step, or to be without one.
        self.old.add_all(&std::mem::take(&mut self.moved));
        let parts = steps.iter().flat_map(Step::parts);
        parts.for_each(|part| self.moved.add(part * self.scale));
        self.old.add_all(&self.moved);
        if !std::mem::replace(&mut self.is_whole, true) {
            self.lose_picture();
        }
        let old = std::mem::take(&mut self.old);
        self.draw_parts(size, &old, &steps);
        if self.checks && old != Parts::everything() {
            let drawn = dissolve::pixels(self.painter.gl(), size);
            self.draw_parts(size, &Parts::everything(), &steps);
            check(&drawn, &dissolve::pixels(self.painter.gl(), size), size);
        }
        self.drawn.add_all(&old);
        if let Some(dissolve) = self.dissolve.as_mut().filter(|_| steps.is_empty()) {
            dissolve.forget();
        }
    }

    fn draw_parts(&mut self, size: [u32; 2], parts: &Parts, steps: &[Step]) {
        let everything = everything(size);
        for part in parts.within(everything) {
            if part == everything {
                self.painter.paint_primitives(size, self.scale, &self.picture);
                continue;
            }
            let part = part / self.scale;
            for shape in &mut self.picture {
                if !changes::bounds(shape).intersect(part).is_positive() {
                    continue;
                }
                let clip = shape.clip_rect;
                shape.clip_rect = clip.intersect(part);
                self.painter.paint_primitives(size, self.scale, std::slice::from_ref(shape));
                shape.clip_rect = clip;
            }
        }
        if let Some(dissolve) = self.dissolve.as_ref().filter(|_| !steps.is_empty()) {
            dissolve.show(size, self.scale, steps);
        }
    }

    /// The part of the window that was drawn since the last call, as the numbers that
    /// [`WindowSurface::present`](hedgewren_engine::WindowSurface::present) takes. It is nothing if
    /// that is everything.
    pub fn take_drawn(&mut self, window: &Window) -> Option<[i32; 4]> {
        let size: [u32; 2] = window.inner_size().into();
        let everything = everything(size);
        let parts = std::mem::take(&mut self.drawn).within(everything);
        let part = parts.into_iter().reduce(Rect::union)?;
        let bottom = everything.bottom() - part.bottom();
        (part != everything)
            .then(|| [part.left(), bottom, part.width(), part.height()].map(|length| length as i32))
    }

    /// Keeps the picture that is in the window, before something changes that moves then. The window
    /// has to be drawn again after this.
    pub fn keep(&mut self, window: &Window) {
        self.keep_parts(window, &Parts::everything());
    }

    fn keep_parts(&mut self, window: &Window, parts: &Parts) {
        if self.dissolve.is_none() || std::mem::replace(&mut self.is_kept, true) {
            return;
        }
        if !self.is_whole || !self.old.is_empty() {
            self.draw(window, false);
        }
        if let Some(dissolve) = &mut self.dissolve {
            let size = window.inner_size().into();
            dissolve.keep(size, &parts.within(everything(size)));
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

fn everything(size: [u32; 2]) -> Rect {
    Rect::from_min_size(Pos2::ZERO, vec2(size[0] as f32, size[1] as f32))
}

/// Says where two pictures of the window are different. Tests look for that.
fn check(drawn: &[[u8; 4]], right: &[[u8; 4]], size: [u32; 2]) {
    let mut wrong = Rect::NOTHING;
    let width = size[0] as usize;
    for (index, _) in drawn.iter().zip(right).enumerate().filter(|(_, (one, other))| one != other) {
        // The lowest row comes first.
        let row = size[1] as usize - 1 - index / width;
        wrong.extend_with(pos2((index % width) as f32, row as f32));
    }
    if wrong != Rect::NOTHING {
        eprintln!("hedgewren: old picture at {wrong:?}");
    }
}
