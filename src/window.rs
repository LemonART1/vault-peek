//! Native window around the system WebView2 runtime: no browser chrome, no console.

use std::{
    path::{Path, PathBuf},
    process::Command,
    sync::atomic::{AtomicBool, Ordering},
    time::{Duration, Instant},
};

use tao::{
    dpi::LogicalSize,
    event::{Event, WindowEvent},
    event_loop::{ControlFlow, EventLoopBuilder},
    platform::run_return::EventLoopExtRunReturn,
    window::{Icon, WindowBuilder},
};
use wry::{DragDropEvent, NewWindowResponse, WebContext, WebViewBuilder};

const ICON: &[u8] = include_bytes!("../assets/icon-256.png");
const LINKS: [&str; 2] = ["https://modvault.space", "https://vault3d.app"];

enum Signal {
    Dragging(bool),
    Refresh,
}

fn window_icon() -> Option<Icon> {
    let image = image::load_from_memory(ICON).ok()?.into_rgba8();
    let (width, height) = image.dimensions();
    Icon::from_rgba(image.into_raw(), width, height).ok()
}

fn open_link(url: &str) {
    if LINKS.iter().any(|allowed| {
        url == *allowed
            || url
                .strip_prefix(allowed)
                .is_some_and(|rest| rest.starts_with(['/', '?', '#']))
    }) {
        // Only the two allow-listed https addresses reach the shell.
        let _ = Command::new("rundll32.exe")
            .args(["url.dll,FileProtocolHandler", url])
            .spawn();
    }
}

/// Runs the window until it is closed or `stop` is raised. `on_drop` receives
/// real file system paths dropped onto the window.
pub fn run(
    url: &str,
    data_dir: &Path,
    stop: &AtomicBool,
    on_drop: impl Fn(Vec<PathBuf>) + 'static,
) -> Result<(), String> {
    let mut events = EventLoopBuilder::<Signal>::with_user_event().build();
    let proxy = events.create_proxy();
    let window = WindowBuilder::new()
        .with_title("Vault Peek")
        .with_inner_size(LogicalSize::new(1280.0, 800.0))
        .with_min_inner_size(LogicalSize::new(720.0, 480.0))
        .with_window_icon(window_icon())
        .build(&events)
        .map_err(|error| error.to_string())?;
    let mut context = WebContext::new(Some(data_dir.to_path_buf()));
    let origin = url.split('?').next().unwrap_or(url).to_owned();
    let webview = WebViewBuilder::new_with_web_context(&mut context)
        .with_url(url)
        .with_background_color((11, 11, 12, 255))
        .with_devtools(cfg!(debug_assertions))
        .with_hotkeys_zoom(false)
        .with_navigation_handler(move |target| target.starts_with(&origin))
        .with_new_window_req_handler(|target, _| {
            open_link(&target);
            NewWindowResponse::Deny
        })
        .with_drag_drop_handler(move |event| {
            match event {
                DragDropEvent::Enter { .. } => {
                    let _ = proxy.send_event(Signal::Dragging(true));
                }
                DragDropEvent::Leave => {
                    let _ = proxy.send_event(Signal::Dragging(false));
                }
                DragDropEvent::Drop { paths, .. } => {
                    let _ = proxy.send_event(Signal::Dragging(false));
                    on_drop(paths);
                    let _ = proxy.send_event(Signal::Refresh);
                }
                _ => {}
            }
            true
        })
        .build(&window)
        .map_err(|error| error.to_string())?;
    events.run_return(|event, _, flow| {
        *flow = ControlFlow::WaitUntil(Instant::now() + Duration::from_millis(200));
        if stop.load(Ordering::Relaxed) {
            *flow = ControlFlow::Exit;
            return;
        }
        match event {
            Event::WindowEvent {
                event: WindowEvent::CloseRequested,
                ..
            } => *flow = ControlFlow::Exit,
            Event::UserEvent(Signal::Dragging(on)) => {
                let _ = webview
                    .evaluate_script(&format!("document.body.classList.toggle('dragging', {on})"));
            }
            Event::UserEvent(Signal::Refresh) => {
                let _ = webview.evaluate_script("window.vpRefresh && window.vpRefresh()");
            }
            _ => {}
        }
    });
    Ok(())
}
