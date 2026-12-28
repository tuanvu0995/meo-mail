//! Mail's windows on MeoOS: a Slint platform that draws with Slint's software renderer into the pixels the
//! MeoOS display server maps into this process, and turns the window events into Slint's. It calls the
//! window system calls directly (include/c3os_syscall.h, include/win.h), as Lara does.
//!
//! One Slint window is one MeoOS window, opened when Slint shows it and closed when Slint hides it. The event
//! loop waits on the descriptor that is readable while any window of the process has events (`C3_win_fd`) and on
//! an eventfd that the mail core's threads write to when they hand work to the loop.

use slint::platform::software_renderer::{PremultipliedRgbaColor, RepaintBufferType, SoftwareRenderer, TargetPixel};
use slint::platform::{
    EventLoopProxy, Key, Platform, PointerEventButton, Renderer, WindowAdapter, WindowEvent, WindowProperties,
};
use slint::{EventLoopError, LogicalPosition, PhysicalSize, PlatformError, SharedString, WindowSize};
use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::ffi::{CString, c_long};
use std::rc::{Rc, Weak};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

// System calls (include/c3os_syscall.h).
const WIN_FD: c_long = 0x100A;
const WIN_CREATE: c_long = 0x1010;
const WIN_CLOSE: c_long = 0x1011;
const WIN_WAIT: c_long = 0x1013;
const WIN_SET_TITLE: c_long = 0x1014;
const WIN_SET_MENUS: c_long = 0x1015;
const CLIP_SET: c_long = 0x1016;
const CLIP_GET: c_long = 0x1017;
const WIN_SURFACE: c_long = 0x1018;
const WIN_CTL: c_long = 0x1019;
const SETTING_GET_INT: c_long = 0x1020;
const WIN_SET_FULLSCREEN: c_long = 0x103D;
const SBX_REQUEST: c_long = 0x1051;

// C3_win_ctl operations.
const CTL_RESIZABLE: c_long = 1;
const CTL_RESIZE: c_long = 4;
const CTL_MIN_SIZE: c_long = 10;
const CTL_PRESENT_RECT: c_long = 11;
const CTL_RAISE: c_long = 9;

// Events (enum win_event_kind).
const EV_CHAR: u8 = 1;
const EV_KEY: u8 = 2;
const EV_MOUSE_MOVE: u8 = 3;
const EV_MOUSE_DOWN: u8 = 4;
const EV_MOUSE_UP: u8 = 5;
const EV_SCROLL: u8 = 6;
const EV_CLOSE: u8 = 7;
const EV_FOCUS: u8 = 8;
const EV_MENU: u8 = 9;
const EV_RESIZE: u8 = 10;
const EV_MOUSE_LEAVE: u8 = 13;
const EV_THEME: u8 = 16;

const MOD_SHIFT: u8 = 1;
const MOD_CTRL: u8 = 2;
const MOD_ALT: u8 = 4;
const MOD_LEADER: u8 = 8;

const WK_PASTE: u32 = 0x130;

const BATCH: usize = 32;
const CLIPBOARD_MAX: usize = 64 * 1024;
/// Pixels one notch of the wheel scrolls.
const NOTCH: f32 = 48.0;

/// The page the kernel maps read-only into every process (`struct c3_syspage`).
#[cfg(target_arch = "aarch64")]
const SYSPAGE: usize = 0x1_3F00_0000;
#[cfg(target_arch = "x86_64")]
const SYSPAGE: usize = 0x3F40_0000;

#[repr(C)]
struct SysPage {
    magic: u32,
    abi: u32,
    timer_hz: u64,
    realtime_offset_us: i64,
    clock_known: u32,
    settings_version: u32,
    reserved: u32,
    screen_w: i32,
}

/// `struct c3_surface`: the window's pixels, mapped into this process.
#[repr(C)]
#[derive(Clone, Copy, Default)]
struct Surface {
    px: u64,
    w: i32,
    h: i32,
    /// In pixels.
    stride: i32,
    id: i32,
}

/// `struct win_event`.
#[repr(C)]
#[derive(Clone, Copy, Default)]
struct RawEvent {
    kind: u8,
    button: u8,
    mods: u8,
    down: u8,
    x: i32,
    y: i32,
    key: u32,
    ch: u32,
}

