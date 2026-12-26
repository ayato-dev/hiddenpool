//! What of a fingerprint is typed or pasted: a whole one from elsewhere, the words the browser
//! introduces itself with, a point on the map. All three are read while the person types, so
//! that nothing is changed blindly.

use gpui_kit::component::WindowExt as _;
use gpui_kit::component::dialog::DialogId;
use gpui_kit::component::input::{InputEvent, TextareaState};
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, Entity, IntoElement, ParentElement as _, Render,
    SharedString, Styled as _, Subscription, Window, div, px,
};
use hp_domain::ProfileId;
use hp_domain::command::fingerprints::{FingerprintRead, FingerprintReadOutput, FingerprintUpdate};
use hp_domain::identity::{EditField, Geolocation, IdentityEdit};
use hp_domain::route::Point;
use hp_ui::components::action::{Action, ActionLook};
use hp_ui::components::dialog::{self, Contents};
use hp_ui::components::form::{Problem, TextArea};
use hp_ui::components::toast::{self, ToastKind};
use hp_ui::{TextRole, TextStyled as _, metrics, tokens};

use super::parts::part;
use super::words::{changes, text};
use crate::ui::{Ui, card, i18n, window};

#[derive(Debug, Clone, PartialEq)]
pub enum Purpose {
    /// A fingerprint from elsewhere.
    Whole,
    Agent {
        present: String,
        /// The person has chosen it before.
        is_own: bool,
    },
    Point(Geolocation),
}

impl Purpose {
    fn key(&self) -> &'static str {
        match self {
            Self::Whole => "paste",
            Self::Agent { .. } => "agent",
            Self::Point(_) => "point",
        }
    }

    fn present(&self) -> String {
        match self {
            Self::Agent { present, .. } => present.clone(),
            Self::Point(Geolocation::At(point)) => {
                let (latitude, longitude) = point.degrees();
                format!("{latitude}, {longitude}")
            }
            Self::Whole | Self::Point(_) => String::new(),
        }
    }
}

struct Typed {
    /// The one it stands in: another may be open over it when the answer comes.
    dialog: Option<DialogId>,
    id: ProfileId,
    purpose: Purpose,
    text: Entity<TextareaState>,
    /// What the text would change.
    found: Option<FingerprintReadOutput>,
    problem: Option<SharedString>,
    is_busy: bool,
    _subscription: Subscription,
}

pub fn open(id: ProfileId, purpose: Purpose, window: &mut Window, cx: &mut App) {
    if window.has_active_dialog(cx) {
        return;
    }
    let typed = cx.new(|cx| Typed::new(id, purpose.clone(), window, cx));
    let (field, shown) = (typed.read(cx).text.clone(), typed.clone());
    let dialog = window.open_dialog(cx, move |dialog, _, cx| {
        let title = text(&format!("{}_title", purpose.key()), cx);
        dialog::titled(dialog, title, metrics::WINDOW, cx).child(shown.clone())
    });
    typed.update(cx, |typed, _| typed.dialog = Some(dialog));
    // Only now: the dialog gives the focus back to what had it when the dialog opened.
    field.update(cx, |field, cx| {
        field.focus(window, cx);
        field.select_all(window, cx);
    });
}

/// The window with a fingerprint of another program in it, for a picture.
#[cfg(feature = "test-support")]
pub fn pretend(id: ProfileId, window: &mut Window, cx: &mut App) {
    let text = r#"{
  "navigator.userAgent": "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/159.0.0.0 Safari/537.36",
  "navigator.hardwareConcurrency": 8,
  "screen.width": 9000, "screen.height": 900,
  "webGl:vendor": "Google Inc. (AMD)",
  "webGl:renderer": "ANGLE (AMD, AMD Radeon RX 6600 (0x000073FF) Direct3D11 vs_5_0 ps_5_0, D3D11)",
  "timezone": "Europe/Berlin"
}"#;
    let typed = cx.new(|cx| Typed::new(id, Purpose::Whole, window, cx));
    let field = typed.read(cx).text.clone();
    field.update(cx, |field, cx| field.set_value(text, window, cx));
    typed.update(cx, |typed, cx| typed.look(window, cx));
    window.open_dialog(cx, move |dialog, _, cx| {
        let title = self::text("paste_title", cx);
        dialog::titled(dialog, title, metrics::WINDOW, cx).child(typed.clone())
    });
}

