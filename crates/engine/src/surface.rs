//! Places to draw on.
#![expect(unsafe_code, reason = "all graphics commands are unsafe in glow")]

use std::rc::Rc;
use std::sync::Arc;

use glow::HasContext;
use servo::{
    OffscreenRenderingContext, RenderingContext, SoftwareRenderingContext, WindowRenderingContext,
};
use winit::dpi::PhysicalSize;
use winit::raw_window_handle::{HasDisplayHandle, HasWindowHandle};

use crate::last_picture::LastPicture;
use crate::pace::Pace;
use crate::tidy;

/// Something that went wrong while setting up a place to draw.
pub type SurfaceError = Box<dyn std::error::Error>;

/// Something pages can draw on.
#[derive(Clone)]
pub struct Surface {
    pub(crate) context: Rc<dyn RenderingContext>,
    /// The window whose graphics card draws this, if any.
    window: Option<Rc<WindowRenderingContext>>,
    /// Whether this is for one page alone, which can be drawn there while others are in the window.
    pub(crate) is_own: bool,
}

impl Surface {
    /// Draws in memory, without a window or a graphics card.
    pub fn offscreen(size: PhysicalSize<u32>) -> Result<Self, SurfaceError> {
        let context = SoftwareRenderingContext::new_with_refresh_driver(size, Pace::new())
            .map_err(|error| format!("can't draw in memory: {error:?}"))?;
        context.make_current().map_err(|error| format!("can't draw in memory: {error:?}"))?;
        Ok(Self { context: Rc::new(context), window: None, is_own: true })
    }

    /// Makes another place to draw, as big as this one, that no window shows. A page that has
    /// its own can be drawn while nobody sees it.
    pub fn another(&self) -> Result<Self, SurfaceError> {
        let size = self.context.size();
        match &self.window {
            Some(window) => Ok(Self::beside(window, size)),
            None => Self::offscreen(size),
        }
    }

    fn beside(window: &Rc<WindowRenderingContext>, size: PhysicalSize<u32>) -> Self {
        let context = Rc::new(window.offscreen_context(size));
        Self { context, window: Some(window.clone()), is_own: true }
    }
}

/// Copies the picture of the page into the window, as far as the scissor lets it. The four numbers
/// are the left, bottom, width and height of the place for it, in pixels from the bottom left corner
/// of the window.
pub type CopyPage = Box<dyn Fn(&glow::Context, [i32; 4]) + Send + Sync>;

/// A window with a picture of the current page in it.
///
/// Pages draw on a picture of their own first, so they can never draw over the buttons.
pub struct WindowSurface {
    window: Rc<WindowRenderingContext>,
    pages: Rc<OffscreenRenderingContext>,
    last_picture: Option<LastPicture>,
    #[cfg(windows)]
    direct3d: Option<tidy::Direct3d>,
}

impl WindowSurface {
    pub fn new(
        window: &(impl HasWindowHandle + HasDisplayHandle),
        size: PhysicalSize<u32>,
    ) -> Result<Self, SurfaceError> {
        let context = WindowRenderingContext::new_with_refresh_driver(
            window.display_handle()?,
            window.window_handle()?,
            size,
            Pace::new(),
        )
        .map_err(|error| format!("can't draw on this window: {error:?}"))?;
        let window = Rc::new(context);
        let pages = Rc::new(window.offscreen_context(size));
        let mut surface = Self {
            window,
            pages,
            last_picture: None,
            #[cfg(windows)]
            direct3d: None,
        };
        surface.activate();
        surface.last_picture = {
            let (device, context) = surface.window.surfman_details();
            LastPicture::new(|name| device.get_proc_address(&context, name))
        };
        #[cfg(windows)]
        {
            surface.direct3d = {
                let (device, context) = surface.window.surfman_details();
                tidy::Direct3d::new(|name| device.get_proc_address(&context, name))
            };
        }
        Ok(surface)
    }