/// A system call of MeoOS. Negative: `-errno`.
///
/// # Safety
/// The arguments are what the call takes; pointers among them are valid for what it reads and writes.
unsafe fn call(number: c_long, args: [c_long; 6]) -> c_long {
    let [a, b, c, d, e, f] = args;
    // SAFETY: Given by the caller.
    match unsafe { libc::syscall(number, a, b, c, d, e, f) } {
        -1 => -c_long::from(std::io::Error::last_os_error().raw_os_error().unwrap_or(1)),
        result => result,
    }
}

fn c_text(text: &str) -> CString {
    CString::new(text.replace('\0', " ")).unwrap_or_default()
}

/// The strip the display server draws the frame line over: the outermost columns and the bottom row. A window
/// as wide as the screen is maximized and has none.
fn frame_edge(width: i32) -> i32 {
    // SAFETY: The kernel maps the page read-only into every process.
    let screen = unsafe { (&raw const (*(SYSPAGE as *const SysPage)).screen_w).read_volatile() };
    i32::from(width < screen)
}

/// An integer setting of the system (`ui.dark`, `ui.accent`), or `default`.
pub fn setting(key: &str, default: i32) -> i32 {
    let key = c_text(key);
    // The kernel writes the value to the third argument and returns 0 or an error (proc/sys_c3.c).
    let mut out = default;
    // SAFETY: A NUL-terminated key, a number and a pointer to an int that lives across the call.
    let r = unsafe {
        call(SETTING_GET_INT, [key.as_ptr() as c_long, default.into(), &raw mut out as c_long, 0, 0, 0])
    };
    if r == 0 { out } else { default }
}

const HANDOFF_SEND: c_long = 0x1110;
const HANDOFF_TAKE: c_long = 0x1111;

/// What Mail hands to another app (include/handoff.h, docs/handoff.md).
#[derive(Clone, Copy)]
pub enum Verb {
    Open = 1,
    Add = 2,
}

/// `struct c3_handoff` of include/handoff.h.
#[repr(C)]
struct Handoff {
    size: u32,
    verb: u32,
    mime: *const libc::c_char,
    target: *const libc::c_char,
    data: *const u8,
    bytes: u32,
    fd: i32,
}

/// Whether this MeoOS hands items between apps: asked once with a description the kernel must refuse (size 0),
/// which an older kernel answers with -ENOSYS.
pub fn handoff_available() -> bool {
    // SAFETY: A null pointer and zeros; the kernel refuses them without reading anything.
    let r = unsafe { call(HANDOFF_TAKE, [0, 0, 0, 0, 0, 0]) };
    r != -c_long::from(libc::ENOSYS)
}

/// Hands `data` of type `mime` to the app that takes it, as the user's click asked (`Verb::Add`: Calendar offers to
/// add the event). Err holds the negative errno: -ENOENT when no app takes it, -EPERM when not right after a
/// click, -E2BIG over 1 MiB.
pub fn handoff_send(verb: Verb, mime: &str, data: &[u8]) -> Result<(), i32> {
    handoff(verb, mime, data, -1)
}

/// Hands an open file (read only) of type `mime` to the app that takes it; the receiver gets its own read-only
/// descriptor, never a path. Errors as for [`handoff_send`].
pub fn handoff_send_file(verb: Verb, mime: &str, file: &std::fs::File) -> Result<(), i32> {
    use std::os::fd::AsRawFd;
    handoff(verb, mime, &[], file.as_raw_fd())
}

fn handoff(verb: Verb, mime: &str, data: &[u8], fd: i32) -> Result<(), i32> {
    let mime = c_text(mime);
    let h = Handoff {
        size: size_of::<Handoff>() as u32,
        verb: verb as u32,
        mime: mime.as_ptr(),
        target: std::ptr::null(),
        data: if fd >= 0 { std::ptr::null() } else { data.as_ptr() },
        bytes: if fd >= 0 { 0 } else { data.len().min(u32::MAX as usize) as u32 },
        fd,
    };
    // SAFETY: The description and what it points to live until the call returns; the kernel copies the data.
    match unsafe { call(HANDOFF_SEND, [&h as *const Handoff as c_long, 0, 0, 0, 0, 0]) } {
        0 => Ok(()),
        e => Err(e as i32),
    }
}

/// Asks for a permission of the manifest (docs/sandbox-design.md): true when allowed. Network is 2.
pub fn ask_permission(permission: i32) -> bool {
    // SAFETY: A number.
    unsafe { call(SBX_REQUEST, [permission.into(), 0, 0, 0, 0, 0]) == 1 }
}

/// One pixel of a MeoOS window: 0x00RRGGBB.
#[repr(transparent)]
#[derive(Clone, Copy, Default, PartialEq, Eq)]
struct Xrgb(u32);