/// `52.52, 13.40`, as maps copy it.
fn point(text: &str) -> Option<Point> {
    let mut numbers = text
        .split([',', ';', ' '])
        .filter(|part| !part.is_empty())
        .map(str::parse::<f64>);
    let (latitude, longitude) = (numbers.next()?.ok()?, numbers.next()?.ok()?);
    let is_place = latitude.abs() <= 90. && longitude.abs() <= 180. && numbers.next().is_none();
    is_place.then(|| Point::from_degrees(latitude, longitude))
}

impl Typed {
    fn new(id: ProfileId, purpose: Purpose, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let hint = text(&format!("{}_hint", purpose.key()), cx);
        let (least, most) = if purpose == Purpose::Whole {
            (7, 10)
        } else {
            (1, 5)
        };
        let present = purpose.present();
        let text = cx.new(|cx| {
            let state = TextArea::state(least, most, window, cx);
            state.placeholder(hint).default_value(present)
        });
        Self {
            _subscription: cx.subscribe_in(&text, window, |this, _, event, window, cx| {
                if matches!(event, InputEvent::Change) {
                    this.look(window, cx);
                }
            }),
            dialog: None,
            id,
            purpose,
            text,
            found: None,
            problem: None,
            is_busy: false,
        }
    }

    fn written(&self, cx: &App) -> String {
        self.text.read(cx).value().trim().to_owned()
    }

    /// Finds out what the text means.
    fn look(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.problem = None;
        self.found = None;
        let written = self.written(cx);
        cx.notify();
        match self.purpose {
            _ if written.is_empty() => {}
            Purpose::Point(_) => {
                self.found = point(&written).map(|point| FingerprintReadOutput {
                    edit: IdentityEdit {
                        geolocation: Some(Geolocation::At(point)),
                        ..IdentityEdit::default()
                    },
                    left_out: Vec::new(),
                });
            }
            // The core says what is wrong with it when it is saved.
            Purpose::Agent { .. } => {
                self.found = Some(FingerprintReadOutput {
                    edit: of_agent(written),
                    left_out: Vec::new(),
                });
            }
            Purpose::Whole => self.read(written, window, cx),
        }
    }

