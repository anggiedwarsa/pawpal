//! Owns the overlay window, the frame timer, the tray icon and saving; menus, pointer input and importing
//! live in the submodules.

mod assistant;
mod import_flow;
mod menus;
mod pointer;
mod sources;
mod workday;

use std::collections::{BTreeMap, HashMap};
use std::num::NonZeroU32;
use std::rc::Rc;
use std::sync::mpsc::Receiver;
use std::time::{Duration, Instant};

use glutin::config::{Config, ConfigTemplateBuilder, GlConfig};
use glutin::context::{ContextApi, ContextAttributesBuilder, NotCurrentGlContext, PossiblyCurrentContext, PossiblyCurrentGlContext};
use glutin::display::{GetGlDisplay, GlDisplay};
use glutin::surface::{GlSurface, Surface, SwapInterval, WindowSurface};
use glutin_winit::{DisplayBuilder, GlWindow};
use raw_window_handle::HasWindowHandle;
use tray_icon::menu::{MenuEvent, MenuId};
use tray_icon::{TrayIcon, TrayIconBuilder};
use winit::application::ApplicationHandler;
use winit::dpi::{PhysicalPosition, PhysicalSize};
use winit::event::{ElementState, MouseButton, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::window::{Window, WindowId, WindowLevel};

use import_flow::ImportMsg;
use menus::{Command, Node};
use pointer::Pointer;

use crate::data::pet_file;
use crate::data::plugins;
use crate::data::settings::{self, PetSave};
use crate::data::skin::{self, Skin};
use crate::data::updates::{self, Release};
use crate::domain::Activity::*;
use crate::domain::{Coat, Pet, Species};
use crate::engine::alarms::parse_when;
use crate::engine::battery::{battery_text, BatteryWatch};
use crate::engine::breaks::{nudge_text, BreakTimer};
use crate::engine::focus::CallWatch;
use crate::engine::greet::Presence;
use crate::engine::laser::LASER_IDLE;
use crate::engine::quick_add;
use crate::engine::seasons::touch;
use crate::engine::{World, TYPING_PAUSE};
use crate::platform;
use crate::render::Stage;
use crate::support::*;

const FRAME: Duration = Duration::from_micros(33_333);
/// While everything is near the Dock, the window only reaches this far above it (points, at size 1),
/// instead of covering the whole screen: a much smaller surface to keep in memory and composite.
const COMPACT_HEIGHT: f64 = 180.0;
/// How long things must stay low before the window shrinks again (it grows straight away).
const SHRINK_AFTER: Duration = Duration::from_secs(2);

/// Frames the spare window draws, unseen, at its new size before it's shown, and then side by side with the
/// old window (both showing the same picture) before that one is hidden.
const REVEAL_AFTER: u32 = 2;
const HIDE_AFTER: u32 = REVEAL_AFTER + 2;
/// And a few more before the hidden window is shrunk, so that it's surely off the screen by then. macOS
/// keeps its full-size buffers until it has drawn at the small size, so it draws twice more after that.
const SHRINK_AFTER_HIDING: u32 = HIDE_AFTER + 3;
const HANDOFF_DONE: u32 = SHRINK_AFTER_HIDING + 2;
/// How long the front window may be unreadable before perched pets give it up.
const PERCH_GRACE: Duration = Duration::from_millis(1500);
/// Seconds music still counts as playing after the last sound heard.
const MUSIC_LINGER: f64 = 10.0;

/// The window with its OpenGL surface and renderer.
struct Gfx {
    window: Window,
    surface: Surface<WindowSurface>,
    context: PossiblyCurrentContext,
    stage: Stage,
    /// Where the window is, in physical pixels (top-left origin).
    frame: Rect,
}

impl Gfx {
    /// Moves and sizes the window, and the drawing with it.
    fn set_frame(&mut self, frame: Rect) {
        self.frame = frame;
        let size = PhysicalSize::new(frame.w.round() as u32, frame.h.round() as u32);
        if !platform::set_frame(&self.window, frame) {
            self.window.set_outer_position(PhysicalPosition::new(frame.x.round() as i32, frame.y.round() as i32));
            let _ = self.window.request_inner_size(size);
        }
        // Size the drawing to the new window now: macOS reports the resize only later, and a frame
        // drawn at the old size gets stretched to fit.
        self.resize(size);
    }

    fn resize(&mut self, size: PhysicalSize<u32>) {
        let (Some(w), Some(h)) = (NonZeroU32::new(size.width), NonZeroU32::new(size.height)) else { return };
        let _ = self.context.make_current(&self.surface);
        self.surface.resize(&self.context, w, h);
        self.stage.resize(size.width, size.height, self.window.scale_factor());
    }

    /// Draws the frame the stage has prepared, and puts it on screen if anything changed.
    fn render(&mut self, world: &World) {
        let _ = self.context.make_current(&self.surface);
        if self.stage.render(world) {
            let _ = self.surface.swap_buffers(&self.context);
        }
    }
}

/// Resizing a window while it's on screen shows a wrong picture for a moment: macOS stretches, drops or
/// shifts the old one until the new one is up (pets look bigger, vanish, or show twice). So on macOS the
/// window is never resized while it's seen: an invisible spare one is sized instead and draws along until
/// it has a picture, is shown, and only then is the old one hidden (and shrunk, to give its memory back).
struct Handoff {
    /// Frames drawn since the spare window was sized.
    frames: u32,
}

pub struct App {
    world: World,
    skins: BTreeMap<String, Rc<Skin>>,
    gfx: Option<Gfx>,
    /// The invisible second window (see Handoff); None where windows can't be made see-through.
    spare: Option<Gfx>,
    handoff: Option<Handoff>,
    tray: Option<TrayIcon>,
    tray_nodes: Vec<Node>,
    commands: HashMap<MenuId, Command>,
    pointer: Pointer,
    /// Last cursor position reported by the window (stage points), for systems that can't report it globally.
    window_cursor: Option<Point>,
    /// Where the window on screen is, in physical pixels (top-left origin).
    window_px: Rect,
    /// Where `layout` wants the window.
    wanted_px: Rect,
    /// A new `wanted_px` the window is moved to just before the next frame is drawn (see `draw`).
    pending_frame: Option<Rect>,
    hittest: bool,
    frame_count: u64,
    next_frame: Instant,
    last_tick: Instant,
    logged_typing: bool,
    import_rx: Option<Receiver<ImportMsg>>,
    login_enabled: Option<bool>,
    next_id: u64,
    workday: workday::Workday,
    sources: sources::Sources,
    assistant: assistant::Assistant,
    breaks: BreakTimer,
    presence: Presence,
    /// When focus mode ends (seconds since the epoch).
    focus_until: Option<f64>,
    /// Focus mode came on by itself for a call, and goes off when it ends.
    call_focus: bool,
    calls: CallWatch,
    /// The windows are being kept out of screen captures.
    capture_hidden: bool,
    /// When sound was last heard playing (seconds since the epoch).
    last_sound: f64,
    battery: BatteryWatch,
    /// When the front window last couldn't be read.
    perch_lost: Option<Instant>,
    /// The window covers only the strip above the Dock (see COMPACT_HEIGHT).
    compact: bool,
    /// When pets put away from the tray come back out (seconds since the epoch; infinite: when asked).
    hide_until: Option<f64>,
    hotkeys: Option<Hotkeys>,
    /// A newer release than this build, once a check has found one.
    update: Option<Release>,
    /// A check for updates has got an answer from GitHub.
    update_checked: bool,
    update_rx: Option<Receiver<Option<Release>>>,
    /// When to look for updates next (seconds since the epoch).
    next_update_check: f64,
    low_since: Option<Instant>,
}

pub fn run() {
    let mut builder = EventLoop::builder();
    #[cfg(target_os = "macos")]
    {
        use winit::platform::macos::{ActivationPolicy, EventLoopBuilderExtMacOS};
        builder.with_activation_policy(ActivationPolicy::Accessory).with_default_menu(false);
    }
    #[cfg(target_os = "linux")]
    {
        // Wayland doesn't let windows place themselves, so use X11 (XWayland) whenever it's there.
        use winit::platform::x11::EventLoopBuilderExtX11;
        if std::env::var_os("DISPLAY").is_some() { builder.with_x11(); }
    }
    let event_loop = builder.build().expect("PawPal couldn't start its event loop");
    platform::set_app_icon(ICON_PNG);
    let mut app = App {
        world: World::new(),
        skins: skin::load_all(),
        gfx: None,
        spare: None,
        handoff: None,
        tray: None,
        tray_nodes: Vec::new(),
        commands: HashMap::new(),
        pointer: Pointer::default(),
        window_cursor: None,
        window_px: Rect::default(),
        wanted_px: Rect::default(),
        pending_frame: None,
        hittest: true,
        frame_count: 0,
        next_frame: Instant::now(),
        last_tick: Instant::now(),
        compact: false,
        low_since: None,
        hide_until: None,
        hotkeys: None,
        update: None,
        update_checked: false,
        update_rx: None,
        next_update_check: 0.0,
        workday: workday::Workday::default(),
        sources: sources::Sources::default(),
        assistant: assistant::Assistant::default(),
        breaks: BreakTimer::default(),
        presence: Presence::default(),
        focus_until: None,
        call_focus: false,
        calls: CallWatch::default(),
        capture_hidden: false,
        last_sound: f64::NEG_INFINITY,
        battery: BatteryWatch::default(),
        perch_lost: None,
        logged_typing: false,
        import_rx: None,
        login_enabled: login_item().and_then(|l| l.is_enabled().ok()),
        next_id: 1,
    };
    let _ = event_loop.run_app(&mut app);
    app.save_pets();
}

impl ApplicationHandler for App {
    fn resumed(&mut self, el: &ActiveEventLoop) {
        if self.gfx.is_some() { return }
        match create_gfx(el) {
            Ok(gfx) => self.gfx = Some(gfx),
            Err(e) => {
                eprintln!("PawPal couldn't open its window: {e}");
                el.exit();
                return;
            }
        }
        self.spare = create_gfx(el).ok().filter(|g| platform::set_alpha(&g.window, 0.0));
        self.layout();
        self.read_clock();
        self.load_pets();
        self.hotkeys = register_hotkeys();
        self.build_tray();
        self.next_frame = Instant::now();
    }

    fn window_event(&mut self, el: &ActiveEventLoop, id: WindowId, event: WindowEvent) {
        match event {
            WindowEvent::Resized(size) => {
                for g in [&mut self.gfx, &mut self.spare].into_iter().flatten() {
                    if g.window.id() == id { g.resize(size) }
                }
            }
            WindowEvent::ScaleFactorChanged { .. } => self.layout(),
            WindowEvent::CursorMoved { position, .. } => {
                let at = self.window_to_stage(position.x, position.y);
                self.window_cursor = Some(at);
                self.mouse_moved(at);
            }
            WindowEvent::CursorLeft { .. } => self.window_cursor = None,
            WindowEvent::MouseInput { state, button, .. } => {
                let at = self.window_cursor.unwrap_or_else(|| self.mouse_in_stage());
                match (button, state) {
                    (MouseButton::Left, ElementState::Pressed) => self.mouse_down(at),
                    (MouseButton::Left, ElementState::Released) => self.mouse_up(),
                    (MouseButton::Right, ElementState::Pressed) => self.pet_context_menu(at),
                    _ => {}
                }
            }
            WindowEvent::RedrawRequested => {
                for g in [&mut self.gfx, &mut self.spare].into_iter().flatten() { g.stage.invalidate() }
                self.draw(0.0);
            }
            WindowEvent::CloseRequested => el.exit(),
            _ => {}
        }
    }

    fn about_to_wait(&mut self, el: &ActiveEventLoop) {
        let now = Instant::now();
        if now >= self.next_frame {
            // To save battery: 10 fps while pets are quiet, 15 while they walk about (clips play at 10-14 fps
            // anyway), and the full 30 only for fast motion and while the user holds a pet.
            let ticks = if self.pointer.pressed.is_some() || self.world.is_fast() {
                1
            } else if self.world.is_calm() && !self.wants_mouse() {
                3
            } else {
                2
            };
            self.frame(el, ticks);
            self.next_frame += FRAME * ticks as u32;
            if self.next_frame < now { self.next_frame = now + FRAME }
        }
        el.set_control_flow(ControlFlow::WaitUntil(self.next_frame));
    }

    fn exiting(&mut self, _el: &ActiveEventLoop) { self.save_pets() }
}

fn create_gfx(el: &ActiveEventLoop) -> Result<Gfx, Box<dyn std::error::Error>> {
    #[allow(unused_mut)]
    let mut attrs = Window::default_attributes()
        .with_title("PawPal")
        .with_decorations(false)
        .with_transparent(true)
        .with_resizable(false)
        .with_active(false)
        .with_window_level(WindowLevel::AlwaysOnTop)
        .with_inner_size(PhysicalSize::new(800, 300));
    #[cfg(target_os = "macos")]
    {
        use winit::platform::macos::WindowAttributesExtMacOS;
        attrs = attrs.with_has_shadow(false).with_accepts_first_mouse(true);
    }
    #[cfg(target_os = "windows")]
    {
        use winit::platform::windows::WindowAttributesExtWindows;
        attrs = attrs.with_skip_taskbar(true);
    }
    #[cfg(target_os = "linux")]
    {
        use winit::platform::x11::WindowAttributesExtX11;
        attrs = attrs.with_override_redirect(true);
    }

    let template = ConfigTemplateBuilder::new().with_alpha_size(8).with_transparency(true);
    let (window, config) = DisplayBuilder::new().with_window_attributes(Some(attrs)).build(el, template, pick_config)?;
    let window = window.ok_or("no window")?;
    let raw = window.window_handle()?.as_raw();
    let display = config.display();
    let context = unsafe {
        display
            .create_context(&config, &ContextAttributesBuilder::new().build(Some(raw)))
            .or_else(|_| display.create_context(&config, &ContextAttributesBuilder::new().with_context_api(ContextApi::Gles(None)).build(Some(raw))))?
    };
    let surface_attrs = window.build_surface_attributes(Default::default())?;
    let surface = unsafe { display.create_window_surface(&config, &surface_attrs)? };
    let context = context.make_current(&surface)?;
    let _ = surface.set_swap_interval(&context, SwapInterval::DontWait);
    let renderer = unsafe { femtovg::renderer::OpenGl::new_from_function_cstr(|s| display.get_proc_address(s).cast()) }?;
    let canvas = femtovg::Canvas::new(renderer)?;
    platform::prepare_window(&window);
    window.set_cursor_hittest(false).ok();
    Ok(Gfx { window, surface, context, stage: Stage::new(canvas), frame: Rect::default() })
}

/// Prefers a config that can be see-through, then the simplest one.
fn pick_config(configs: Box<dyn Iterator<Item = Config> + '_>) -> Config {
    configs
        .reduce(|best, c| {
            let (bt, ct) = (best.supports_transparency().unwrap_or(false), c.supports_transparency().unwrap_or(false));
            if (ct && !bt) || (ct == bt && c.num_samples() < best.num_samples()) { c } else { best }
        })
        .expect("no OpenGL config")
}

fn login_item() -> Option<auto_launch::AutoLaunch> {
    let exe = std::env::current_exe().ok()?;
    let mut b = auto_launch::AutoLaunchBuilder::new();
    b.set_app_name("PawPal");
    #[cfg(target_os = "macos")]
    {
        // Inside PawPal.app, register the bundle like the Swift version did; a bare binary gets a launch agent.
        let in_bundle = exe.to_string_lossy().contains(".app/Contents/MacOS/");
        b.set_macos_launch_mode(if in_bundle { auto_launch::MacOSLaunchMode::SMAppService } else { auto_launch::MacOSLaunchMode::LaunchAgent });
    }
    b.set_app_path(&exe.to_string_lossy());
    b.build().ok()
}

impl App {
    /// Applies a change to both windows' stages.
    fn stage_mut(&mut self, mut f: impl FnMut(&mut Stage)) {
        for g in [&mut self.gfx, &mut self.spare].into_iter().flatten() {
            let _ = g.context.make_current(&g.surface);
            f(&mut g.stage);
        }
    }

    fn scale(&self) -> f64 { self.gfx.as_ref().map_or(1.0, |g| g.window.scale_factor()) }

    /// Converts a window position (physical pixels, y down) to stage points (y up).
    fn window_to_stage(&self, x: f64, y: f64) -> Point {
        let k = self.scale();
        pt(x / k, (self.window_px.h - y) / k)
    }

    /// Converts a global rectangle (physical pixels, y down) to stage points (y up).
    fn global_to_stage(&self, r: Rect) -> Rect {
        let k = self.scale();
        Rect::new((r.x - self.window_px.x) / k, (self.window_px.max_y() - r.max_y()) / k, r.w / k, r.h / k)
    }

    fn mouse_in_stage(&self) -> Point {
        match platform::cursor() {
            Some(c) => self.window_to_stage(c.x - self.window_px.x, c.y - self.window_px.y),
            None => self.window_cursor.unwrap_or_default(),
        }
    }

    /// One step of `ticks` frames (more than one while the pets are quiet).
    fn frame(&mut self, el: &ActiveEventLoop, ticks: u64) {
        self.frame_count += ticks;
        let (now, before) = (self.frame_count, self.frame_count - ticks);
        let every = |n: u64| now / n != before / n;
        if every(60) { self.layout() }
        if every(900) { self.save_pets() }
        if every(30) {
            self.build_tray();
            self.read_clock();
            if let Some(away) = self.presence.back(now_secs(), self.world.mouse_still) {
                self.world.welcome_back(away);
                self.tally_break();
            }
            if self.focus_until.is_some_and(|t| now_secs() >= t) { self.end_focus(true) }
            if self.hide_until.is_some_and(|t| now_secs() >= t) { self.show_pets() }
            if self.world.laser && self.world.mouse_still > LASER_IDLE {
                self.world.set_laser(false);
                self.build_tray();
            }
            self.check_for_updates();
            self.poll_calendar_feed();
            self.poll_sources();
        }
        self.poll_import();
        self.handle_menu_events(el);
        if let Some(a) = self.world.clicked_action.take() { self.clicked_action(a) }
        self.check_petted();
        if every(10) { self.watch_typing(every(30)) }
        if every(90) { self.watch_calls() }
        if every(60) { self.listen() }
        if every(1800) { self.check_battery() }
        if every(if self.world.perching() { 3 } else { 30 }) { self.watch_perch() }
        if every(150) {
            self.check_calendar();
            self.check_alarms();
            self.check_breaks();
        }

        let now = Instant::now();
        let dt = (now - self.last_tick).as_secs_f64().min(0.1);
        self.last_tick = now;
        let mouse = self.mouse_in_stage();
        self.world.shy = settings::avoid_cursor();
        self.world.step(dt, mouse, platform::seconds_since_key());
        self.fit_window();
        self.draw(dt);

        let hot = self.wants_mouse();
        if hot != self.hittest {
            self.hittest = hot;
            if let Some(g) = &self.gfx { let _ = g.window.set_cursor_hittest(hot); }
        }
    }

    fn draw(&mut self, dt: f64) {
        let Some(g) = &mut self.gfx else { return };
        // The slow part (decoding a clip that starts playing, rasterising a bubble) goes first, and the window
        // is moved or resized only after it, so that a window resized in place shows its new picture quickly.
        let _ = g.context.make_current(&g.surface);
        g.stage.prepare(&mut self.world, dt);
        self.apply_frame();
        if let (Some(g), Some(spare), Some(h)) = (&self.gfx, &mut self.spare, &self.handoff) {
            let _ = spare.context.make_current(&spare.surface);
            if h.frames >= SHRINK_AFTER_HIDING { spare.stage.invalidate() }
            spare.stage.match_anims(&g.stage);
            spare.stage.prepare(&mut self.world, 0.0);
            spare.render(&self.world);
        }
        if let Some(g) = &mut self.gfx { g.render(&self.world) }
        self.step_handoff();
    }

    /// Moves the window to where `layout` wants it; called by `draw` right before drawing. With a spare
    /// window, that one is sized (unseen) and takes over a few frames later (see Handoff).
    fn apply_frame(&mut self) {
        let Some(frame) = self.pending_frame else { return };
        let Some(spare) = &mut self.spare else {
            self.pending_frame = None;
            if let Some(g) = &mut self.gfx { g.set_frame(frame) }
            self.window_px = frame;
            return;
        };
        // A spare already on show can't be resized any more: the change waits until the handoff is over.
        if self.handoff.as_ref().is_some_and(|h| h.frames >= REVEAL_AFTER) { return }
        self.pending_frame = None;
        spare.set_frame(frame);
        self.handoff = Some(Handoff { frames: 0 });
    }

    /// Shows the spare window once it has drawn at its new size, then hides the old one behind it and swaps.
    fn step_handoff(&mut self) {
        let Some(h) = &mut self.handoff else { return };
        h.frames += 1;
        let frames = h.frames;
        let (Some(g), Some(spare)) = (&mut self.gfx, &mut self.spare) else { return };
        if frames == REVEAL_AFTER {
            platform::set_alpha(&spare.window, 1.0);
        } else if frames == HIDE_AFTER {
            platform::set_alpha(&g.window, 0.0);
            let _ = g.window.set_cursor_hittest(false);
            let _ = spare.window.set_cursor_hittest(self.hittest);
            std::mem::swap(g, spare);
            self.window_px = g.frame;
        } else if frames == SHRINK_AFTER_HIDING {
            let f = self.window_px;
            spare.set_frame(Rect::new(f.x, f.max_y() - 1.0, 1.0, 1.0));
        } else if frames == HANDOFF_DONE {
            let _ = spare.context.make_current(&spare.surface);
            spare.stage.release();
            self.handoff = None;
        }
    }

    /// Grows the window to the whole screen as soon as something goes (or is about to go) above the strip
    /// over the Dock, and shrinks it back once everything has stayed low for a moment.
    fn fit_window(&mut self) {
        let room = self.world.ground + COMPACT_HEIGHT * self.world.s;
        let need = if self.pointer.pressed.is_some() { f64::INFINITY } else { self.world.headroom() };
        let compact = if self.compact {
            need <= room
        } else if need <= room - 40.0 * self.world.s {
            self.low_since.get_or_insert_with(Instant::now).elapsed() >= SHRINK_AFTER
        } else {
            self.low_since = None;
            false
        };
        if compact != self.compact {
            self.compact = compact;
            self.low_since = None;
            self.layout();
        }
    }

    /// Focus time is up (`finished`) or was ended from the menu.
    fn end_focus(&mut self, finished: bool) {
        (self.focus_until, self.call_focus) = (None, false);
        self.tally_focus();
        self.world.end_focus(finished);
        // The well-done is the break, so the break count starts again.
        if finished { self.breaks.reset() }
        self.build_tray();
    }

    /// Every few seconds: pets go to bed when a call starts (unless already focusing) and wake when it ends,
    /// and hide while the screen is shared. During a call the window is kept out of screen captures too.
    fn watch_calls(&mut self) {
        let state = platform::call_state();
        if state.in_call { self.workday.last_call = now_secs() }
        if state.in_call != self.capture_hidden {
            self.capture_hidden = state.in_call;
            for g in self.gfx.iter().chain(self.spare.iter()) { platform::hide_from_capture(&g.window, state.in_call) }
        }
        if state.sharing != self.world.sharing {
            // Said while still sharing, so the pets know why they hid.
            if !state.sharing { self.world.set_fullscreen(platform::fullscreen_active() || self.world.tucked) }
            self.world.sharing = state.sharing;
            if state.sharing { self.world.set_fullscreen(true) }
            self.layout();
        }
        let seen = settings::focus_in_calls() && state.in_call;
        match self.calls.update(now_secs(), seen) {
            Some(true) if !self.world.focusing => {
                self.call_focus = true;
                self.world.start_focus("Shh… you're in a call 🤫");
                self.build_tray();
            }
            Some(false) if self.call_focus => {
                self.end_focus(false);
                self.world.tell("Call's over! 🐾");
            }
            _ => {}
        }
    }

    /// Where the front window is, for pets to perch on. A moment without one (PawPal itself is in front while a
    /// pet is clicked) keeps the last one, so perched pets don't drop off.
    fn watch_perch(&mut self) {
        let frame = settings::perch_on_windows().then(platform::front_window_frame).flatten();
        match frame {
            Some(r) => {
                self.perch_lost = None;
                self.world.perch = Some(self.global_to_stage(r));
            }
            None => {
                let lost = *self.perch_lost.get_or_insert_with(Instant::now);
                let keep = settings::perch_on_windows() && (self.pointer.pressed.is_some() || lost.elapsed() < PERCH_GRACE);
                if !keep { self.world.perch = None }
            }
        }
    }

    /// Every minute: a pet asks for the charger at 10% and 5% battery (it waits while another heads-up is out).
    fn check_battery(&mut self) {
        if self.world.pets.is_empty() || self.world.pets.iter().any(|p| p.activity == Remind) { return }
        let Some((percent, charging)) = platform::battery() else { return };
        if let Some(mark) = self.battery.due(percent, charging) { self.world.remind(&battery_text(mark)) }
    }

    /// The time of day and date, for the daily rhythm and seasonal touches.
    fn read_clock(&mut self) {
        let w = &mut self.world;
        (w.hour, w.bedtime) = (platform::local_hour(), settings::bedtime());
        let (month, day) = platform::local_date();
        w.month = month;
        // Real rain or snow, where the weather is followed, goes before the season's.
        w.touch = self.sources.touch().or_else(|| settings::seasonal().then(|| touch(month, day, w.hour)).flatten());
    }

    /// Every couple of seconds: whether music is playing. A call's sound doesn't count, and music counts as
    /// still playing for a few seconds after the last sound heard, since quiet bars between notes read as silence.
    fn listen(&mut self) {
        let now = now_secs();
        if settings::dance_to_music() && !self.calls.on && platform::audio_playing() { self.last_sound = now }
        self.world.music = now - self.last_sound < MUSIC_LINGER;
    }

    /// "⏰ Remind Me…": asks what and when, then a pet says it'll remember.
    fn remind_me(&mut self) {
        let Some(text) = platform::prompt_text("PawPal", "Remind me to…", "") else { return };
        let text = text.trim().to_string();
        if text.is_empty() { return }
        let mut ask = "When? For example: 20 min, 3:30 pm, tomorrow 9am";
        let at = loop {
            let Some(when) = platform::prompt_text("PawPal", ask, "15 min") else { return };
            let at = parse_when(&when, now_secs(), platform::local_hour()).or_else(|| quick_add::when(&when, &chrono::Local::now()));
            if let Some(at) = at { break at }
            ask = "Sorry, I didn't get that. Try 20 min, 1h 30m, 3:30 pm, tomorrow 9am or Friday 2pm.";
        };
        self.add_alarm(text, at);
    }

    /// Every few seconds: sends a pet out to suggest a break after a long while at the computer.
    /// It waits while a movie is on or another heads-up is out.
    fn check_breaks(&mut self) {
        let w = &self.world;
        let hold = w.pets.is_empty() || w.fullscreen || w.focusing || w.pets.iter().any(|p| p.activity == Remind);
        if self.breaks.due(now_secs(), w.mouse_still, settings::break_every(), hold) {
            self.world.remind(nudge_text());
        }
    }

    /// `check_fullscreen` is passed about once a second: listing every window costs more than the rest.
    fn watch_typing(&mut self, check_fullscreen: bool) {
        platform::note_frontmost();
        let fullscreen = if check_fullscreen { platform::fullscreen_active() || self.world.sharing || self.world.tucked } else { self.world.fullscreen };
        if fullscreen != self.world.fullscreen {
            self.world.set_fullscreen(fullscreen);
            self.layout();
        }
        if self.world.since_key < 1.0 { self.ask_for_accessibility_once() }
        let spot = if self.world.since_key < TYPING_PAUSE { platform::typing_spot() } else { None };
        self.world.typing_zone = spot.map(|(r, _)| self.global_to_stage(r));
        self.world.typing_zone_is_exact = spot.is_some_and(|s| s.1);
        if let (Some((rect, exact)), true, false) = (spot, self.world.since_key < 0.4, self.logged_typing) {
            self.logged_typing = true;
            let line = format!("app={} exact={exact} rect={rect:?} {}\n", platform::frontmost_app(), platform::describe_typing());
            eprintln!("PawPal typing spot: {line}");
            if let Some(dir) = skin::root().parent() { let _ = std::fs::write(dir.join("typing-debug.txt"), line); }
        }
        if self.world.since_key > TYPING_PAUSE { self.logged_typing = false }
    }

    /// The first time the user types, asks for Accessibility so pets can find the text cursor.
    /// Asked once per build: an ad-hoc signed rebuild makes macOS forget the permission.
    fn ask_for_accessibility_once(&mut self) {
        if !platform::has_accessibility_setting() || platform::accessibility_trusted() { return }
        let build = std::env::current_exe()
            .and_then(std::fs::metadata)
            .and_then(|m| m.modified())
            .map(|t| format!("{:?}", t))
            .unwrap_or_else(|_| "?".into());
        if settings::asked_accessibility().as_deref() == Some(build.as_str()) { return }
        settings::set_asked_accessibility(build);
        platform::request_accessibility();
    }

    /// Sizes the window to cover the screen from the menu bar (or, when compact, from a strip above the Dock)
    /// down to just over the Dock or taskbar.
    pub fn layout(&mut self) {
        let Some(g) = &self.gfx else { return };
        let k = g.window.scale_factor();
        let shelf = platform::shelf(settings::walk_area()).or_else(|| {
            let m = g.window.current_monitor().or_else(|| g.window.primary_monitor())?;
            let (p, s) = (m.position(), m.size());
            let screen = Rect::new(p.x as f64, p.y as f64, s.width as f64, s.height as f64);
            Some(platform::Shelf { screen, top: screen.y, ground: screen.max_y(), min_x: screen.min_x(), max_x: screen.max_x(), dock: None })
        });
        let Some(mut shelf) = shelf else { return };
        if self.world.fullscreen {
            // The Dock or taskbar is hidden, so the corner pets peek from is the screen's own.
            (shelf.ground, shelf.min_x, shelf.max_x, shelf.dock) = (shelf.screen.max_y(), shelf.screen.min_x(), shelf.screen.max_x(), None);
        }
        // Where the Dock doesn't span the whole screen, the window reaches down to the screen's bottom edge:
        // the Dock is a step up, and beside it pets stand on the real bottom of the screen.
        let corner_free = shelf.dock.is_some_and(|d| d.hi < shelf.screen.max_x() - 1.0 || d.lo > shelf.screen.min_x() + 1.0);
        let bottom = if corner_free { shelf.screen.max_y() } else { shelf.ground + 6.0 * k };
        let ground = (bottom - shelf.ground) / k;
        let top = if self.compact { (bottom - (ground + COMPACT_HEIGHT * self.world.s) * k).max(shelf.top) } else { shelf.top };
        let frame = Rect::new(shelf.screen.x, top, shelf.screen.w, bottom - top);
        if frame != self.wanted_px {
            self.wanted_px = frame;
            self.pending_frame = Some(frame);
        }
        let w = &mut self.world;
        w.ground = ground;
        w.below = if corner_free { (w.ground - 2.0).max(0.0) } else { 0.0 };
        (w.dock_start, w.dock_end) = match shelf.dock.filter(|_| corner_free) {
            Some(d) => ((d.lo - shelf.screen.x) / k, (d.hi - shelf.screen.x) / k),
            None => (f64::NEG_INFINITY, f64::INFINITY),
        };
        w.min_x = (shelf.min_x - shelf.screen.x) / k;
        w.max_x = (shelf.max_x - shelf.screen.x) / k;
        w.width = frame.w / k;
        // Pets live on the whole screen even while the window is compact (stage y counts up from the bottom).
        w.height = (bottom - shelf.top) / k;
        for i in 0..w.pets.len() {
            w.with_pet(i, |w, p| if p.activity != VisitCursor { p.x = w.clamp_x(p, p.x, 20.0) });
        }
        if let Some(g) = &self.gfx { g.window.request_redraw() }
    }

    // Tray and menus

    fn build_tray(&mut self) {
        let nodes = self.tray_menu();
        if self.tray.is_some() && nodes == self.tray_nodes { return }
        let (menu, cmds) = menus::materialize(&nodes, "t");
        self.commands.retain(|id, _| !id.as_ref().starts_with('t'));
        self.commands.extend(cmds);
        self.tray_nodes = nodes;
        match &self.tray {
            Some(tray) => tray.set_menu(Some(Box::new(menu))),
            None => {
                let mut b = TrayIconBuilder::new().with_menu(Box::new(menu)).with_tooltip("PawPal");
                if cfg!(target_os = "macos") { b = b.with_title("🐾") } else { b = b.with_icon(paw_icon()) }
                self.tray = b.build().map_err(|e| eprintln!("PawPal tray icon: {e}")).ok();
            }
        }
    }

    fn set_status(&self, text: &str) {
        let Some(tray) = &self.tray else { return };
        if cfg!(target_os = "macos") { tray.set_title(Some(text)) } else { let _ = tray.set_tooltip(Some(format!("PawPal {text}"))); }
    }

    fn pet_context_menu(&mut self, at: Point) {
        let Some(i) = self.pet_at(at).and_then(|id| self.world.index_of(id)) else { return };
        let p = &self.world.pets[i];
        // A pet that's out with a reminder offers to put it off first.
        let mut nodes = if self.telling(p.id).is_some() { menus::snooze_items() } else { vec![] };
        if !nodes.is_empty() { nodes.push(Node::Sep) }
        nodes.extend(menus::pet_menu(p));
        let (menu, cmds) = menus::materialize(&nodes, "c");
        self.commands.retain(|id, _| !id.as_ref().starts_with('c'));
        self.commands.extend(cmds);
        if let Some(g) = &self.gfx { platform::show_context_menu(&g.window, &menu) }
        platform::done_interacting();
    }

    fn handle_menu_events(&mut self, el: &ActiveEventLoop) {
        let presses = || global_hotkey::GlobalHotKeyEvent::receiver().try_iter().filter(|e| e.state == global_hotkey::HotKeyState::Pressed);
        let keys: Vec<char> = presses().filter_map(|e| self.hotkeys.as_ref()?.key(e.id)).collect();
        if keys.iter().filter(|k| **k == HIDE_KEY).count() % 2 == 1 {
            if self.world.tucked { self.show_pets() } else { self.hide_pets(None) }
        }
        if keys.contains(&NEXT_KEY) { self.tell_whats_next() }
        if keys.contains(&ADD_KEY) {
            self.quick_add();
            // Pressed again while it was asking: it was already there.
            presses().for_each(drop);
        }
        let events: Vec<MenuEvent> = MenuEvent::receiver().try_iter().collect();
        for e in events {
            if let Some(cmd) = self.commands.get(&e.id).cloned() {
                self.run_command(cmd, el);
                self.build_tray();
            }
        }
    }

    fn run_command(&mut self, cmd: Command, el: &ActiveEventLoop) {
        let w = &mut self.world;
        match cmd {
            Command::Do { pets, activity } => {
                if activity == Eat {
                    let only = (pets.len() == 1).then(|| pets[0]);
                    match only {
                        Some(id) => w.with_id(id, |w, p| w.feed_one(p)),
                        None => w.feed(),
                    }
                    return;
                }
                // Commanded play brings a ball or butterfly to each pet's own level when there isn't one.
                for id in pets { w.with_id(id, |w, p| w.start(p, activity, true)) }
            }
            Command::ComeHome(id) => w.with_id(id, |w, p| w.go_home(p, true)),
            Command::Trick { pet, trick } => w.with_id(pet, |w, p| { w.trick(p, trick); }),
            Command::FeedPet(id) => w.with_id(id, |w, p| w.feed_one(p)),
            Command::FeedAll => w.feed(),
            Command::Treat => w.treat(),
            Command::ThrowBall => w.throw_ball(),
            Command::ReleaseButterfly => w.release_butterfly(),
            Command::ToggleLaser => w.set_laser(!w.laser),
            Command::HidePets(minutes) => self.hide_pets(minutes),
            Command::ShowPets => self.show_pets(),
            Command::WhatsNext => self.tell_whats_next(),
            Command::QuickAdd => self.quick_add(),
            Command::AskPet => self.ask_pet(),
            Command::ToggleAsking => self.toggle_asking(),
            Command::Snooze(minutes) => self.snooze(minutes),
            Command::RemindMe => self.remind_me(),
            Command::JotDown => self.jot_down(),
            Command::DoneTodo(id) => self.done_todo(id),
            Command::Focus(n) => {
                self.focus_until = Some(now_secs() + n as f64 * 60.0);
                self.call_focus = false;
                self.workday.focus_started = Some(now_secs());
                self.world.start_focus(&format!("Shh… focus time 🎯 See you in {n} min"));
                self.build_tray();
            }
            Command::ToggleCallFocus => settings::set_focus_in_calls(!settings::focus_in_calls()),
            Command::ToggleMusic => settings::set_dance_to_music(!settings::dance_to_music()),
            Command::TogglePerch => {
                settings::set_perch_on_windows(!settings::perch_on_windows());
                self.watch_perch();
            }
            Command::ToggleSeasonal => {
                settings::set_seasonal(!settings::seasonal());
                self.read_clock();
            }
            Command::EndFocus => self.end_focus(false),
            Command::CancelAlarm(id) => settings::set_alarms(settings::alarms().into_iter().filter(|a| a.id != id).collect()),
            Command::Rename(id) => self.rename(id),
            Command::Flip(name) => settings::toggle_flipped(&name),
            Command::RemindPose { skin: name, clip } => {
                match pet_file::update(&skin::root().join(&name), |pet| pet.remind = clip) {
                    Ok(()) => self.reload_skins(),
                    Err(e) => { platform::alert("Couldn't save the reminder pose", &e, &["OK"], true); }
                }
            }
            Command::Coat { pet, coat } => {
                self.world.with_id(pet, |w, p| {
                    if p.coat == coat { return }
                    p.coat = coat;
                    p.say(if coat == Coat::Natural { "Back to my old self~ ✨" } else { "Ta-da! New scales ✨" }, 2.4);
                    for k in 0..6 {
                        let a = k as f64 * std::f64::consts::PI / 3.0;
                        let at = crate::support::pt(p.x, w.ground + p.y + p.size.height * 0.5);
                        w.emit_with("✨", at, 13.0, crate::support::pt(a.cos() * 50.0 * w.s, a.sin() * 40.0 * w.s + 20.0 * w.s), 0.9);
                    }
                });
                self.save_pets();
            }
            Command::Import { skin, action } => self.import_clip_ui(skin, action),
            Command::Remove(id) => self.remove_pet(id),
            Command::Share(name) => self.share_pet(&name),
            Command::ImportShared => self.import_shared_ui(),
            Command::Adopt(name) => self.adopt(&name),
            Command::OpenClips => platform::open(skin::root()),
            Command::Scale(v) => settings::set_scale(v),
            Command::Walk(v) => {
                settings::set_walk_area(v);
                self.layout();
            }
            Command::AllowAccessibility => platform::request_accessibility(),
            Command::ToggleVisit => settings::set_visit_idle_cursor(!settings::visit_idle_cursor()),
            Command::ToggleAvoidCursor => settings::set_avoid_cursor(!settings::avoid_cursor()),
            Command::ToggleAuto => settings::set_auto(!settings::auto()),
            Command::ToggleCalendar => settings::set_calendar_heads_ups(!settings::calendar_heads_ups()),
            Command::ToggleAgenda => settings::set_morning_agenda(!settings::morning_agenda()),
            Command::ToggleFocusOffers => settings::set_focus_offers(!settings::focus_offers()),
            Command::ToggleBackToBack => settings::set_back_to_back(!settings::back_to_back()),
            Command::ToggleLateNudges => settings::set_late_nudges(!settings::late_nudges()),
            Command::ToggleWeekly => settings::set_weekly_summary(!settings::weekly_summary()),
            Command::SetCalendarLink => self.set_calendar_link(),
            Command::ToggleClaude => self.toggle_claude(),
            Command::ConnectGitHub => self.connect_github(),
            Command::ConnectForgejo => self.connect_forgejo(),
            Command::DisconnectForge(name) => self.disconnect_forge(&name),
            Command::ConnectTodoist => self.connect_todoist(),
            Command::DisconnectTodoist => self.disconnect_todoist(),
            Command::ToggleReminders => self.toggle_reminders(),
            Command::SetTown => self.set_town(),
            Command::TogglePlugin(id) => self.toggle_plugin(&id),
            Command::OpenPlugins => {
                let _ = std::fs::create_dir_all(plugins::root());
                platform::open(plugins::root());
            }
            Command::WrapUp(h) => settings::set_wrap_up(h),
            Command::BreakEvery(n) => settings::set_break_every(n),
            Command::Bedtime(h) => {
                settings::set_bedtime(h);
                self.world.bedtime = h;
            }
            Command::ToggleLogin => {
                if let Some(l) = login_item() {
                    let on = l.is_enabled().unwrap_or(false);
                    let r = if on { l.disable() } else { l.enable() };
                    if let Err(e) = r { eprintln!("PawPal login item: {e}") }
                    self.login_enabled = l.is_enabled().ok();
                }
            }
            Command::ToggleUpdates => {
                settings::set_check_updates(!settings::check_updates());
                self.next_update_check = 0.0;
            }
            Command::OpenPage(url) => platform::open(url),
            Command::About => self.about(),
            Command::Quit => {
                self.save_pets();
                el.exit();
            }
        }
    }

    // Pets

    fn load_pets(&mut self) {
        let mut saved: Vec<PetSave> = settings::pets().into_iter().filter(|s| s.skin.as_ref().is_some_and(|k| self.skins.contains_key(k))).collect();
        if saved.is_empty() {
            if let Some(first) = self.skins.keys().next().cloned() {
                let species = self.species_for(&first);
                saved = vec![PetSave { name: first.clone(), species, skin: Some(first), hunger: 20.0, energy: 85.0, happiness: 70.0, coat: Coat::Natural }];
            }
        }
        for s in saved { self.add_pet(s); }
        self.save_pets();
    }

    /// The species a skin declares (pet.json or species.txt), or else asks the user.
    fn species_for(&self, skin: &str) -> Species {
        let Some(k) = self.skins.get(skin) else { return Species::Cat };
        k.pet.base.unwrap_or_else(|| Self::ask_species(k))
    }

    /// Asks what kind of animal a newly adopted pet is: one of the built-in species, or a new kind
    /// that acts like a cat or a dog. The answer goes in the skin's pet.json so it's asked only once;
    /// a dismissed dialog means a cat, and is asked again next time.
    fn ask_species(skin: &Skin) -> Species {
        let ask = format!("What kind of animal is {}?\nCat, dog, snake, fox, T-rex or dragon — or name a new kind, like “Axolotl”.", skin.name);
        let Some(Some(answer)) = platform::prompt_text("PawPal", &ask, "Cat").map(|a| pet_file::kind_from(&a)) else { return Species::Cat };
        let (species, kind) = match answer {
            Ok(species) => (species, None),
            Err(kind) => {
                let like = platform::alert("PawPal", &format!("Does a {kind} act more like a cat or a dog?"), &["🐱 Like a cat", "🐶 Like a dog"], false);
                (if like == Some(1) { Species::Dog } else { Species::Cat }, Some(kind))
            }
        };
        let _ = pet_file::update(&skin::root().join(&skin.name), |pet| {
            pet.base = Some(species);
            if kind.is_some() { pet.kind = kind }
        });
        species
    }

    fn add_pet(&mut self, s: PetSave) -> u64 {
        let id = self.next_id;
        self.next_id += 1;
        let mut p = Pet::new(id, s.name, s.species, s.skin.and_then(|k| self.skins.get(&k).cloned()));
        p.hunger = s.hunger;
        p.energy = s.energy;
        p.happiness = s.happiness;
        p.coat = s.coat;
        p.x = self.world.random_x();
        p.facing = if chance(0.5) { 1.0 } else { -1.0 };
        self.world.pets.push(p);
        id
    }

    fn remove_pet(&mut self, id: u64) {
        self.stage_mut(|s| s.forget(id));
        self.world.pets.retain(|p| p.id != id);
        self.save_pets();
    }

    pub fn adopt(&mut self, skin: &str) {
        let species = self.species_for(skin);
        let id = self.add_pet(PetSave { name: skin.into(), species, skin: Some(skin.into()), hunger: 10.0, energy: 90.0, happiness: 80.0, coat: Coat::Natural });
        self.world.with_id(id, |_, p| p.say(format!("Hi! I'm {skin}!"), 3.0));
        self.save_pets();
    }

    fn rename(&mut self, id: u64) {
        let Some(i) = self.world.index_of(id) else { return };
        let old = self.world.pets[i].name.clone();
        let Some(name) = platform::prompt_text("PawPal", &format!("Rename {old}"), &old) else { return };
        let name = name.trim().to_string();
        if name.is_empty() { return }
        if let Some(i) = self.world.index_of(id) {
            let p = &mut self.world.pets[i];
            p.say(format!("I'm {name} now!"), 2.6);
            p.name = name;
            self.save_pets();
        }
    }

    fn save_pets(&self) {
        if self.gfx.is_none() { return } // nothing was loaded, so don't overwrite what's saved
        settings::set_pets(
            self.world
                .pets
                .iter()
                .map(|p| PetSave {
                    name: p.name.clone(),
                    species: p.species,
                    skin: p.skin.as_ref().map(|s| s.name.clone()),
                    hunger: p.hunger,
                    energy: p.energy,
                    happiness: p.happiness,
                    coat: p.coat,
                })
                .collect(),
        );
    }
}

/// The global shortcuts, each with ⌃⌥ on a Mac and Ctrl+Alt elsewhere: hide the pets or bring them back, quick
/// add, and what's next. The letters stay clear of those that type a character with AltGr on common keyboards.
const HIDE_KEY: char = 'P';
const ADD_KEY: char = 'J';
const NEXT_KEY: char = 'K';

/// The global shortcuts that could be set up; another app may have some of them.
struct Hotkeys {
    /// Keeps them registered.
    _manager: global_hotkey::GlobalHotKeyManager,
    ids: Vec<(u32, char)>,
}

impl Hotkeys {
    fn key(&self, id: u32) -> Option<char> { self.ids.iter().find(|(i, _)| *i == id).map(|(_, k)| *k) }
}

fn register_hotkeys() -> Option<Hotkeys> {
    use global_hotkey::hotkey::{Code, HotKey, Modifiers};
    let manager = global_hotkey::GlobalHotKeyManager::new().map_err(|e| eprintln!("PawPal shortcut: {e}")).ok()?;
    let mut ids = Vec::new();
    for (key, code) in [(HIDE_KEY, Code::KeyP), (ADD_KEY, Code::KeyJ), (NEXT_KEY, Code::KeyK)] {
        let k = HotKey::new(Some(Modifiers::CONTROL | Modifiers::ALT), code);
        match manager.register(k) {
            Ok(()) => ids.push((k.id(), key)),
            Err(e) => eprintln!("PawPal shortcut {key}: {e}"),
        }
    }
    Some(Hotkeys { _manager: manager, ids })
}

impl App {
    /// How a shortcut is written in the menu, if it's set up.
    pub(super) fn hotkey_label(&self, key: char) -> Option<String> {
        self.hotkeys.as_ref()?.ids.iter().any(|(_, k)| *k == key).then(|| format!("{}{key}", if cfg!(target_os = "macos") { "⌃⌥" } else { "Ctrl+Alt+" }))
    }

    /// Puts the pets away in the corner, out of sight, for `minutes` (or until brought back).
    fn hide_pets(&mut self, minutes: Option<u32>) {
        self.hide_until = Some(minutes.map_or(f64::INFINITY, |m| now_secs() + m as f64 * 60.0));
        self.world.set_laser(false);
        self.world.tucked = true;
        self.world.set_fullscreen(true);
        self.layout();
        self.build_tray();
    }

    fn show_pets(&mut self) {
        self.hide_until = None;
        // Said while still tucked away, so the pets know why they hid; a movie still playing keeps them in the corner.
        self.world.set_fullscreen(platform::fullscreen_active() || self.world.sharing);
        self.world.tucked = false;
        self.layout();
        self.build_tray();
    }

    /// Once a day (and at launch): asks GitHub in the background whether there's a newer PawPal,
    /// and picks up the answer when it comes.
    fn check_for_updates(&mut self) {
        if let Some(rx) = &self.update_rx {
            let Ok(latest) = rx.try_recv() else { return };
            self.update_rx = None;
            self.update_checked |= latest.is_some();
            self.update = updates::newer_than_this(latest);
            self.build_tray();
        }
        if !settings::check_updates() || now_secs() < self.next_update_check { return }
        self.next_update_check = now_secs() + updates::CHECK_EVERY;
        let (tx, rx) = std::sync::mpsc::channel();
        self.update_rx = Some(rx);
        std::thread::spawn(move || { let _ = tx.send(updates::fetch_latest()); });
    }

    /// Shows the version and who made PawPal, with a way to its web page, or to the newer version if there is one.
    fn about(&mut self) {
        let mut text = format!(
            "Version {}\n\n{}\n\nMade by anggiedwarsa\n{}",
            env!("CARGO_PKG_VERSION"),
            env!("CARGO_PKG_DESCRIPTION"),
            updates::WEBSITE,
        );
        match &self.update {
            Some(r) => {
                text += &format!("\n\nPawPal {} is out!", r.version);
                if platform::alert("About PawPal", &text, &["Download Update", "Close"], false) == Some(0) { platform::open(&r.url) }
            }
            None => {
                if self.update_checked { text += "\n\nYou have the latest version." }
                match platform::alert("About PawPal", &text, &["Check for Updates", "Visit Website", "Close"], false) {
                    Some(0) => self.check_now(),
                    Some(1) => platform::open(updates::WEBSITE),
                    _ => {}
                }
            }
        }
    }

    /// "Check for Updates" in About: asks GitHub right away (even with the daily check off) and says what it found.
    fn check_now(&mut self) {
        let Some(latest) = updates::fetch_latest() else {
            let text = "PawPal couldn't reach GitHub. Check your internet connection and try again.";
            platform::alert("Couldn't check for updates", text, &["OK"], true);
            return;
        };
        self.update_checked = true;
        self.update = updates::newer_than_this(Some(latest));
        self.build_tray();
        let current = env!("CARGO_PKG_VERSION");
        match &self.update {
            Some(r) => {
                let text = format!("You have version {current}. Download the new one from its release page.");
                if platform::alert(&format!("PawPal {} is out!", r.version), &text, &["Download Update", "Later"], false) == Some(0) { platform::open(&r.url) }
            }
            None => { platform::alert("You're up to date", &format!("PawPal {current} is the latest version."), &["OK"], false); }
        }
    }
}

const ICON_PNG: &[u8] = include_bytes!("../../assets/icon.png");

/// The app icon, for trays that need a picture (Windows and Linux).
fn paw_icon() -> tray_icon::Icon {
    let img = image::load_from_memory(ICON_PNG).expect("bundled icon").to_rgba8();
    let img = image::imageops::resize(&img, 64, 64, image::imageops::FilterType::Triangle);
    tray_icon::Icon::from_rgba(img.into_raw(), 64, 64).expect("valid icon")
}

/// Seconds since the epoch.
pub fn now_secs() -> f64 { std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0.0, |d| d.as_secs_f64()) }