impl TargetPixel for Xrgb {
    fn blend(&mut self, c: PremultipliedRgbaColor) {
        let keep = 255 - c.alpha as u32;
        let mix = |shift: u32, add: u8| {
            let old = (self.0 >> shift) & 0xFF;
            ((add as u32 + (old * keep + 127) / 255).min(255)) << shift
        };
        self.0 = mix(16, c.red) | mix(8, c.green) | mix(0, c.blue);
    }

    fn from_rgb(r: u8, g: u8, b: u8) -> Self {
        Xrgb((r as u32) << 16 | (g as u32) << 8 | b as u32)
    }
}

/// The open MeoOS window behind a shown Slint window.
struct Native {
    id: c_long,
    surface: Surface,
    edge: i32,
}

impl Native {
    fn open(title: &str, width: i32, height: i32) -> Result<Native, PlatformError> {
        let title = c_text(title);
        let mut surface = Surface::default();
        // SAFETY: A NUL-terminated title and a place for the surface.
        let id = unsafe {
            call(
                WIN_CREATE,
                [title.as_ptr() as c_long, (width + 2).into(), (height + 1).into(), (&raw mut surface) as c_long, 0, 0],
            )
        };
        if id < 0 {
            return Err(PlatformError::Other(format!("cannot open a window (error {})", -id)));
        }
        Ok(Native { id, surface, edge: frame_edge(surface.w) })
    }

    fn control(&self, op: c_long, [a, b, c, d]: [c_long; 4]) -> c_long {
        // SAFETY: These operations take numbers only.
        unsafe { call(WIN_CTL, [self.id, op, a, b, c, d]) }
    }

    /// The size of what Mail draws: the surface without the frame strips.
    fn content(&self) -> (i32, i32) {
        (self.surface.w - 2 * self.edge, self.surface.h - self.edge)
    }

    fn refetch(&mut self) {
        let mut surface = Surface::default();
        // SAFETY: A place for the surface.
        if unsafe { call(WIN_SURFACE, [self.id, (&raw mut surface) as c_long, 0, 0, 0, 0]) } >= 0 {
            self.surface = surface;
            self.edge = frame_edge(surface.w);
        }
    }

    /// Copies the rows of `pixels` (content size) that differ from what the window shows and presents them.
    /// The strips under the frame line repeat the pixels next to them.
    fn present(&self, pixels: &[Xrgb], width: i32, height: i32) {
        let Surface { px, w, h, stride, .. } = self.surface;
        if (width, height) != self.content() || px == 0 || width <= 0 || height <= 0 || stride < w {
            return;
        }
        let (row, content, edge, stride) = (w as usize, width as usize, self.edge as usize, stride as usize);
        // SAFETY: The kernel mapped h rows of stride pixels at px; nothing else holds a reference to them.
        let shown = unsafe { std::slice::from_raw_parts_mut(px as *mut u32, stride * (h as usize - 1) + row) };
        let mut band: Option<(usize, usize)> = None;
        let mut line = vec![0u32; row];
        for y in 0..h as usize {
            let start = y.min(height as usize - 1) * content;
            let new = &pixels[start..start + content];
            line[..edge].fill(new[0].0);
            for (to, from) in line[edge..edge + content].iter_mut().zip(new) {
                *to = from.0;
            }
            line[edge + content..].fill(new[content - 1].0);
            let old = &mut shown[y * stride..y * stride + row];
            if old != line.as_slice() {
                old.copy_from_slice(&line);
                band = Some((band.map_or(y, |(top, _)| top), y));
            }
        }
        if let Some((top, last)) = band {
            self.control(CTL_PRESENT_RECT, [0, top as c_long, w.into(), (last - top + 1) as c_long]);
        }
    }
}

impl Drop for Native {
    fn drop(&mut self) {
        // SAFETY: A number.
        unsafe { call(WIN_CLOSE, [self.id, 0, 0, 0, 0, 0]) };
    }
}

type MenuHandler = Box<dyn Fn(usize)>;

/// The menus of a window: the spec, what to do with a chosen item, and the keys that choose items.
struct Menus {
    spec: String,
    handler: Rc<MenuHandler>,
    /// (modifiers, key of EV_KEY, item)
    keys: Vec<(u8, u32, usize)>,
}

