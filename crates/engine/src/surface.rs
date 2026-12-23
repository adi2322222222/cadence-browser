//! Places to draw on.

use std::rc::Rc;
use std::sync::Arc;

use euclid::{Box2D, Point2D, Rect, Size2D};
use servo::{
    OffscreenRenderingContext, RenderingContext, SoftwareRenderingContext, WindowRenderingContext,
};
use winit::dpi::PhysicalSize;
use winit::raw_window_handle::{HasDisplayHandle, HasWindowHandle};

use crate::pace::Pace;

/// Something that went wrong while setting up a place to draw.
pub type SurfaceError = Box<dyn std::error::Error>;

/// Something pages can draw on.
#[derive(Clone)]
pub struct Surface(pub(crate) Rc<dyn RenderingContext>);

impl Surface {
    /// Draws in memory, without a window or a graphics card.
    pub fn offscreen(size: PhysicalSize<u32>) -> Result<Self, SurfaceError> {
        let context = SoftwareRenderingContext::new_with_refresh_driver(size, Pace::new())
            .map_err(|error| format!("can't draw in memory: {error:?}"))?;
        context.make_current().map_err(|error| format!("can't draw in memory: {error:?}"))?;
        Ok(Self(Rc::new(context)))
    }
}

/// What a page looks like at the moment.
pub struct Picture {
    pub size: [usize; 2],
    /// Red, green, blue and opacity of each pixel, from the top left corner.
    pub pixels: Vec<u8>,
}

impl Picture {
    pub(crate) fn read(surface: &dyn RenderingContext) -> Option<Self> {
        let PhysicalSize { width, height } = surface.size();
        let area = Box2D::from_size(Size2D::new(width as i32, height as i32));
        let picture = surface.read_to_image(area)?;
        let size = [picture.width() as usize, picture.height() as usize];
        Some(Self { size, pixels: picture.into_raw() })
    }
}

/// Copies the picture of the page into the window. The four numbers are the left, bottom, width
/// and height of the place for it, in pixels from the bottom left corner of the window.
pub type CopyPage = Box<dyn Fn(&glow::Context, [i32; 4]) + Send + Sync>;

/// A window with a picture of the current page in it.
///
/// Pages draw on a picture of their own first, so they can never draw over the buttons.
pub struct WindowSurface {
    window: Rc<WindowRenderingContext>,
    pages: Rc<OffscreenRenderingContext>,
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
        let surface = Self { window, pages };
        surface.activate();
        Ok(surface)
    }

    /// The part that pages draw on.
    pub fn pages(&self) -> Surface {
        Surface(self.pages.clone())
    }

    pub fn gl(&self) -> Arc<glow::Context> {
        self.window.glow_gl_api()
    }

    /// Changes the size of the window. Pages keep theirs until [`crate::Page::resize`].
    pub fn resize(&self, size: PhysicalSize<u32>) {
        self.window.resize(size);
    }

    /// Makes graphics commands from this thread go to this window.
    pub fn activate(&self) {
        if let Err(error) = self.window.make_current() {
            log::error!("can't draw on the window: {error:?}");
        }
    }

    /// Call this before drawing the window.
    pub fn prepare(&self) {
        self.activate();
        self.window.prepare_for_rendering();
    }

    /// Shows what was drawn.
    pub fn present(&self) {
        self.window.present();
    }

    /// Returns a function that copies the last picture of the page into the window.
    pub fn copy_page(&self) -> Option<CopyPage> {
        let copy = self.pages.render_to_parent_callback()?;
        Some(Box::new(move |gl, [left, bottom, width, height]| {
            copy(gl, Rect::new(Point2D::new(left, bottom), Size2D::new(width, height)));
        }))
    }
}
