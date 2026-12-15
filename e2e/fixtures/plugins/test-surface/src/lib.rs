//! E2E test plugin for web content (spec 09 §10.2): pages in the stage, side panel, dialog and
//! panel popover with one probe per isolation check (AC-9.2, AC-9.3, S0), busy-loop and
//! memory-hog modes (AC-9.4), a bundled sound (AC-9.23), `net.http` calls (AC-9.7), two
//! Apps-menu items (AC-9.17) and a side-panel page button that starts the stage (AC-9.13). The
//! panel is the control surface: its buttons are user gestures, and it shows every result so the
//! E2E test can read them without entering a frame.

mod bridge;
mod messages;

use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap, VecDeque};

use mumcord_plugin_sdk::events::Event;
use mumcord_plugin_sdk::http::{Body, HttpRequest, Method};
use mumcord_plugin_sdk::types::{Error, StartInfo};
use mumcord_plugin_sdk::ui::{self, Slot};
use mumcord_plugin_sdk::webview::{self, Place};
use mumcord_plugin_sdk::{Plugin, app_menu, audio, http, log, stage, timers};

use bridge::PageMessage;

const TITLE: &str = "Test Surface";
const DECLARED: &str = "https://declared.plugins.test:47443";
const UNDECLARED: &str = "https://undeclared.plugins.test:47443";
const SOUND: &str = "sounds/beep.wav";
const MAX_LOG: usize = 12;
/// The host draws at most 20 panel updates per second; a refused redraw is retried after this.
const REDRAW_RETRY_MS: u32 = 300;

#[derive(Default)]
struct State {
    /// `<place>/<probe>` → status reported by a page.
    results: BTreeMap<String, String>,
    /// Pending `net.http` requests and the panel action that sent them.
    requests: HashMap<u32, String>,
    log: VecDeque<String>,
    /// The timer that redraws the panel after the host refused an update.
    redraw_timer: Option<u32>,
}

thread_local! {
    static STATE: RefCell<State> = RefCell::new(State::default());
}

fn note(line: String) {
    log::info(&line);
    STATE.with_borrow_mut(|s| {
        if s.log.len() == MAX_LOG {
            s.log.pop_front();
        }
        s.log.push_back(line);
    });
}

/// Records the outcome of a host call under the action's name, e.g. `play-missing: not-found`.
/// Only the WIT error name: its documentation text would make the line too long for the panel.
fn outcome<T>(action: &str, result: Result<T, Error>) {
    match result {
        Ok(_) => note(format!("{action}: ok")),
        Err(e) => note(format!("{action}: {}", e.name())),
    }
}

/// `NotFound` → `not-found`, so the panel shows the WIT error names.
fn kebab(name: &str) -> String {
    let mut out = String::new();
    for (i, c) in name.chars().enumerate() {
        if c.is_ascii_uppercase() {
            if i > 0 {
                out.push('-');
            }
            out.push(c.to_ascii_lowercase());
        } else {
            out.push(c);
        }
    }
    out
}

fn panel() -> ui::El {
    let buttons = [
        ("start-stage", "Start stage"),
        ("open-side", "Open side panel"),
        ("open-dialog", "Open dialog"),
        ("open-popover", "Open popover"),
        ("open-fourth", "Open dialog and popover"),
        ("open-kit", "Open UI kit page"),
        ("close-web", "Close web view"),
        ("run-all", "Run all probes"),
        ("busy", "Busy loop"),
        ("hog", "Memory hog"),
        ("tone", "Frame tone without click"),
        ("play-sound", "Play sound"),
        ("play-missing", "Play undeclared sound"),
        ("http-declared", "HTTP declared"),
        ("http-undeclared", "HTTP undeclared"),
        ("http-redirect", "HTTP redirect"),
        ("item-disable", "Disable panel item"),
        ("item-enable", "Enable panel item"),
        ("bovnar-check", "Bovnar round trip"),
    ];
    let mut controls = ui::list("Controls");
    for (action, label) in buttons {
        controls = controls.child(ui::button(action, label));
    }
    STATE.with_borrow(|s| {
        // One list per place: the host refuses a whole tree with a list of more than 50 rows
        // (`MAX_LIST_ROWS`), and two places' probe sets together pass that, which froze the
        // panel in the middle of the second run (issue #560). One place has fewer probes.
        let mut places: BTreeMap<&str, Vec<ui::El>> = BTreeMap::new();
        for (key, status) in &s.results {
            let place = key.split_once('/').map_or(key.as_str(), |(place, _)| place);
            places
                .entry(place)
                .or_default()
                .push(ui::text(&format!("{key}: {status}")));
        }
        let log = ui::list("Log").children(s.log.iter().map(|line| ui::text(line)));
        let mut column = ui::column().child(ui::heading(TITLE)).child(controls);
        for (place, rows) in places {
            column = column.child(ui::list(&format!("Probe results: {place}")).children(rows));
        }
        column.child(log)
    })
}