/// Reads a shortcut text of a menu ("Ctrl+Shift+R", "F11", "Del") as the modifiers and key of EV_KEY.
fn parse_shortcut(text: &str) -> Option<(u8, u32)> {
    let mut mods = 0;
    let mut parts: Vec<&str> = text.split('+').collect();
    let key = parts.pop()?;
    for part in parts {
        mods |= match part {
            "Ctrl" => MOD_CTRL,
            "Shift" => MOD_SHIFT,
            "Alt" => MOD_ALT,
            _ => return None,
        };
    }
    let key = match key {
        "Del" => 0x104,
        "Enter" => 0x102,
        "Esc" => 0x103,
        "Tab" => 0x101,
        f if f.len() > 1 && f.starts_with('F') => 0x120 + f[1..].parse::<u32>().ok()?.checked_sub(1)?,
        c if c.chars().count() == 1 => c.chars().next()?.to_ascii_lowercase() as u32,
        _ => return None,
    };
    Some((mods, key))
}

pub struct MeoosWindow {
    window: slint::Window,
    renderer: SoftwareRenderer,
    native: RefCell<Option<Native>>,
    /// The size Mail asked for, or the layout's preferred size, used when the window opens.
    wanted: Cell<PhysicalSize>,
    min: Cell<(i32, i32)>,
    /// The window follows its layout's preferred size (fit_to_layout): it grows and shrinks with it, as when Add account
    /// shows the server fields.
    fits: Cell<bool>,
    title: RefCell<String>,
    buffer: RefCell<Vec<Xrgb>>,
    redraw: Cell<bool>,
    mods: Cell<u8>,
    menus: RefCell<Option<Menus>>,
    full_screen: Cell<bool>,
}

impl MeoosWindow {
    fn new() -> Rc<Self> {
        Rc::new_cyclic(|me: &Weak<Self>| MeoosWindow {
            window: slint::Window::new(me.clone() as Weak<dyn WindowAdapter>),
            renderer: SoftwareRenderer::new_with_repaint_buffer_type(RepaintBufferType::ReusedBuffer),
            native: RefCell::new(None),
            wanted: Cell::new(PhysicalSize::new(640, 400)),
            min: Cell::new((0, 0)),
            fits: Cell::new(false),
            title: RefCell::new(String::new()),
            buffer: RefCell::new(Vec::new()),
            redraw: Cell::new(true),
            mods: Cell::new(0),
            menus: RefCell::new(None),
            full_screen: Cell::new(false),
        })
    }

    fn id(&self) -> Option<c_long> {
        self.native.borrow().as_ref().map(|n| n.id)
    }

    fn dispatch(&self, event: WindowEvent) {
        self.window.dispatch_event(event);
    }

    fn key(&self, text: SharedString, pressed: bool) {
        self.dispatch(if pressed { WindowEvent::KeyPressed { text } } else { WindowEvent::KeyReleased { text } });
    }

    /// Slint follows the modifiers through key events of their own: send the changes before a key.
    fn sync_mods(&self, mods: u8) {
        let old = self.mods.get();
        for (bit, key) in [(MOD_SHIFT, Key::Shift), (MOD_CTRL, Key::Control), (MOD_ALT, Key::Alt), (MOD_LEADER, Key::Meta)]
        {
            if old & bit != mods & bit {
                self.key(key.into(), mods & bit != 0);
            }
        }
        self.mods.set(mods & 0x0F);
    }

    /// Takes the events the display server has queued for this window, without waiting. False: it is gone.
    fn pump(&self) -> bool {
        let Some(id) = self.id() else { return true };
        let mut events = [RawEvent::default(); BATCH];
        loop {
            // SAFETY: Room for BATCH events.
            let count =
                unsafe { call(WIN_WAIT, [id, events.as_mut_ptr() as c_long, BATCH as c_long, 0, 0, 0]) };
            if count < 0 {
                self.dispatch(WindowEvent::CloseRequested);
                return false;
            }
            for event in &events[..(count as usize).min(BATCH)] {
                self.translate(*event);
            }
            if (count as usize) < BATCH {
                return true;
            }
        }
    }

