//! macOS regression reproducer for the immediate repaint lost by baseview's waker.
//! Run once without arguments and once with `--fix`. The fixed case must render
//! follow-up frames without receiving any mouse or keyboard input.
use egui_baseview::{App, EguiWindow, EguiWindowSettings, Frame};
use objc2::{
    msg_send,
    runtime::{AnyClass, AnyObject},
};
use std::{
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
    time::Duration,
};
#[link(name = "Cocoa", kind = "framework")]
unsafe extern "C" {}
#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    static kCFRunLoopDefaultMode: *const std::ffi::c_void;
    fn CFRunLoopRunInMode(
        mode: *const std::ffi::c_void,
        seconds: f64,
        return_after_source: bool,
    ) -> i32;
}
struct Check {
    frames: Arc<AtomicUsize>,
    fix: bool,
}
impl App for Check {
    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut Frame) {
        let count = self.frames.fetch_add(1, Ordering::Relaxed);
        ui.label(format!("Frame {count}"));
        // Model a click that needs a subsequent frame to display its result.
        if count == 0 {
            ui.ctx().request_repaint();
        }
        if self.fix && ui.ctx().has_requested_repaint() {
            frame.baseview_window().request_redraw();
        }
    }
}
fn main() {
    unsafe {
        let app: *mut AnyObject =
            msg_send![AnyClass::get(c"NSApplication").unwrap(), sharedApplication];
        let _: () = msg_send![app, finishLaunching];
    }
    let frames = Arc::new(AtomicUsize::new(0));
    let fix = std::env::args().any(|a| a == "--fix");
    let window = EguiWindow::create(
        EguiWindowSettings::new().with_title("VoltMaster repaint check"),
        Check {
            frames: frames.clone(),
            fix,
        },
    )
    .unwrap();
    window.show().unwrap();
    std::thread::sleep(Duration::from_millis(10));
    unsafe {
        CFRunLoopRunInMode(kCFRunLoopDefaultMode, 0.5, false);
    }
    let rendered = frames.load(Ordering::Relaxed);
    println!("fix={fix}, frames={rendered}");
    if fix {
        assert!(rendered >= 2, "the requested follow-up frame was lost");
    } else {
        assert_eq!(rendered, 1, "upstream repaint behavior changed");
    }
    drop(window);
}