fn redraw() {
    match ui::show(Slot::Panel, panel()) {
        Ok(()) => {}
        // A burst of page messages (a probe run) easily passes the limit; without a later redraw
        // the panel would keep showing a stale "running" for the last probe.
        Err(Error::RateLimited) => {
            if STATE.with_borrow(|s| s.redraw_timer.is_some()) {
                return;
            }
            match timers::start(REDRAW_RETRY_MS, false) {
                Ok(id) => STATE.with_borrow_mut(|s| s.redraw_timer = Some(id)),
                Err(e) => log::warn(&format!("could not schedule a panel redraw: {e:?}")),
            }
        }
        Err(e) => log::warn(&format!("could not draw the panel: {e:?}")),
    }
}

fn get(action: &str, url: &str) {
    let request = HttpRequest {
        method: Method::Get,
        url: url.to_owned(),
        headers: Vec::new(),
        body: Body::Empty,
    };
    match http::request(&request) {
        Ok(id) => {
            STATE.with_borrow_mut(|s| s.requests.insert(id, action.to_owned()));
        }
        Err(e) => outcome::<()>(action, Err(e)),
    }
}

fn post(action: &str, message: &str) {
    outcome(action, webview::post(message));
}

fn act(action: &str) {
    match action {
        "start-stage" => outcome(action, stage::start_web(TITLE, "stage.html")),
        "open-side" => outcome(action, webview::show(Place::SidePanel, "side.html")),
        "open-kit" => outcome(action, webview::show(Place::SidePanel, "kit.html")),
        "open-dialog" => {
            outcome("open-dialog-tree", ui::open_dialog(TITLE));
            outcome(action, webview::show(Place::Dialog, "dialog.html"));
        }
        "open-popover" => outcome(action, webview::show(Place::PanelPopover, "panel.html")),
        // The popover shares the dialog's slot, so with the dialog page up it is a fourth frame
        // (FR-9.38). Both in one gesture, because the modal dialog covers the panel's buttons.
        "open-fourth" => {
            outcome("open-dialog-tree", ui::open_dialog(TITLE));
            outcome("open-dialog", webview::show(Place::Dialog, "dialog.html"));
            outcome(
                "open-popover",
                webview::show(Place::PanelPopover, "panel.html"),
            );
        }
        "close-web" => {
            webview::hide();
            note(format!("{action}: ok"));
        }
        "run-all" => post(action, "run:*:all"),
        "busy" => post(action, "busy:*"),
        "hog" => post(action, "hog:*"),
        "tone" => post(action, "tone:*"),
        "play-sound" => outcome(action, audio::play(SOUND, None)),
        "play-missing" => outcome(action, audio::play("sounds/missing.wav", None)),
        "http-declared" => get(action, &format!("{DECLARED}/")),
        "http-undeclared" => get(action, &format!("{UNDECLARED}/")),
        // The declared host answers /redirect with a redirect to the undeclared one.
        "http-redirect" => get(action, &format!("{DECLARED}/redirect")),
        "item-disable" => outcome(action, app_menu::disable("side", "Disabled by the test")),
        "item-enable" => outcome(action, app_menu::enable("side")),
        "bovnar-check" => note(format!("{action}: {}", messages::round_trip(1))),
        _ => {}
    }
}

fn on_page(message: &str) {
    match bridge::parse(message) {
        Some(PageMessage::Ready(place)) => note(format!("ready: {place}")),
        // Gesture-bound: it works only within 8 s of a trusted click (here: in the page).
        Some(PageMessage::StartStage(place)) => {
            outcome(
                &format!("{place}-start-stage"),
                stage::start_web(TITLE, "stage.html"),
            );
        }
        Some(PageMessage::Result {
            place,
            probe,
            status,
        }) => {
            log::info(&format!("probe {place}/{probe}: {status}"));
            STATE.with_borrow_mut(|s| s.results.insert(format!("{place}/{probe}"), status));
        }
        None => note("page: unexpected message dropped".to_owned()),
    }
}

struct TestSurface;

impl Plugin for TestSurface {
    fn start(_info: StartInfo) -> Result<(), String> {
        redraw();
        Ok(())
    }

    fn on_event(event: Event) {
        match event {
            Event::UiAction(action) => act(&action.action),
            Event::AppMenuActivated(item) => match item.as_str() {
                "start" => act("start-stage"),
                "side" => act("open-side"),
                _ => return,
            },
            Event::WebviewMessage(message) => on_page(&message),
            Event::HttpResponse(result) => {
                let action = STATE.with_borrow_mut(|s| s.requests.remove(&result.id));
                let Some(action) = action else { return };
                match result.outcome {
                    Ok(response) => note(format!("{action}: {}", response.status)),
                    // `HttpError::HostNotAllowed` → `host-not-allowed`, the WIT case name.
                    Err(e) => {
                        let case = format!("{e:?}");
                        let case = case.trim_start_matches("HttpError::");
                        note(format!("{action}: {}", kebab(case)));
                    }
                }
            }
            Event::SurfaceClosed(place) => {
                note(format!("closed: {}", kebab(&format!("{place:?}"))))
            }
            Event::DialogClosed => note("closed: dialog-tree".to_owned()),
            Event::StageActivityEnded(_) => note("stage: ended".to_owned()),
            Event::Timer(id) => {
                if STATE
                    .with_borrow_mut(|s| s.redraw_timer.take_if(|t| *t == id))
                    .is_none()
                {
                    return;
                }
            }
            _ => return,
        }
        redraw();
    }

    fn stop() {
        audio::stop_all();
    }
}

mumcord_plugin_sdk::export!(TestSurface);
