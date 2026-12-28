//! Keeps the last picture of the window for as long as something moves, and lets it go dot by dot.
//!
//! The graphics card does all of it, so a movement costs the processor next to nothing.
#![expect(unsafe_code, reason = "all graphics commands are unsafe in glow")]

use std::sync::Arc;

use egui::Rect;
use egui_glow::ShaderVersion;
use egui_glow::glow::{self, HasContext, PixelPackData, PixelUnpackData};

use crate::dots;
use crate::look;
use crate::motion::Step;

/// How wide a wave of ink is, as a part of the way that it goes.
const WAVE: f32 = 0.5;

const VERTEX: &str = "
void main() {
    // One triangle that covers the whole window. The scissor cuts the area out of it.
    vec2 corner = vec2(float((gl_VertexID & 1) << 2), float((gl_VertexID & 2) << 1));
    gl_Position = vec4(corner - 1.0, 0.0, 1.0);
}";

/// The dots turn over in the order of `dots::threshold`, and later the further they are away from
/// where the movement begins.
const FRAGMENT: &str = "
uniform sampler2D before;
uniform float height;
uniform float dot_size;
uniform vec2 start;
uniform float reach;
uniform float part;
uniform vec4 spared;
uniform vec4 wave;
out vec4 color;

const float SOFT = 0.6;
const int ORDER[16] = int[16](0, 8, 2, 10, 12, 4, 14, 6, 3, 11, 1, 9, 15, 7, 13, 5);

void main() {
    vec2 place = vec2(gl_FragCoord.x, height - gl_FragCoord.y);
    if (all(greaterThan(place, spared.xy)) && all(lessThan(place, spared.zw))) discard;
    ivec2 cell = ivec2(place / dot_size);
    float threshold = (float(ORDER[(cell.y & 3) * 4 + (cell.x & 3)]) + 0.5) / 16.0;
    float way = distance((vec2(cell) + 0.5) * dot_size, start) / reach;
    // The wave is as wide as `wave.a` says, and what is new comes behind it.
    float gone = part * (1.0 + SOFT + wave.a) - way;
    if ((gone - wave.a) / SOFT > threshold) discard;
    if (gone / SOFT > threshold) {
        color = vec4(wave.rgb, 1.0);
        return;
    }
    color = vec4(texelFetch(before, ivec2(gl_FragCoord.xy), 0).rgb, 1.0);
}";

pub struct Dissolve {
    gl: Arc<glow::Context>,
    program: glow::Program,
    /// Core profiles draw nothing without one, although it is empty.
    vertices: glow::VertexArray,
    /// The last picture and its size. It is here only while something moves.
    before: Option<(glow::Texture, [u32; 2])>,
}

impl Dissolve {
    /// Without a graphics driver that is new enough, nothing moves.
    pub fn new(gl: Arc<glow::Context>) -> Option<Self> {
        let start = match ShaderVersion::get(&gl) {
            ShaderVersion::Gl140 => "#version 140\n",
            ShaderVersion::Es300 => "#version 300 es\nprecision highp float;\n",
            _ => return None,
        };
        let parts = [(glow::VERTEX_SHADER, VERTEX), (glow::FRAGMENT_SHADER, FRAGMENT)];
        // SAFETY: the context is current on this thread, and everything that is used was made here.
        let made = unsafe { link(&gl, start, &parts) };
        match made {
            Ok((program, vertices)) => Some(Self { gl, program, vertices, before: None }),
            Err(error) => {
                eprintln!("hedgewren: nothing moves in this window: {error}");
                None
            }
        }
    }

    /// Whether there is a picture of a window with this size.
    pub fn has(&self, size: [u32; 2]) -> bool {
        self.before.is_some_and(|(_, before)| before == size)
    }

    /// Keeps these parts of what was just drawn, in pixels from the top left corner.
    pub fn keep(&mut self, size: [u32; 2], parts: &[Rect]) {
        let gl = &self.gl;
        let [width, height] = size.map(|length| length as i32);
        // SAFETY: the context is current on this thread, and the texture belongs to it.
        unsafe {
            // The page is copied from a picture of its own, which can still be the one to read.
            let window = gl.get_parameter_framebuffer(glow::DRAW_FRAMEBUFFER_BINDING);
            gl.bind_framebuffer(glow::READ_FRAMEBUFFER, window);
            let texture = match self.before {
                Some((texture, _)) => texture,
                None => match gl.create_texture() {
                    Ok(texture) => texture,
                    Err(_) => return,
                },
            };
            gl.active_texture(glow::TEXTURE0);
            gl.bind_texture(glow::TEXTURE_2D, Some(texture));
            if !self.has(size) {
                for (what, value) in [
                    (glow::TEXTURE_MIN_FILTER, glow::NEAREST),
                    (glow::TEXTURE_MAG_FILTER, glow::NEAREST),
                    (glow::TEXTURE_WRAP_S, glow::CLAMP_TO_EDGE),
                    (glow::TEXTURE_WRAP_T, glow::CLAMP_TO_EDGE),
                ] {
                    gl.tex_parameter_i32(glow::TEXTURE_2D, what, value as i32);
                }
                let nothing = PixelUnpackData::Slice(None);
                let (inside, outside) = (glow::RGB8 as i32, glow::RGB);
                let bytes = glow::UNSIGNED_BYTE;
                gl.tex_image_2d(
                    glow::TEXTURE_2D,
                    0,
                    inside,
                    width,
                    height,
                    0,
                    outside,
                    bytes,
                    nothing,
                );
            }
            for part in parts {
                let (left, bottom) = (part.left() as i32, height - part.bottom() as i32);
                let (wide, high) = (part.width() as i32, part.height() as i32);
                gl.copy_tex_sub_image_2d(
                    glow::TEXTURE_2D,
                    0,
                    left,
                    bottom,
                    left,
                    bottom,
                    wide,
                    high,
                );
            }
            gl.bind_texture(glow::TEXTURE_2D, None);
            self.before = Some((texture, size));
        }
    }