    fn translate(&self, raw: RawEvent) {
        let edge = self.native.borrow().as_ref().map_or(0, |n| n.edge);
        let position = LogicalPosition::new((raw.x - edge) as f32, raw.y as f32);
        match raw.kind {
            EV_CHAR => {
                let Some(ch) = char::from_u32(raw.ch) else { return };
                self.sync_mods(raw.mods);
                let text: SharedString = ch.to_string().into();
                self.key(text.clone(), true);
                self.key(text, false);
            }
            EV_KEY => {
                if raw.down != 0 {
                    let item = self.menus.borrow().as_ref().and_then(|m| {
                        let mods = raw.mods & (MOD_CTRL | MOD_SHIFT | MOD_ALT);
                        m.keys.iter().find(|k| k.0 == mods && k.1 == raw.key).map(|k| (k.2, m.handler.clone()))
                    });
                    if let Some((item, handler)) = item {
                        handler(item);
                        return;
                    }
                }
                if raw.key == WK_PASTE {
                    // A pick from the clipboard history: the display server put it on the clipboard.
                    if raw.down != 0 {
                        self.sync_mods(MOD_CTRL);
                        self.key("v".into(), true);
                        self.key("v".into(), false);
                        self.sync_mods(raw.mods);
                    }
                    return;
                }
                let Some(text) = key_text(raw.key) else { return };
                self.sync_mods(raw.mods);
                self.key(text, raw.down != 0);
            }
            EV_MOUSE_MOVE => self.dispatch(WindowEvent::PointerMoved { position }),
            EV_MOUSE_DOWN | EV_MOUSE_UP => {
                let button = match raw.button {
                    2 => PointerEventButton::Right,
                    3 => PointerEventButton::Middle,
                    _ => PointerEventButton::Left,
                };
                self.sync_mods(raw.mods);
                self.dispatch(if raw.kind == EV_MOUSE_DOWN {
                    WindowEvent::PointerPressed { position, button }
                } else {
                    WindowEvent::PointerReleased { position, button }
                });
            }
            EV_SCROLL => {
                // Positive y: the wheel turned away from the user, the content comes down.
                let delta_y = raw.y.signum() as f32 * NOTCH;
                let delta_x = raw.x.signum() as f32 * NOTCH;
                let at = LOOP.with(|l| l.pointer.get());
                let position = LogicalPosition::new(at.0, at.1);
                self.dispatch(WindowEvent::PointerScrolled { position, delta_x, delta_y });
            }
            EV_MOUSE_LEAVE => self.dispatch(WindowEvent::PointerExited),
            EV_CLOSE => self.dispatch(WindowEvent::CloseRequested),
            EV_FOCUS => {
                let active = raw.down != 0;
                if !active {
                    self.sync_mods(0);
                }
                self.dispatch(WindowEvent::WindowActiveChanged(active));
                LOOP.with(|l| {
                    if let Some(hook) = l.focus_hook.borrow().as_ref() {
                        hook(&self.window, active);
                    }
                });
            }
            EV_MENU => {
                let handler = self.menus.borrow().as_ref().map(|m| m.handler.clone());
                if let Some(handler) = handler {
                    handler(raw.key as usize);
                }
            }
            EV_RESIZE => {
                if let Some(native) = self.native.borrow_mut().as_mut() {
                    native.refetch();
                }
                let (w, h) = self.content_size();
                self.dispatch(WindowEvent::Resized { size: slint::LogicalSize::new(w as f32, h as f32) });
                self.redraw.set(true);
            }
            EV_THEME => LOOP.with(|l| {
                if let Some(hook) = l.theme_hook.borrow().as_ref() {
                    hook(raw.down != 0, raw.key);
                }
            }),
            _ => {}
        }
        if matches!(raw.kind, EV_MOUSE_MOVE | EV_MOUSE_DOWN | EV_MOUSE_UP) {
            LOOP.with(|l| l.pointer.set((position.x, position.y)));
        }
    }

    fn content_size(&self) -> (i32, i32) {
        match self.native.borrow().as_ref() {
            Some(n) => n.content(),
            None => {
                let s = self.wanted.get();
                (s.width as i32, s.height as i32)
            }
        }
    }

    fn draw(&self) {
        if !self.redraw.replace(false) {
            return;
        }
        let native = self.native.borrow();
        let Some(native) = native.as_ref() else { return };
        let (w, h) = native.content();
        if w <= 0 || h <= 0 {
            return;
        }
        let mut buffer = self.buffer.borrow_mut();
        if buffer.len() != (w * h) as usize {
            buffer.clear();
            buffer.resize((w * h) as usize, Xrgb::default());
            self.renderer.set_repaint_buffer_type(RepaintBufferType::NewBuffer);
            self.renderer.set_repaint_buffer_type(RepaintBufferType::ReusedBuffer);
        }
        self.renderer.render(&mut buffer, w as usize);
        native.present(&buffer, w, h);
    }

    fn declare_menus(&self) {
        let (Some(id), Some(spec)) = (self.id(), self.menus.borrow().as_ref().map(|m| m.spec.clone())) else {
            return;
        };
        let spec = c_text(&spec);
        // SAFETY: A NUL-terminated string.
        unsafe { call(WIN_SET_MENUS, [id, spec.as_ptr() as c_long, 0, 0, 0, 0]) };
    }
}

