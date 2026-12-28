#![windows_subsystem = "windows"]
use winit::application::ApplicationHandler;
use winit::dpi::{LogicalSize, PhysicalPosition};
use winit::event::WindowEvent;
use winit::event_loop::{ActiveEventLoop, EventLoop};
use winit::platform::windows::{Color, WindowExtWindows};
use winit::window::{Window, WindowId};
#[path = "../../crates/shell/src/app_icon.rs"]
mod app_icon;
mod mode { pub fn folder() -> std::path::PathBuf { std::path::PathBuf::from(std::env::var_os("LOCALAPPDATA").unwrap()).join("Trial") } }
mod updates { pub fn is_installed() -> bool { true } }
struct App(Option<Window>);
impl ApplicationHandler for App {
    fn resumed(&mut self, l: &ActiveEventLoop) {
        let a = Window::default_attributes().with_title("Hedgewren").with_inner_size(LogicalSize::new(300.0, 60.0)).with_position(PhysicalPosition::new(330, 130));
        let w = l.create_window(a).unwrap();
        app_icon::show(&w);
        w.set_title_background_color(Some(Color::from_rgb(0xD9, 0xEA, 0xCE)));
        app_icon::tell();
        self.0 = Some(w);
    }
    fn window_event(&mut self, l: &ActiveEventLoop, _: WindowId, e: WindowEvent) { if let WindowEvent::CloseRequested = e { l.exit(); } }
}
fn main() { EventLoop::new().unwrap().run_app(&mut App(None)).unwrap(); }