    fn read(&mut self, written: String, window: &mut Window, cx: &mut Context<Self>) {
        let answer = Ui::global(cx).core.call(FingerprintRead {
            profile_id: self.id,
            text: written.clone(),
        });
        cx.spawn_in(window, async move |this, cx| {
            let answer = answer.await;
            // The window may be closed by now.
            let _ = this.update(cx, |this, cx| {
                // It has been changed since, and somebody else answers for that.
                if this.written(cx) != written {
                    return;
                }
                match answer {
                    Ok(found) => this.found = Some(found),
                    Err(error) => this.problem = Some(window::explain(&error, cx)),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Saves what has been understood, or says why there is nothing to save.
    fn apply(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(edit) = self.edit() {
            return self.save(edit, window, cx);
        }
        let key = match self.purpose {
            _ if self.written(cx).is_empty() => "proxies.refused.empty",
            Purpose::Point(_) => "profiles.fingerprint.point_wrong",
            // The core has told already.
            Purpose::Whole | Purpose::Agent { .. } => return,
        };
        self.problem = Some(i18n::text(key, cx));
        cx.notify();
    }

    /// What the text would change, if anything.
    fn edit(&self) -> Option<IdentityEdit> {
        let edit = &self.found.as_ref()?.edit;
        (*edit != IdentityEdit::default()).then(|| edit.clone())
    }

    fn save(&mut self, edit: IdentityEdit, window: &mut Window, cx: &mut Context<Self>) {
        if self.is_busy {
            return;
        }
        self.is_busy = true;
        let answer = Ui::global(cx).core.call(FingerprintUpdate {
            profile_id: self.id,
            edit,
        });
        cx.spawn_in(window, async move |this, cx| {
            let answer = answer.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.is_busy = false;
                match answer {
                    Ok(_) => {
                        if let Some(dialog) = this.dialog {
                            window.close_dialog_by_id(dialog, cx);
                        }
                        toast::show(ToastKind::Info, text("saved", cx), None, window, cx);
                    }
                    Err(error) => this.problem = Some(window::explain(&error, cx)),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// What has been understood, line by line, and what will not come along.
    fn understood(&self, cx: &App) -> Vec<AnyElement> {
        let Some(found) = self
            .found
            .as_ref()
            .filter(|_| self.purpose == Purpose::Whole)
        else {
            return Vec::new();
        };
        let t = tokens(cx);
        let lines = changes(&found.edit, cx).into_iter().map(|(name, value)| {
            div()
                .flex()
                .gap(px(12.))
                .text_role(TextRole::Body)
                .child(
                    div()
                        .flex_none()
                        .w(px(150.))
                        .text_color(t.text.tertiary)
                        .child(name),
                )
                .child(div().flex_1().min_w_0().truncate().child(value))
        });
        let lines = div()
            .flex()
            .flex_col()
            .gap(px(6.))
            .px(metrics::FIELD_SPACE)
            .py(metrics::FIELD_TOP)
            .rounded(metrics::RADIUS)
            .bg(t.bg.field)
            .children(lines);
        let mut parts = vec![lines.into_any_element()];
        if !found.left_out.is_empty() {
            let names: Vec<_> = found
                .left_out
                .iter()
                .map(|field| named(*field, cx))
                .collect();
            let key = "profiles.fingerprint.left_out";
            let names = names.join(", ");
            let words = i18n::text_with(key, "names", &names, cx);
            parts.push(card::words(words, cx).into_any_element());
        }
        parts
    }
}

fn of_agent(words: String) -> IdentityEdit {
    part(|parts| parts.user_agent = Some(words))
}

fn named(field: EditField, cx: &App) -> SharedString {
    text(
        match field {
            EditField::Device => "device",
            EditField::Model => "model",
            EditField::System => "system",
            EditField::UserAgent => "agent",
            EditField::Gpu => "gpu",
            EditField::Cores => "cpu",
            EditField::Memory => "memory",
            EditField::Screen => "screen",
            EditField::Density => "density",
            EditField::Battery => "battery",
            EditField::Cameras => "cameras",
            EditField::Microphones => "microphones",
            EditField::Language => "languages",
            EditField::TimeZone => "time_zone",
            EditField::Geolocation => "geolocation",
            EditField::WebRtc => "webrtc",
        },
        cx,
    )
}

impl Render for Typed {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let look = if self.edit().is_some() && !self.is_busy {
            ActionLook::Main
        } else {
            ActionLook::Quiet
        };
        let this = cx.entity();
        let save = Action::new("typed-save", text("apply", cx), look, move |window, cx| {
            this.update(cx, |this, cx| this.apply(window, cx));
        });
        // The way back to the usual words.
        let is_own = matches!(self.purpose, Purpose::Agent { is_own: true, .. });
        let usual = is_own.then(|| {
            let this = cx.entity();
            Action::new(
                "typed-usual",
                text("agent_usual", cx),
                ActionLook::Quiet,
                move |window, cx| {
                    let edit = of_agent(String::new());
                    this.update(cx, |this, cx| this.save(edit, window, cx));
                },
            )
        });
        let key = self.purpose.key();
        let name = text(&format!("{key}_title"), cx);
        let about = text(&format!("{key}_about"), cx);
        let cancel = card::cancel("typed-cancel", cx);
        Contents::new()
            .child(card::words(about, cx).text_role(TextRole::Small))
            .child(div().flex().child(TextArea::new(&self.text, name)))
            .children(self.problem.clone().map(Problem::new))
            .children(self.understood(cx))
            .buttons([Some(cancel), usual, Some(save)].into_iter().flatten())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A button that does nothing would be a riddle.
    #[cfg(feature = "test-support")]
    #[gpui_kit::test]
    fn what_is_no_point_is_told(cx: &mut gpui_kit::TestAppContext) {
        let mut page = crate::ui::testing::Page::new(cx);
        let id = page.create("Shop", 1)[0].id;
        page.window.update(|window, cx| {
            let purpose = Purpose::Point(Geolocation::Blocked);
            let typed = cx.new(|cx| Typed::new(id, purpose, window, cx));
            typed.update(cx, |typed, cx| {
                for text in ["", "Berlin"] {
                    typed
                        .text
                        .update(cx, |field, cx| field.set_value(text, window, cx));
                    typed.look(window, cx);
                    assert_eq!(typed.problem, None);
                    typed.apply(window, cx);
                    assert!(typed.problem.is_some());
                }
            });
        });
    }

    #[test]
    fn a_point_is_read_as_maps_write_it() {
        let berlin = Some(Point::from_degrees(52.52, 13.405));
        for text in ["52.52, 13.405", "52.52 13.405", "52.52;13.405"] {
            assert_eq!(point(text), berlin, "{text}");
        }
        for text in ["", "52.52", "Berlin", "95, 13", "1, 2, 3"] {
            assert_eq!(point(text), None, "{text}");
        }
    }
}