impl WindowAdapter for MeoosWindow {
    fn window(&self) -> &slint::Window {
        &self.window
    }

    fn set_visible(&self, visible: bool) -> Result<(), PlatformError> {
        if !visible {
            self.native.borrow_mut().take();
            return Ok(());
        }
        if self.native.borrow().is_some() {
            return Ok(());
        }
        let size = self.wanted.get();
        let native = Native::open(&self.title.borrow(), size.width as i32, size.height as i32)?;
        // A window that follows its layout (a dialog) has a fixed size: no Maximise, no resizing by the edges.
        if !self.fits.get() {
            native.control(CTL_RESIZABLE, [0; 4]);
        }
        let (min_w, min_h) = self.min.get();
        if min_w > 0 && min_h > 0 {
            native.control(CTL_MIN_SIZE, [(min_w + 2).into(), (min_h + 1).into(), 0, 0]);
        }
        let (w, h) = native.content();
        *self.native.borrow_mut() = Some(native);
        self.declare_menus();
        self.dispatch(WindowEvent::Resized { size: slint::LogicalSize::new(w as f32, h as f32) });
        self.redraw.set(true);
        Ok(())
    }

    fn set_size(&self, size: WindowSize) {
        self.wanted.set(size.to_physical(1.0));
        self.redraw.set(true);
    }

    fn size(&self) -> PhysicalSize {
        let (w, h) = self.content_size();
        PhysicalSize::new(w.max(0) as u32, h.max(0) as u32)
    }

    fn request_redraw(&self) {
        self.redraw.set(true);
    }

    fn renderer(&self) -> &dyn Renderer {
        &self.renderer
    }

    fn update_window_properties(&self, properties: WindowProperties<'_>) {
        let title = properties.title().to_string();
        if *self.title.borrow() != title {
            if let Some(id) = self.id() {
                let text = c_text(&title);
                // SAFETY: A NUL-terminated string.
                unsafe { call(WIN_SET_TITLE, [id, text.as_ptr() as c_long, 0, 0, 0, 0]) };
            }
            self.title.replace(title);
        }
        let constraints = properties.layout_constraints();
        let p = constraints.preferred;
        let (pw, ph) = (p.width.ceil() as i32, p.height.ceil() as i32);
        if self.native.borrow().is_none() {
            if pw > 0 && ph > 0 && self.wanted.get() == PhysicalSize::new(640, 400) {
                self.wanted.set(PhysicalSize::new(pw as u32, ph as u32));
            }
        } else if self.fits.get() && pw > 0 && ph > 0 {
            if let Some(native) = self.native.borrow().as_ref() {
                if native.content() != (pw, ph) {
                    // The window manager answers with WIN_EV_RESIZE, which fetches the new pixels.
                    native.control(CTL_RESIZE, [(pw + 2).into(), (ph + 1).into(), 0, 0]);
                }
            }
        }
        if let Some(min) = constraints.min {
            self.min.set((min.width as i32, min.height as i32));
        }
    }
}

fn key_text(key: u32) -> Option<SharedString> {
    const WK_F1: u32 = 0x120;
    let named = match key {
        0..0x100 => return char::from_u32(key).map(|c| c.to_string().into()),
        0x100 => Key::Backspace,
        0x101 => Key::Tab,
        0x102 => Key::Return,
        0x103 => Key::Escape,
        0x104 => Key::Delete,
        0x105 => Key::LeftArrow,
        0x106 => Key::RightArrow,
        0x107 => Key::UpArrow,
        0x108 => Key::DownArrow,
        0x109 => Key::Home,
        0x10A => Key::End,
        0x10B => Key::PageUp,
        0x10C => Key::PageDown,
        0x10D => Key::Insert,
        WK_F1 => Key::F1,
        0x121 => Key::F2,
        0x122 => Key::F3,
        0x123 => Key::F4,
        0x124 => Key::F5,
        0x125 => Key::F6,
        0x126 => Key::F7,
        0x127 => Key::F8,
        0x128 => Key::F9,
        0x129 => Key::F10,
        0x12A => Key::F11,
        0x12B => Key::F12,
        _ => return None,
    };
    Some(named.into())
}

/// Work other threads hand to the event loop, and the eventfd that wakes it.
struct Mailbox {
    jobs: Mutex<VecDeque<Box<dyn FnOnce() + Send>>>,
    quit: AtomicBool,
    wake: i32,
}