    /// The part that pages draw on.
    pub fn pages(&self) -> Surface {
        let (context, window) = (self.pages.clone(), Some(self.window.clone()));
        Surface { context, window, is_own: false }
    }

    /// A place of this size for one page alone, which can go on there behind the others.
    pub fn aside(&self, size: PhysicalSize<u32>) -> Surface {
        self.activate();
        Surface::beside(&self.window, size)
    }

    pub fn gl(&self) -> Arc<glow::Context> {
        self.window.glow_gl_api()
    }

    /// Changes the size of the window. Pages keep theirs until [`crate::Page::resize`].
    pub fn resize(&self, size: PhysicalSize<u32>) {
        self.window.resize(size);
        self.activate();
        if let Some(last_picture) = &self.last_picture {
            last_picture.follow(self.size());
        }
    }

    fn size(&self) -> [i32; 2] {
        let size = self.window.size();
        [size.width as i32, size.height as i32]
    }

    /// Makes graphics commands from this thread go to this window.
    pub fn activate(&self) {
        if let Err(error) = self.window.make_current() {
            log::error!("can't draw on the window: {error:?}");
        }
    }

    /// Gives memory back to the system that closed tabs needed. This takes a few milliseconds.
    pub fn tidy_up(&self) {
        #[cfg(windows)]
        if let Some(direct3d) = &self.direct3d {
            self.activate();
            direct3d.tidy();
        }
        // Direct3D has some of its things there.
        tidy::tidy_heap();
    }

    /// Call this before drawing the window. Returns whether the last picture is still in it, so that
    /// only what changed has to be drawn.
    pub fn prepare(&self) -> bool {
        self.activate();
        self.window.prepare_for_rendering();
        self.last_picture.as_ref().is_some_and(|last| last.is_there(self.size()))
    }

    /// Shows what was drawn. If that was only a part of the window, `part` is its left, bottom,
    /// width and height, in pixels from the bottom left corner.
    pub fn present(&self, part: Option<[i32; 4]>) {
        let shows = |part| self.last_picture.as_ref().is_some_and(|last| last.show(part));
        if !part.is_some_and(shows) {
            self.window.present();
        }
    }

    /// Returns a function that copies the last picture of the page into the window.
    pub fn copy_page(&self) -> Option<CopyPage> {
        copy_picture(&*self.pages, None)
    }
}

/// Returns a function that copies what is on `pages` into the window that it belongs to, or only the
/// part with this left, top, width and height. If the place there has another size, the picture gets
/// that size too.
pub(crate) fn copy_picture(
    pages: &dyn RenderingContext,
    part: Option<[i32; 4]>,
) -> Option<CopyPage> {
    pages.make_current().ok()?;
    pages.prepare_for_rendering();
    let size = pages.size();
    let [across, down] = [size.width as i32, size.height as i32];
    let [from_left, from_top, wide, high] = part.unwrap_or([0, 0, across, down]);
    let from_bottom = down - from_top - high;
    let gl = pages.glow_gl_api();
    // SAFETY: the context is current on this thread, and this only asks it something.
    let page = unsafe { gl.get_parameter_framebuffer(glow::DRAW_FRAMEBUFFER_BINDING) }?;
    Some(Box::new(move |gl, [left, bottom, width, height]| {
        let how = if [width, height] == [wide, high] { glow::NEAREST } else { glow::LINEAR };
        // SAFETY: the window that this belongs to is current, and the page has its picture in the
        // same context until it closes or gets another size. Then the window is laid out again,
        // with another function or none.
        unsafe {
            let window = gl.get_parameter_framebuffer(glow::DRAW_FRAMEBUFFER_BINDING);
            gl.bind_framebuffer(glow::READ_FRAMEBUFFER, Some(page));
            gl.blit_framebuffer(
                from_left,
                from_bottom,
                from_left + wide,
                from_bottom + high,
                left,
                bottom,
                left + width,
                bottom + height,
                glow::COLOR_BUFFER_BIT,
                how,
            );
            gl.bind_framebuffer(glow::READ_FRAMEBUFFER, window);
        }
    }))
}
