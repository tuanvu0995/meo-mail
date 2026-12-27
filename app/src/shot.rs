//! Draws a window into a PNG file without a window system: the pictures for the design check, and a test
//! that every screen renders. Uses the same software renderer as the MeoOS window.

use slint::platform::software_renderer::{MinimalSoftwareWindow, PremultipliedRgbaColor, RepaintBufferType};
use slint::platform::{Platform, WindowAdapter};
use slint::{ComponentHandle, PhysicalSize};
use std::rc::Rc;

struct ShotPlatform {
    window: Rc<MinimalSoftwareWindow>,
}

impl Platform for ShotPlatform {
    fn create_window_adapter(&self) -> Result<Rc<dyn WindowAdapter>, slint::PlatformError> {
        Ok(self.window.clone())
    }
}

thread_local! {
    static WINDOW: Rc<MinimalSoftwareWindow> = {
        let window = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
        slint::platform::set_platform(Box::new(ShotPlatform { window: window.clone() }))
            .expect("no other platform is set before the first picture");
        window
    };
}

/// The window that the next component created on this thread is shown in.
pub fn window() -> Rc<MinimalSoftwareWindow> {
    WINDOW.with(|w| w.clone())
}

/// Renders `component` at `width` x `height` and returns its RGBA pixels.
pub fn render<C: ComponentHandle>(component: &C, width: u32, height: u32) -> Vec<u8> {
    let window = window();
    component.show().expect("the window shows");
    window.set_size(PhysicalSize::new(width, height));
    let mut buf = vec![PremultipliedRgbaColor::default(); (width * height) as usize];
    // Twice: the first pass lays out and loads the fonts, as a real window's first frames do.
    for _ in 0..2 {
        slint::platform::update_timers_and_animations();
        window.request_redraw();
        window.draw_if_needed(|r| {
            r.render(&mut buf, width as usize);
        });
    }
    component.hide().ok();
    let mut out = Vec::with_capacity(buf.len() * 4);
    for p in buf {
        // Every pixel ends opaque: the window's background covers it.
        let a = p.alpha.max(1) as u32;
        let un = |c: u8| ((c as u32 * 255 + a / 2) / a).min(255) as u8;
        out.extend_from_slice(&[un(p.red), un(p.green), un(p.blue), 255]);
    }
    out
}

pub fn write_png(path: &std::path::Path, rgba: &[u8], width: u32, height: u32) -> std::io::Result<()> {
    let file = std::io::BufWriter::new(std::fs::File::create(path)?);
    let mut enc = png::Encoder::new(file, width, height);
    enc.set_color(png::ColorType::Rgba);
    enc.set_depth(png::BitDepth::Eight);
    let mut w = enc.write_header().map_err(std::io::Error::other)?;
    w.write_image_data(rgba).map_err(std::io::Error::other)?;
    Ok(())
}
