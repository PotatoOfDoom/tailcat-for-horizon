use super::*;
use mod_api::client::widgets::{Button, Outcome, TextField, WidgetId, Widgets};

#[derive(Default)]
pub(super) struct Ui {
    pub widgets: Widgets,
    origin: Option<String>,
    rect: Option<[f32; 4]>,
    field: Option<WidgetId>,
    start: Option<WidgetId>,
    copy: Option<WidgetId>,
    stop: Option<WidgetId>,
    back: Option<WidgetId>,
}

impl Ui {
    pub fn close(&mut self) {
        *self = Self::default();
    }
    pub fn is_open_on(&self, screen: &str) -> bool {
        self.origin.as_deref() == Some(screen)
    }

    fn layout(&mut self, rect: [f32; 4], host_mode: bool, host: &dyn ClientHost) {
        if self.rect == Some(rect) {
            return;
        }
        let value = self
            .field
            .and_then(|id| self.widgets.text_field(id))
            .map(|f| f.value().to_owned())
            .unwrap_or_default();
        self.rect = Some(rect);
        self.widgets = Widgets::new();
        let [x, y, w, h] = rect;
        let width = (w - 24.0).clamp(100.0, 320.0);
        let x = x + (w - width) / 2.0;
        let y = y + (h / 2.0 - 45.0).max(68.0);
        let mut field = TextField::new([x, y, width, 20.0], 8192);
        field.set_value(&value);
        field.message = host
            .text_string(&tr("tailcat.invitation"))
            .unwrap_or_default();
        field.active = !host_mode;
        self.field = Some(self.widgets.add_text_field(field));
        self.start = Some(self.widgets.add_button(Button::new(
            [x, y + 28.0, width, 20.0],
            tr(if host_mode {
                "tailcat.share"
            } else {
                "tailcat.join"
            }),
        )));
        self.copy = Some(self.widgets.add_button(Button::new(
            [x, y + 52.0, width / 2.0 - 2.0, 20.0],
            tr("tailcat.copy"),
        )));
        self.stop = Some(self.widgets.add_button(Button::new(
            [x + width / 2.0 + 2.0, y + 52.0, width / 2.0 - 2.0, 20.0],
            tr("tailcat.stop"),
        )));
        self.back = Some(
            self.widgets
                .add_button(Button::new([x, y + 80.0, width, 20.0], tr("gui.back"))),
        );
        self.widgets
            .set_focus(host, if host_mode { self.start } else { self.field });
    }
}

fn entry(rect: [f32; 4]) -> [f32; 4] {
    [rect[0] + 4.0, rect[1] + 4.0, 150.0, 20.0]
}
fn eligible(state: &State, screen: &str) -> bool {
    matches!(screen, "title" | "multiplayer") || (screen == "paused" && state.local_world)
}

pub(super) fn render(
    state: &mut State,
    host: &dyn ClientHost,
    event: &mut ScreenRenderPostEvent<'_>,
) {
    let id = event.screen.id;
    if !eligible(state, id) {
        state.ui.close();
        return;
    }
    if !state.ui.is_open_on(id) {
        state.ui.close();
        let rect = entry(event.screen.rect);
        let label = tr(if id == "paused" {
            "tailcat.share"
        } else {
            "tailcat.join"
        });
        let [mx, my] = event.screen.mouse;
        let hover = (rect[0]..rect[0] + rect[2]).contains(&mx)
            && (rect[1]..rect[1] + rect[3]).contains(&my);
        let _ = event.draw.widget_button(rect, &label, true, hover);
        return;
    }
    let host_mode = id == "paused";
    state.ui.layout(event.screen.rect, host_mode, host);
    if host_mode
        && let Some(field) = state
            .ui
            .field
            .and_then(|id| state.ui.widgets.text_field_mut(id))
    {
        field.set_value(&state.invitation);
    }
    if let Some(button) = state
        .ui
        .start
        .and_then(|id| state.ui.widgets.button_mut(id))
    {
        button.active = state.session.is_none() && !state.share_requested;
    }
    if let Some(button) = state.ui.copy.and_then(|id| state.ui.widgets.button_mut(id)) {
        button.active = !state.invitation.is_empty();
    }
    if let Some(button) = state.ui.stop.and_then(|id| state.ui.widgets.button_mut(id)) {
        button.active = state.session.is_some() || state.share_requested;
    }
    let [x, y, w, h] = event.screen.rect;
    event.draw.fill([x, y, w, h], 0xf0101010);
    let title = host
        .text_string(&tr(if host_mode {
            "tailcat.share"
        } else {
            "tailcat.join"
        }))
        .unwrap_or_default();
    event
        .draw
        .text(&title, [x + 12.0, y + 32.0], 0xffffffff, true);
    let instruction = host
        .text_string(&tr(if host_mode {
            "tailcat.hint.share"
        } else {
            "tailcat.hint.join"
        }))
        .unwrap_or_default();
    event
        .draw
        .text(&instruction, [x + 12.0, y + 48.0], 0xffcccccc, true);
    let _ = state.ui.widgets.draw(event.draw, host, event.screen.mouse);
    let status = state.error.clone().unwrap_or_else(|| {
        state
            .status
            .and_then(|key| host.text_string(&tr(key)).ok())
            .unwrap_or_default()
    });
    // Fit status text to the screen; the invitation remains in its horizontally scrolling field.
    let mut status = status;
    while event.draw.text_width(&status) > w - 24.0 {
        if status.pop().is_none() {
            break;
        }
    }
    event.draw.text(
        &status,
        [x + 12.0, y + h - 16.0],
        if state.error.is_some() {
            0xffff7777
        } else {
            0xffcccccc
        },
        true,
    );
}

