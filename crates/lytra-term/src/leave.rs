use winit::event_loop::{ActiveEventLoop, ControlFlow};

/// Ends the app now. On Windows, winit waits once more before it looks at
/// `exit`: with nothing else going on, until the mouse moves.
pub fn leave(event_loop: &ActiveEventLoop) {
    event_loop.exit();
    event_loop.set_control_flow(ControlFlow::Poll);
}

// The others need a screen, and the Mac the main thread.
#[cfg(all(test, windows))]
mod tests {
    use std::sync::mpsc;
    use std::time::Duration;

    use winit::application::ApplicationHandler;
    use winit::event::WindowEvent;
    use winit::event_loop::{EventLoop, EventLoopProxy};
    use winit::platform::run_on_demand::EventLoopExtRunOnDemand;
    use winit::platform::windows::EventLoopBuilderExtWindows;
    use winit::window::WindowId;

    use super::*;

    /// Asks to leave as it starts, or later, when it is waiting.
    struct Quiet {
        at_start: bool,
        asked: bool,
    }

    impl ApplicationHandler<()> for Quiet {
        fn resumed(&mut self, event_loop: &ActiveEventLoop) {
            if self.at_start {
                event_loop.exit();
            }
        }

        fn user_event(&mut self, _: &ActiveEventLoop, (): ()) {
            self.asked = true;
        }

        fn window_event(&mut self, _: &ActiveEventLoop, _: WindowId, _: WindowEvent) {}

        fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
            event_loop.set_control_flow(ControlFlow::Wait);
            if self.asked || event_loop.exiting() {
                leave(event_loop);
            }
        }
    }

    #[test]
    fn it_leaves_although_nothing_else_happens() {
        let (done, left) = mpsc::channel();
        std::thread::spawn(move || {
            // One for both: winit makes no more than one.
            let mut event_loop = EventLoop::<()>::with_user_event()
                .with_any_thread(true)
                .build()
                .expect("an event loop");
            let proxy: EventLoopProxy<()> = event_loop.create_proxy();
            let mut app = Quiet { at_start: true, asked: false };
            event_loop.run_app_on_demand(&mut app).expect("it runs");
            done.send("at the start").expect("the test waits");
            std::thread::spawn(move || {
                std::thread::sleep(Duration::from_millis(200));
                proxy.send_event(()).expect("it still runs");
            });
            let mut app = Quiet { at_start: false, asked: false };
            event_loop.run_app_on_demand(&mut app).expect("it runs");
            done.send("later").expect("the test waits");
        });
        for when in ["at the start", "later"] {
            assert_eq!(left.recv_timeout(Duration::from_secs(10)), Ok(when), "{when}");
        }
    }
}