    /// Frees the memory of the last picture.
    pub fn forget(&mut self) {
        if let Some((texture, _)) = self.before.take() {
            // SAFETY: the context is current on this thread, and the texture belongs to it.
            unsafe { self.gl.delete_texture(texture) };
        }
    }

    /// Draws what is left of the last picture over the new one.
    pub fn show(&self, size: [u32; 2], scale: f32, steps: &[Step]) {
        let Some((texture, _)) = self.before.filter(|_| self.has(size)) else { return };
        let gl = &self.gl;
        let window =
            Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(size[0] as f32, size[1] as f32));
        // SAFETY: the context is current on this thread, and everything belongs to it.
        unsafe {
            gl.use_program(Some(self.program));
            gl.bind_vertex_array(Some(self.vertices));
            gl.active_texture(glow::TEXTURE0);
            gl.bind_texture(glow::TEXTURE_2D, Some(texture));
            gl.viewport(0, 0, size[0] as i32, size[1] as i32);
            gl.disable(glow::BLEND);
            gl.enable(glow::SCISSOR_TEST);
            let place = |name| gl.get_uniform_location(self.program, name);
            gl.uniform_1_i32(place("before").as_ref(), 0);
            gl.uniform_1_f32(place("height").as_ref(), window.height());
            gl.uniform_1_f32(place("dot_size").as_ref(), dots::dot(scale));
            for step in steps {
                let area = step.area * scale;
                let area = Rect::from_min_max(area.min.floor(), area.max.ceil()).intersect(window);
                if !area.is_positive() {
                    continue;
                }
                let start = step.start * scale;
                let reach =
                    [area.left_top(), area.right_top(), area.left_bottom(), area.right_bottom()]
                        .map(|corner| corner.distance(start))
                        .into_iter()
                        .fold(1.0, f32::max);
                let spared = step.spared.map_or(Rect::ZERO, |area| area * scale);
                gl.uniform_2_f32(place("start").as_ref(), start.x, start.y);
                gl.uniform_1_f32(place("reach").as_ref(), reach);
                gl.uniform_1_f32(place("part").as_ref(), step.part);
                let [red, green, blue, _] =
                    look::faded().to_array().map(|part| f32::from(part) / 255.0);
                let wide = if step.is_wave { WAVE } else { 0.0 };
                gl.uniform_4_f32(place("wave").as_ref(), red, green, blue, wide);
                gl.uniform_4_f32(
                    place("spared").as_ref(),
                    spared.left(),
                    spared.top(),
                    spared.right(),
                    spared.bottom(),
                );
                gl.scissor(
                    area.left() as i32,
                    (window.height() - area.bottom()) as i32,
                    area.width() as i32,
                    area.height() as i32,
                );
                gl.draw_arrays(glow::TRIANGLES, 0, 3);
            }
            gl.disable(glow::SCISSOR_TEST);
            gl.bind_texture(glow::TEXTURE_2D, None);
            gl.bind_vertex_array(None);
            gl.use_program(None);
        }
    }

    /// Call this before the window goes.
    pub fn destroy(&mut self) {
        self.forget();
        // SAFETY: the context is current on this thread, and both belong to it.
        unsafe {
            self.gl.delete_program(self.program);
            self.gl.delete_vertex_array(self.vertices);
        }
    }
}

/// Every pixel of the window that is drawn now. This takes long, so it is only for tests.
pub fn pixels(gl: &glow::Context, size: [u32; 2]) -> Vec<[u8; 4]> {
    let mut pixels = vec![[0; 4]; (size[0] * size[1]) as usize];
    let [width, height] = size.map(|length| length as i32);
    let into = PixelPackData::Slice(Some(pixels.as_flattened_mut()));
    // SAFETY: the context is current on this thread, and there is room for all pixels.
    unsafe {
        let window = gl.get_parameter_framebuffer(glow::DRAW_FRAMEBUFFER_BINDING);
        gl.bind_framebuffer(glow::READ_FRAMEBUFFER, window);
        gl.read_pixels(0, 0, width, height, glow::RGBA, glow::UNSIGNED_BYTE, into);
    }
    pixels
}

/// # Safety
///
/// The context has to be current on this thread.
unsafe fn link(
    gl: &glow::Context,
    start: &str,
    parts: &[(u32, &str)],
) -> Result<(glow::Program, glow::VertexArray), String> {
    // SAFETY: the caller promises that the context is current, and everything is made here.
    unsafe {
        let program = gl.create_program()?;
        for (kind, text) in parts {
            let shader = gl.create_shader(*kind)?;
            gl.shader_source(shader, &format!("{start}{text}"));
            gl.compile_shader(shader);
            if !gl.get_shader_compile_status(shader) {
                return Err(gl.get_shader_info_log(shader));
            }
            gl.attach_shader(program, shader);
            // It goes together with the program.
            gl.delete_shader(shader);
        }
        gl.link_program(program);
        if !gl.get_program_link_status(program) {
            return Err(gl.get_program_info_log(program));
        }
        Ok((program, gl.create_vertex_array()?))
    }
}
