#![windows_subsystem = "windows"]
use winit::application::ApplicationHandler;
use winit::dpi::{LogicalSize, PhysicalPosition, PhysicalSize};
use winit::event::WindowEvent;
use winit::event_loop::{ActiveEventLoop, EventLoop};
use winit::platform::windows::{Color, IconExtWindows, WindowExtWindows};
use winit::window::{Icon, Window, WindowId};
struct App(Option<Window>, String, i32);
impl ApplicationHandler for App {
    fn resumed(&mut self, l: &ActiveEventLoop) {
        let a = Window::default_attributes().with_title(format!("Hedgewren {}", self.1)).with_inner_size(LogicalSize::new(300.0, 60.0)).with_position(PhysicalPosition::new(330, 20 + 110 * self.2));
        let w = l.create_window(a).unwrap();
        let s = w.scale_factor();
        let icon = |size: f64| { let size = (size * s).round() as u32; Icon::from_resource(1, Some(PhysicalSize::new(size, size))).ok() };
        match self.1.as_str() {
            "now" => w.set_window_icon(Icon::from_resource(1, None).ok()),
            "both" => { w.set_window_icon(icon(16.0)); w.set_taskbar_icon(icon(32.0)); }
            "exact" => { w.set_window_icon(icon(16.0)); w.set_taskbar_icon(icon(24.0)); }
            "small" => w.set_window_icon(icon(16.0)),
            _ => {}
        }
        w.set_title_background_color(Some(Color::from_rgb(0xD9, 0xEA, 0xCE)));
        self.0 = Some(w);
    }
    fn window_event(&mut self, l: &ActiveEventLoop, _: WindowId, e: WindowEvent) { if let WindowEvent::CloseRequested = e { l.exit(); } }
}
fn main() {
    let a: Vec<String> = std::env::args().collect();
    let l = EventLoop::new().unwrap();
    l.run_app(&mut App(None, a.get(1).cloned().unwrap_or_default(), a.get(2).and_then(|n| n.parse().ok()).unwrap_or(0))).unwrap();
}