fn activate(state: &mut State, host: &dyn ClientHost, outcome: Outcome) {
    let pressed = match outcome {
        Outcome::Pressed(id) => Some(id),
        Outcome::Submitted(_) => state.ui.start,
        _ => None,
    };
    let Some(id) = pressed else {
        return;
    };
    if Some(id) == state.ui.back {
        state.dismiss_dialog();
    } else if Some(id) == state.ui.stop {
        state.stop();
    } else if Some(id) == state.ui.copy {
        if host.set_clipboard_text(&state.invitation) {
            state.status = Some("tailcat.status.copied");
        }
    } else if Some(id) == state.ui.start && state.session.is_none() && !state.share_requested {
        state.error = None;
        state.status = Some("tailcat.status.starting");
        if state.ui.origin.as_deref() == Some("paused") {
            state.share_requested = true;
        } else {
            let invitation = state
                .ui
                .field
                .and_then(|id| state.ui.widgets.text_field(id))
                .map(|f| f.value().trim().to_owned())
                .unwrap_or_default();
            if !invitation.starts_with("mcl1_") || invitation.len() <= 5 {
                state.fail("Invalid Tailcat invitation");
                return;
            }
            state.session = Some(Session::start(Mode::Join, invitation));
        }
    }
}

pub(super) fn mouse(
    state: &mut State,
    host: &dyn ClientHost,
    event: &mut ScreenMouseButtonPressedPreEvent<'_>,
) -> Flow {
    if !eligible(state, event.screen.id) {
        return Flow::Continue;
    }
    if state.ui.is_open_on(event.screen.id) {
        let outcome =
            state
                .ui
                .widgets
                .mouse_pressed(host, event.screen.mouse, event.button, event.modifiers);
        activate(state, host, outcome);
        return Flow::Cancel;
    }
    let [x, y, w, h] = entry(event.screen.rect);
    let [mx, my] = event.screen.mouse;
    if event.button == 0 && (x..x + w).contains(&mx) && (y..y + h).contains(&my) {
        state.ui.close();
        state.ui.origin = Some(event.screen.id.to_owned());
        state
            .ui
            .layout(event.screen.rect, event.screen.id == "paused", host);
        Flow::Cancel
    } else {
        Flow::Continue
    }
}

pub(super) fn key(
    state: &mut State,
    host: &dyn ClientHost,
    event: &mut ScreenKeyPressedPreEvent<'_>,
) -> Flow {
    if !state.ui.is_open_on(event.screen.id) {
        if eligible(state, event.screen.id)
            && event.key == "key.keyboard.t"
            && event.modifiers & 3 == 3
            && !event.repeat
        {
            state.ui.close();
            state.ui.origin = Some(event.screen.id.to_owned());
            state
                .ui
                .layout(event.screen.rect, event.screen.id == "paused", host);
            return Flow::Cancel;
        }
        return Flow::Continue;
    }
    if event.key == "key.keyboard.escape" {
        state.dismiss_dialog();
    } else {
        let outcome = state
            .ui
            .widgets
            .key_pressed(host, event.key, event.modifiers);
        activate(state, host, outcome);
    }
    Flow::Cancel
}
