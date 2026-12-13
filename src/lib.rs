mod checksums;
mod helper;
mod ui;

use helper::{Event, Mode, Session};
use mod_api::*;
use std::sync::{Mutex, MutexGuard, OnceLock};
use std::time::{Duration, Instant};

#[derive(Default)]
struct State {
    ui: ui::Ui,
    session: Option<Session>,
    local_world: bool,
    share_requested: bool,
    invitation: String,
    connect: Option<String>,
    connect_started: Option<Instant>,
    joined: bool,
    status: Option<&'static str>,
    error: Option<String>,
}

fn state() -> MutexGuard<'static, State> {
    static STATE: OnceLock<Mutex<State>> = OnceLock::new();
    STATE
        .get_or_init(Mutex::default)
        .lock()
        .unwrap_or_else(|e| e.into_inner())
}

impl State {
    fn dismiss_dialog(&mut self) {
        if self
            .session
            .as_ref()
            .is_some_and(|session| session.mode == Mode::Join)
            && !self.joined
        {
            self.stop();
        }
        self.ui.close();
    }

    fn stop(&mut self) {
        self.session = None;
        self.share_requested = false;
        self.invitation.clear();
        self.connect = None;
        self.connect_started = None;
        self.joined = false;
        self.status = None;
        self.error = None;
    }

    fn fail(&mut self, message: impl Into<String>) {
        self.stop();
        self.error = Some(message.into());
    }

    fn poll(&mut self) {
        loop {
            let Some(session) = self.session.as_ref() else {
                return;
            };
            match session.events.try_recv() {
                Ok(Event::Ready(value)) => match session.mode {
                    Mode::Host => {
                        self.invitation = value;
                        self.status = Some("tailcat.status.sharing");
                    }
                    Mode::Join => {
                        self.connect = Some(value);
                        self.status = Some("tailcat.status.connecting");
                    }
                },
                Ok(Event::Error(error)) => {
                    self.fail(error);
                    return;
                }
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    self.fail("Tailcat helper exited unexpectedly");
                    return;
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => return,
            }
        }
    }
}

/// Game actions unavailable through this build's public mod API.
pub enum NativeAction {
    None,
    Share,
    Connect(String),
}

/// Called only by the render-frame mixin, on the primary client thread.
pub fn native_frame(local_world: bool, connected_world: bool, on_title: bool) -> NativeAction {
    let mut state = state();
    state.local_world = local_world;
    state.poll();
    if let Some(session) = &state.session {
        match session.mode {
            Mode::Host if !local_world => state.stop(),
            Mode::Join if connected_world => state.joined = true,
            Mode::Join if state.joined => state.stop(),
            Mode::Join
                if state
                    .connect_started
                    .is_some_and(|t| t.elapsed() > Duration::from_secs(60)) =>
            {
                state.fail("The server connection did not complete");
            }
            _ => {}
        }
    }
    let requested = std::mem::take(&mut state.share_requested);
    if requested && !local_world {
        state.fail("Open a singleplayer world first");
    }
    if requested && local_world {
        return NativeAction::Share;
    }
    if let Some(address) = state.connect.take() {
        if !on_title {
            state.fail("Return to the title screen before joining");
        } else {
            state.connect_started = Some(Instant::now());
            state.ui.close();
            return NativeAction::Connect(address);
        }
    }
    NativeAction::None
}

pub fn native_connect_result(result: Result<(), String>) {
    if result.is_err() {
        state().fail("Horizon refused the server connection");
    }
}

/// A separate callback keeps the state mutex out of the game's LAN-opening operation.
pub fn native_share_result(port: Result<u16, String>) {
    let mut state = state();
    match port {
        Ok(port) if port != 0 && state.local_world => {
            state.session = Some(Session::start(Mode::Host, format!("127.0.0.1:{port}")));
            state.status = Some("tailcat.status.starting");
        }
        _ => state.fail("Horizon could not publish this world to LAN"),
    }
}

fn tr(key: &str) -> Text {
    Text::translate(key, Vec::new())
}

#[derive(Default)]
struct Tailcat;

#[mod_api::horizon_mod]
impl Hooks for Tailcat {
    fn client_tick_post(&self, _: &mut dyn ClientHost, _: &mut ClientTickPostEvent) {
        state().poll();
    }

    fn client_stopping(&self, _: &mut dyn ClientHost, _: &mut ClientStoppingEvent) {
        state().stop();
    }