impl Mailbox {
    fn ring(&self) {
        let one: u64 = 1;
        // SAFETY: Eight bytes from a valid u64.
        unsafe { libc::write(self.wake, (&raw const one).cast(), 8) };
    }
}

struct Proxy(Arc<Mailbox>);

impl EventLoopProxy for Proxy {
    fn quit_event_loop(&self) -> Result<(), EventLoopError> {
        self.0.quit.store(true, Ordering::SeqCst);
        self.0.ring();
        Ok(())
    }

    fn invoke_from_event_loop(&self, job: Box<dyn FnOnce() + Send>) -> Result<(), EventLoopError> {
        self.0.jobs.lock().map_err(|_| EventLoopError::EventLoopTerminated)?.push_back(job);
        self.0.ring();
        Ok(())
    }
}

type ThemeHook = Box<dyn Fn(bool, u32)>;
type FocusHook = Box<dyn Fn(&slint::Window, bool)>;

/// What the event loop of the main thread keeps.
struct Loop {
    windows: RefCell<Vec<Weak<MeoosWindow>>>,
    pointer: Cell<(f32, f32)>,
    theme_hook: RefCell<Option<ThemeHook>>,
    focus_hook: RefCell<Option<FocusHook>>,
}

thread_local! {
    static LOOP: Loop = Loop {
        windows: RefCell::new(Vec::new()),
        pointer: Cell::new((0.0, 0.0)),
        theme_hook: RefCell::new(None),
        focus_hook: RefCell::new(None),
    };
}

pub struct MeoosPlatform {
    mailbox: Arc<Mailbox>,
}

impl Platform for MeoosPlatform {
    fn create_window_adapter(&self) -> Result<Rc<dyn WindowAdapter>, PlatformError> {
        let window = MeoosWindow::new();
        LOOP.with(|l| l.windows.borrow_mut().push(Rc::downgrade(&window)));
        Ok(window)
    }

    fn run_event_loop(&self) -> Result<(), PlatformError> {
        // SAFETY: No arguments.
        let win_fd = unsafe { call(WIN_FD, [0; 6]) };
        if win_fd < 0 {
            return Err(PlatformError::Other(format!("cannot wait for windows (error {})", -win_fd)));
        }
        self.mailbox.quit.store(false, Ordering::SeqCst);
        loop {
            let jobs: Vec<_> = self.mailbox.jobs.lock().map(|mut q| q.drain(..).collect()).unwrap_or_default();
            for job in jobs {
                job();
            }
            let windows: Vec<Rc<MeoosWindow>> =
                LOOP.with(|l| {
                    l.windows.borrow_mut().retain(|w| w.strong_count() > 0);
                    l.windows.borrow().iter().filter_map(Weak::upgrade).collect()
                });
            for w in &windows {
                w.pump();
            }
            slint::platform::update_timers_and_animations();
            for w in &windows {
                w.draw();
            }
            if self.mailbox.quit.load(Ordering::SeqCst) || !windows.iter().any(|w| w.native.borrow().is_some()) {
                return Ok(());
            }
            let timeout = match slint::platform::duration_until_next_timer_update() {
                Some(d) => d.min(Duration::from_secs(1)).as_millis() as i32,
                None if windows.iter().any(|w| w.window.has_active_animations()) => 16,
                None => 1000,
            };
            let mut fds = [
                libc::pollfd { fd: win_fd as i32, events: libc::POLLIN, revents: 0 },
                libc::pollfd { fd: self.mailbox.wake, events: libc::POLLIN, revents: 0 },
            ];
            // SAFETY: Two pollfd entries.
            unsafe { libc::poll(fds.as_mut_ptr(), 2, timeout) };
            if fds[1].revents != 0 {
                let mut count: u64 = 0;
                // SAFETY: Eight bytes into a u64.
                unsafe { libc::read(self.mailbox.wake, (&raw mut count).cast(), 8) };
            }
        }
    }

    fn new_event_loop_proxy(&self) -> Option<Box<dyn EventLoopProxy>> {
        Some(Box::new(Proxy(self.mailbox.clone())))
    }

    fn set_clipboard_text(&self, text: &str, clipboard: slint::platform::Clipboard) {
        if clipboard != slint::platform::Clipboard::DefaultClipboard {
            return;
        }
        // SAFETY: The text and its length.
        unsafe { call(CLIP_SET, [text.as_ptr() as c_long, text.len() as c_long, 0, 0, 0, 0]) };
    }