    fn screen_render_pre(&self, _: &dyn ClientHost, event: &mut ScreenRenderPreEvent<'_>) -> Flow {
        if state().ui.is_open_on(event.screen.id) {
            Flow::Cancel
        } else {
            Flow::Continue
        }
    }

    fn screen_render_post(&self, host: &dyn ClientHost, event: &mut ScreenRenderPostEvent<'_>) {
        ui::render(&mut state(), host, event);
    }

    fn screen_mouse_button_pressed_pre(
        &self,
        host: &dyn ClientHost,
        event: &mut ScreenMouseButtonPressedPreEvent<'_>,
    ) -> Flow {
        ui::mouse(&mut state(), host, event)
    }

    fn screen_mouse_button_released_pre(
        &self,
        _: &dyn ClientHost,
        event: &mut ScreenMouseButtonReleasedPreEvent<'_>,
    ) -> Flow {
        let mut state = state();
        if state.ui.is_open_on(event.screen.id) {
            state.ui.widgets.mouse_released(event.button);
            Flow::Cancel
        } else {
            Flow::Continue
        }
    }

    fn screen_mouse_dragged_pre(
        &self,
        host: &dyn ClientHost,
        event: &mut ScreenMouseDraggedPreEvent<'_>,
    ) -> Flow {
        let mut state = state();
        if state.ui.is_open_on(event.screen.id) {
            state
                .ui
                .widgets
                .mouse_dragged(host, event.screen.mouse, event.button);
            Flow::Cancel
        } else {
            Flow::Continue
        }
    }

    fn screen_mouse_scrolled_pre(
        &self,
        _: &dyn ClientHost,
        event: &mut ScreenMouseScrolledPreEvent<'_>,
    ) -> Flow {
        if state().ui.is_open_on(event.screen.id) {
            Flow::Cancel
        } else {
            Flow::Continue
        }
    }

    fn screen_key_pressed_pre(
        &self,
        host: &dyn ClientHost,
        event: &mut ScreenKeyPressedPreEvent<'_>,
    ) -> Flow {
        ui::key(&mut state(), host, event)
    }

    fn screen_char_typed_pre(
        &self,
        host: &dyn ClientHost,
        event: &mut ScreenCharTypedPreEvent<'_>,
    ) -> Flow {
        let mut state = state();
        if state.ui.is_open_on(event.screen.id) {
            state.ui.widgets.char_typed(host, event.c);
            Flow::Cancel
        } else {
            Flow::Continue
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn replacing_a_session_cancels_it_and_ignores_its_late_reply() {
        let mut state = State::default();
        let (old, old_events, old_canceled) = Session::fake(Mode::Host);
        state.session = Some(old);
        state.stop();
        assert!(old_canceled.try_recv().is_ok());
        let (new, new_events, new_canceled) = Session::fake(Mode::Host);
        state.session = Some(new);
        assert!(
            old_events
                .try_send(Event::Ready("mcl1_OLD".into()))
                .is_err()
        );
        new_events
            .try_send(Event::Ready("mcl1_NEW".into()))
            .unwrap();
        state.poll();
        assert_eq!(state.invitation, "mcl1_NEW");
        new_events.try_send(Event::Error("failed".into())).unwrap();
        state.poll();
        assert!(state.session.is_none());
        assert!(state.invitation.is_empty());
        assert_eq!(state.error.as_deref(), Some("failed"));
        assert!(new_canceled.try_recv().is_ok());
    }

    #[test]
    fn closing_a_join_dialog_cancels_startup_but_preserves_a_host_share() {
        let mut state = State::default();
        let (join, events, canceled) = Session::fake(Mode::Join);
        state.session = Some(join);
        state.connect = Some("127.0.0.1:1234".into());
        state.dismiss_dialog();
        assert!(canceled.try_recv().is_ok());
        assert!(state.connect.is_none());
        assert!(
            events
                .try_send(Event::Ready("127.0.0.1:5678".into()))
                .is_err()
        );
        let (host, _events, canceled) = Session::fake(Mode::Host);
        state.session = Some(host);
        state.invitation = "mcl1_ACTIVE".into();
        state.dismiss_dialog();
        assert!(state.session.is_some());
        assert_eq!(state.invitation, "mcl1_ACTIVE");
        assert!(canceled.try_recv().is_err());
    }
}