    fn clipboard_text(&self, clipboard: slint::platform::Clipboard) -> Option<String> {
        if clipboard != slint::platform::Clipboard::DefaultClipboard {
            return None;
        }
        let mut text = vec![0u8; CLIPBOARD_MAX];
        // SAFETY: A buffer of the length given.
        let length = unsafe { call(CLIP_GET, [text.as_mut_ptr() as c_long, CLIPBOARD_MAX as c_long, 0, 0, 0, 0]) };
        if length < 0 {
            return None;
        }
        text.truncate(length as usize);
        String::from_utf8(text).ok()
    }
}

/// Makes MeoOS windows the platform of this thread's Slint windows.
pub fn init() -> Result<(), PlatformError> {
    // SAFETY: No pointers.
    let wake = unsafe { libc::eventfd(0, libc::EFD_CLOEXEC | libc::EFD_NONBLOCK) };
    if wake < 0 {
        return Err(PlatformError::Other("cannot make the wake-up descriptor".into()));
    }
    let mailbox = Arc::new(Mailbox { jobs: Mutex::new(VecDeque::new()), quit: AtomicBool::new(false), wake });
    slint::platform::set_platform(Box::new(MeoosPlatform { mailbox })).map_err(|e| PlatformError::Other(e.to_string()))
}

fn adapter_of(window: &slint::Window) -> Option<Rc<MeoosWindow>> {
    LOOP.with(|l| l.windows.borrow().iter().filter_map(Weak::upgrade).find(|w| std::ptr::eq(&w.window, window)))
}

/// Declares the menus of `window` in the top bar (`win_set_menus` text, include/win.h); `on_choice` gets the
/// number of the item line chosen, separators counted. The items numbered in `keys` are also chosen by the
/// key of their shortcut text, before the window sees it; the others' keys go to the window (Copy, Paste).
pub fn set_menus(window: &slint::Window, spec: &str, keys: &[usize], on_choice: impl Fn(usize) + 'static) {
    let Some(w) = adapter_of(window) else { return };
    let items = spec.lines().filter(|l| l.starts_with('\t'));
    let keys = items
        .enumerate()
        .filter(|(n, _)| keys.contains(n))
        .filter_map(|(n, line)| {
            let (mods, key) = parse_shortcut(line.split('\t').nth(2)?)?;
            Some((mods, key, n))
        })
        .collect();
    *w.menus.borrow_mut() = Some(Menus { spec: spec.to_string(), handler: Rc::new(Box::new(on_choice)), keys });
    w.declare_menus();
}

/// Sends `window` the key presses of a shortcut text, as if typed: menu items like Copy act through them.
pub fn type_shortcut(window: &slint::Window, text: &str) {
    let (Some(w), Some((mods, key))) = (adapter_of(window), parse_shortcut(text)) else { return };
    let Some(key) = key_text(key) else { return };
    let old = w.mods.get();
    w.sync_mods(mods);
    w.key(key.clone(), true);
    w.key(key, false);
    w.sync_mods(old);
}

/// Called when the system's theme changes: dark, and the accent colour 0xRRGGBB.
pub fn on_theme(hook: impl Fn(bool, u32) + 'static) {
    LOOP.with(|l| *l.theme_hook.borrow_mut() = Some(Box::new(hook)));
}

/// Called when a window gets or loses the focus.
pub fn on_focus(hook: impl Fn(&slint::Window, bool) + 'static) {
    LOOP.with(|l| *l.focus_hook.borrow_mut() = Some(Box::new(hook)));
}

/// Makes `window` follow its layout's preferred size while it is open: a dialog whose fields come and go.
pub fn fit_to_layout(window: &slint::Window) {
    if let Some(w) = adapter_of(window) {
        w.fits.set(true);
    }
}

/// Brings one of Mail's open windows to the front, restored and focused (a menu item that opens it again).
pub fn raise(window: &slint::Window) {
    let Some(w) = adapter_of(window) else { return };
    let Some(id) = w.id() else { return };
    // SAFETY: Numbers only; the kernel refuses it (-EPERM) when Mail does not have the focus.
    unsafe { call(WIN_CTL, [id, CTL_RAISE, 0, 0, 0, 0]) };
}

/// Turns full screen on or off for `window` (View > Full screen).
pub fn toggle_full_screen(window: &slint::Window) {
    let Some(w) = adapter_of(window) else { return };
    let Some(id) = w.id() else { return };
    let on = !w.full_screen.get();
    // SAFETY: Two numbers.
    if unsafe { call(WIN_SET_FULLSCREEN, [id, c_long::from(on), 0, 0, 0, 0]) } == 0 {
        w.full_screen.set(on);
    }
}
