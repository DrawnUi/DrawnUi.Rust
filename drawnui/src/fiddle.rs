//! What an app can talk to besides its canvas (DrawnUI Fiddle API, the same names as .NET `Fiddle`):
//! the page URL's query, events out to the embedding page, navigation, JSON from the web, and the
//! "ready" message held until the first complete frame.
//!
//! ```ignore
//! let n = Fiddle::query().int("count", 5);                        // ?count=7
//! Fiddle::emit("buy", serde_json::json!({ "plan": "premium" }))?; // to the embedding page
//! Fiddle::open("https://example.com/checkout")?;
//! ```
//!
//! Web: the query is the page's (`location.search`, or `window.fiddleSearch` when the page sets
//! it); events, navigation and loads go to the page (`postMessage` to the embedding page, the
//! same messages the .NET player sends). Desktop and phones: the query comes from a launch
//! argument `?a=1&b=2` or `--query=a=1&b=2` (else the `DRAWNUI_QUERY` variable), events go to the
//! handler set with [`Fiddle::on_emit`], `open` opens the system browser, `load` fetches directly
//! (feature `http`).

use std::any::Any;
use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};

use serde_json::Value;

use crate::Cx;

/// The largest JSON an event carries, in bytes (.NET: 4 KB).
pub const EMIT_MAX_BYTES: usize = 4096;
/// Loads waiting for their answer at most.
pub const LOADS_MAX: usize = 32;
/// The largest answer `load` takes, in bytes.
pub const LOAD_MAX_BYTES: usize = 256 * 1024;

/// What the app can talk to besides its canvas. See the module docs.
pub struct Fiddle;

/// Read-only view over the URL parameters with typed helpers (.NET `FiddleQuery`). Keys are
/// matched without regard to case.
#[derive(Clone, Debug, Default)]
pub struct FiddleQuery {
    pairs: Vec<(String, String)>,
}

impl FiddleQuery {
    pub fn new(pairs: Vec<(String, String)>) -> FiddleQuery {
        FiddleQuery { pairs }
    }

    /// The raw value, or `None`.
    pub fn get(&self, key: &str) -> Option<&str> {
        self.pairs.iter().find(|(k, _)| k.eq_ignore_ascii_case(key)).map(|(_, v)| v.as_str())
    }

    pub fn has(&self, key: &str) -> bool {
        self.get(key).is_some()
    }

    pub fn keys(&self) -> impl Iterator<Item = &str> {
        self.pairs.iter().map(|(k, _)| k.as_str())
    }

    pub fn count(&self) -> usize {
        self.pairs.len()
    }

    pub fn text(&self, key: &str, fallback: &str) -> String {
        self.get(key).unwrap_or(fallback).to_owned()
    }

    pub fn int(&self, key: &str, fallback: i32) -> i32 {
        self.get(key).and_then(|v| v.trim().parse().ok()).unwrap_or(fallback)
    }

    pub fn double(&self, key: &str, fallback: f64) -> f64 {
        self.get(key).and_then(|v| v.trim().parse().ok()).filter(|v: &f64| !v.is_nan()).unwrap_or(fallback)
    }

    /// `1`, `true`, `yes`, `on` are true, any other value false; a missing key gives `fallback`.
    pub fn bool(&self, key: &str, fallback: bool) -> bool {
        self.get(key).map_or(fallback, |v| matches!(v, "1" | "true" | "yes" | "on"))
    }

    /// `"1,2,3"` gives `[1, 2, 3]`; items that are not numbers are skipped.
    pub fn csv(&self, key: &str) -> Vec<f64> {
        self.list(key).iter().filter_map(|s| s.parse().ok()).collect()
    }

    /// `"a, b,,c"` gives `["a", "b", "c"]`.
    pub fn list(&self, key: &str) -> Vec<String> {
        self.get(key).unwrap_or("").split(',').map(str::trim).filter(|s| !s.is_empty()).map(str::to_owned).collect()
    }
}

/// Why a call was refused (.NET throws `ArgumentException` with the same text).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FiddleError(pub String);

impl std::fmt::Display for FiddleError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for FiddleError {}

type Callback = Box<dyn FnOnce(&mut dyn Any, &mut Cx, Result<Value, String>)>;
type MessageHandler = Box<dyn FnMut(&mut dyn Any, &mut Cx, &str, Value)>;
type EmitHandler = Box<dyn Fn(&str, &str) + Send + Sync>;

#[derive(Default)]
struct Shared {
    mode: Option<String>,
    query: Option<FiddleQuery>,
    /// Web: messages for the page, read by `dui_poll_output`.
    outbox: Vec<String>,
    /// Desktop and phones: links for the system browser, opened at the next frame.
    open: Vec<String>,
    /// Answers of loads: id, JSON text or the error.
    answers: Vec<(u32, Result<String, String>)>,
    /// Messages from the page (`post_message`): name, JSON text.
    inbox: Vec<(String, String)>,
    in_flight: usize,
    next_id: u32,
    hold: bool,
    released: bool,
}

static SHARED: Mutex<Option<Shared>> = Mutex::new(None);
static EMIT: OnceLock<Mutex<Option<EmitHandler>>> = OnceLock::new();
static WAKER: OnceLock<crate::Waker> = OnceLock::new();

thread_local! {
    /// The callbacks of loads in flight, on the UI thread.
    static CALLBACKS: RefCell<HashMap<u32, Callback>> = RefCell::new(HashMap::new());
    /// The app's handler of messages from the page.
    static ON_MESSAGE: RefCell<Option<MessageHandler>> = const { RefCell::new(None) };
}

fn with<R>(f: impl FnOnce(&mut Shared) -> R) -> R {
    let mut guard = SHARED.lock().unwrap_or_else(|e| e.into_inner());
    f(guard.get_or_insert_with(Shared::default))
}

impl Fiddle {
    /// Where the app runs: `"wasm"` in the browser (or what the page passes), `"native"` on desktop
    /// and phones.
    pub fn mode() -> String {
        with(|s| s.mode.clone()).unwrap_or_else(|| if cfg!(target_os = "emscripten") { "wasm".into() } else { "native".into() })
    }

    /// The parameters of the URL that opened the app (per viewer). See the module docs for where
    /// they come from.
    pub fn query() -> FiddleQuery {
        if let Some(q) = with(|s| s.query.clone()) {
            return q;
        }
        let q = FiddleQuery::new(Self::parse_query(&launch_query()));
        with(|s| s.query.get_or_insert(q).clone())
    }

    /// Parses `a=1&b=x` (a leading `?` is optional): `+` is a space in values, `%XX` is decoded,
    /// keys of 1-64 characters and values up to 2048 are kept, a later key wins over an earlier
    /// one with the same name.
    pub fn parse_query(search: &str) -> Vec<(String, String)> {
        let mut out: Vec<(String, String)> = Vec::new();
        for part in search.trim_start_matches('?').split('&').filter(|p| !p.is_empty()) {
            let (k, v) = part.split_once('=').map_or((part, None), |(k, v)| (k, Some(v)));
            let key = unescape(k).trim().to_owned();
            let value = v.map_or(String::new(), |v| unescape(&v.replace('+', " ")));
            if key.is_empty() || key.chars().count() > 64 || value.chars().count() > 2048 {
                continue;
            }
            match out.iter_mut().find(|(k, _)| k.eq_ignore_ascii_case(&key)) {
                Some(pair) => pair.1 = value,
                None => out.push((key, value)),
            }
        }
        out
    }

    /// Sends an event out of the app: on the web to the embedding page
    /// (`{ fiddle: name, app, data }` by `postMessage`, and a `fiddle` event on the page itself),
    /// elsewhere to the [`Fiddle::on_emit`] handler. `data` becomes JSON, at most 4 KB; the name
    /// is 1-64 characters.
    pub fn emit(name: &str, data: impl Into<Value>) -> Result<(), FiddleError> {
        let name = name.trim();
        if name.is_empty() || name.chars().count() > 64 {
            return Err(FiddleError("event name: 1-64 chars".into()));
        }
        let json = data.into().to_string();
        if json.len() > EMIT_MAX_BYTES {
            return Err(FiddleError("event data too large (max 4 KB)".into()));
        }
        if cfg!(target_os = "emscripten") {
            with(|s| s.outbox.push(format!("E {name}\t{json}")));
        } else if let Some(handler) = EMIT.get_or_init(|| Mutex::new(None)).lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
            handler(name, &json);
        }
        Ok(())
    }

    /// The handler of [`Fiddle::emit`] on desktop and phones: event name and JSON text.
    pub fn on_emit(handler: impl Fn(&str, &str) + Send + Sync + 'static) {
        *EMIT.get_or_init(|| Mutex::new(None)).lock().unwrap_or_else(|e| e.into_inner()) = Some(Box::new(handler));
    }

    /// Navigates the viewer (http and https only). Embedded in a page, the page gets it as the
    /// event `{ fiddle: 'open', url }` and decides; a page of its own goes there; desktop and
    /// phones open the system browser.
    pub fn open(url: &str) -> Result<(), FiddleError> {
        let url = url.trim();
        if !(has_scheme(url, "https") || has_scheme(url, "http")) || url.len() <= "http://".len() {
            return Err(FiddleError("http(s) URL required".into()));
        }
        with(|s| if cfg!(target_os = "emscripten") { s.outbox.push(format!("O {url}")) } else { s.open.push(url.to_owned()) });
        wake();
        Ok(())
    }

    /// Fetches JSON from a public https address and calls back on the UI thread with the app's
    /// state: `on_json` with the parsed JSON, else `on_error` with the reason. URL up to 2048
    /// characters, 32 loads in flight at most, answers up to 256 KB. Web: the page fetches it
    /// (the server must allow the page's origin); desktop and phones fetch it directly (feature
    /// `http`, 5 s).
    pub fn load<S: 'static>(
        url: &str,
        on_json: impl FnOnce(&mut S, &mut Cx, Value) + 'static,
        on_error: impl FnOnce(&mut S, &mut Cx, String) + 'static,
    ) -> Result<(), FiddleError> {
        if !has_scheme(url, "https") || url.len() <= "https://".len() {
            return Err(FiddleError("https URL required".into()));
        }
        if url.len() > 2048 {
            return Err(FiddleError("URL too long".into()));
        }
        let Some(id) = with(|s| {
            (s.in_flight < LOADS_MAX).then(|| {
                s.in_flight += 1;
                s.next_id += 1;
                s.next_id
            })
        }) else {
            return Err(FiddleError("too many loads in flight".into()));
        };
        let callback: Callback = Box::new(move |state, cx, result| {
            let Some(state) = state.downcast_mut::<S>() else { return };
            match result {
                Ok(json) => on_json(state, cx, json),
                Err(error) => on_error(state, cx, error),
            }
        });
        CALLBACKS.with_borrow_mut(|c| c.insert(id, callback));
        start_load(id, url.to_owned());
        Ok(())
    }

    /// Holds the "ready" message (sent to the embedding page once the first frame is on screen)
    /// until [`Fiddle::ready`]: call it while building when the first frame is still incomplete,
    /// a photo that is downloading for example.
    pub fn hold_ready() {
        with(|s| s.hold = true);
    }

    /// Releases [`Fiddle::hold_ready`]: "ready" goes out after the next frame is drawn.
    pub fn ready() {
        with(|s| {
            s.released = true;
            if cfg!(target_os = "emscripten") {
                s.outbox.push("R".into());
            }
        });
        wake();
    }

    /// Messages to the running app (the inbound twin of [`Fiddle::emit`]): `handler` runs on the
    /// UI thread with the app's state, the message's name and its JSON data, and the screen is
    /// drawn after. Web: the embedding page sends
    /// `iframe.contentWindow.postMessage({ fiddle: name, data }, '*')`; the names `ready` and
    /// `open` are the host's own and never arrive. Desktop and phones: [`Fiddle::post_message`].
    pub fn on_message<S: 'static>(mut handler: impl FnMut(&mut S, &mut Cx, &str, Value) + 'static) {
        let boxed: MessageHandler = Box::new(move |state, cx, name, data| {
            if let Some(state) = state.downcast_mut::<S>() {
                handler(state, cx, name, data);
            }
        });
        ON_MESSAGE.with_borrow_mut(|h| *h = Some(boxed));
    }

    /// Hands a message to the running app's [`Fiddle::on_message`] handler, from any thread (a
    /// desktop host, a socket, a test); the web page uses `postMessage`. Same limits as `emit`.
    pub fn post_message(name: &str, data: impl Into<Value>) -> Result<(), FiddleError> {
        let name = name.trim();
        if name.is_empty() || name.chars().count() > 64 {
            return Err(FiddleError("message name: 1-64 chars".into()));
        }
        if matches!(name, "ready" | "open") {
            return Err(FiddleError("message name is the host's own".into()));
        }
        let json = data.into().to_string();
        if json.len() > EMIT_MAX_BYTES {
            return Err(FiddleError("message data too large (max 4 KB)".into()));
        }
        with(|s| s.inbox.push((name.to_owned(), json)));
        wake();
        Ok(())
    }

    /// True while the app holds its "ready" message.
    pub fn is_holding_ready() -> bool {
        with(|s| s.hold && !s.released)
    }
}

fn has_scheme(url: &str, scheme: &str) -> bool {
    url.len() > scheme.len() + 3 && url[..scheme.len()].eq_ignore_ascii_case(scheme) && url[scheme.len()..].starts_with("://")
}

/// `%XX` decoded as UTF-8; a bad escape stays as written (.NET Uri.UnescapeDataString).
fn unescape(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && i + 2 < bytes.len()
            && let Some(b) = std::str::from_utf8(&bytes[i + 1..i + 3]).ok().and_then(|h| u8::from_str_radix(h, 16).ok())
        {
            out.push(b);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(out).unwrap_or_else(|e| String::from_utf8_lossy(e.as_bytes()).into_owned())
}

/// Desktop and phones: `?a=1` or `--query=a=1` among the launch arguments, else `DRAWNUI_QUERY`.
fn launch_query() -> String {
    if cfg!(target_os = "emscripten") {
        return String::new();
    }
    std::env::args()
        .skip(1)
        .find_map(|a| a.strip_prefix("--query=").map(str::to_owned).or_else(|| a.starts_with('?').then_some(a)))
        .or_else(|| std::env::var("DRAWNUI_QUERY").ok())
        .unwrap_or_default()
}

fn wake() {
    if let Some(waker) = WAKER.get() {
        waker.request_frame();
    }
}

fn answer(id: u32, result: Result<String, String>) {
    with(|s| s.answers.push((id, result)));
    wake();
}

#[cfg(target_os = "emscripten")]
fn start_load(id: u32, url: String) {
    with(|s| s.outbox.push(format!("L {id} {url}")));
}

#[cfg(all(not(target_os = "emscripten"), feature = "http"))]
fn start_load(id: u32, url: String) {
    std::thread::spawn(move || {
        let config = ureq::Agent::config_builder().timeout_global(Some(std::time::Duration::from_secs(5))).http_status_as_error(false).build();
        let agent: ureq::Agent = config.into();
        let result = match agent.get(&url).header("Accept", "application/json").call() {
            Ok(mut response) if response.status().is_success() => {
                match response.body_mut().with_config().limit(LOAD_MAX_BYTES as u64 + 1).read_to_string() {
                    Ok(text) if text.len() > LOAD_MAX_BYTES => Err("response too large (> 256 KB)".to_owned()),
                    Ok(text) => Ok(text),
                    Err(e) if e.to_string().contains("limit") => Err("response too large (> 256 KB)".to_owned()),
                    Err(e) => Err(e.to_string()),
                }
            }
            Ok(response) => Err(format!("HTTP {}", response.status().as_u16())),
            Err(e) => Err(e.to_string()),
        };
        answer(id, result);
    });
}

#[cfg(all(not(target_os = "emscripten"), not(feature = "http")))]
fn start_load(id: u32, _url: String) {
    answer(id, Err("Fiddle.load is not available here (feature http)".to_owned()));
}

/// The UI's frame: registers its waker, opens links, runs the callbacks of answered loads.
pub(crate) fn run(state: &mut dyn Any, cx: &mut Cx, waker: &crate::Waker) -> bool {
    WAKER.get_or_init(|| waker.clone());
    let (open, answers) = {
        let mut guard = SHARED.lock().unwrap_or_else(|e| e.into_inner());
        let Some(s) = guard.as_mut() else { return false };
        if s.open.is_empty() && s.answers.is_empty() && s.inbox.is_empty() {
            return false;
        }
        s.in_flight = s.in_flight.saturating_sub(s.answers.len());
        (std::mem::take(&mut s.open), std::mem::take(&mut s.answers))
    };
    let inbox = with(|s| std::mem::take(&mut s.inbox));
    for (name, json) in inbox {
        let data = serde_json::from_str(&json).unwrap_or(Value::Null);
        let handler = ON_MESSAGE.with_borrow_mut(Option::take);
        if let Some(mut handler) = handler {
            handler(state, cx, &name, data);
            ON_MESSAGE.with_borrow_mut(|h| {
                if h.is_none() {
                    *h = Some(handler);
                }
            });
        }
    }
    for url in open {
        cx.open_url(url);
    }
    for (id, result) in answers {
        let Some(callback) = CALLBACKS.with_borrow_mut(|c| c.remove(&id)) else { continue };
        let result = result.and_then(|text| serde_json::from_str(&text).map_err(|e| format!("bad JSON: {e}")));
        callback(state, cx, result);
    }
    true
}

/// Web: the next message for the page, if any.
#[cfg(target_os = "emscripten")]
pub(crate) fn take_output() -> Option<String> {
    let mut guard = SHARED.lock().unwrap_or_else(|e| e.into_inner());
    let s = guard.as_mut()?;
    (!s.outbox.is_empty()).then(|| s.outbox.remove(0))
}

/// Web: the page's mode and query, before the app is made.
#[cfg(target_os = "emscripten")]
pub(crate) fn start(mode: &str, search: &str) {
    let query = FiddleQuery::new(Fiddle::parse_query(search));
    with(|s| {
        if !mode.is_empty() {
            s.mode = Some(mode.to_owned());
        }
        s.query = Some(query);
    });
}

/// Web: the page's answer to a load.
#[cfg(target_os = "emscripten")]
pub(crate) fn loaded(id: u32, result: Result<String, String>) {
    answer(id, result);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_like_dotnet() {
        let q = FiddleQuery::new(Fiddle::parse_query("?City=New+York&n=7&x=%E2%9C%93&bad=%zz&&flag&n=8"));
        assert_eq!(q.get("city"), Some("New York"));
        assert_eq!(q.int("N", 0), 8, "a later key wins, any case");
        assert_eq!(q.text("x", ""), "✓");
        assert_eq!(q.text("bad", ""), "%zz");
        assert!(q.has("flag") && q.text("flag", "-").is_empty());
        assert_eq!(q.count(), 5);
        let long = format!("k={}", "a".repeat(2049));
        assert_eq!(Fiddle::parse_query(&long).len(), 0);
        let q = FiddleQuery::new(Fiddle::parse_query("p=1, 2,x,3.5&on=yes&tags=a, b,,c"));
        assert_eq!(q.csv("p"), vec![1.0, 2.0, 3.5]);
        assert!(q.bool("on", false) && !q.bool("p", true) && q.bool("missing", true));
        assert_eq!(q.list("tags"), vec!["a", "b", "c"]);
        assert_eq!(q.double("missing", 1.5), 1.5);
    }

    #[test]
    fn messages_refuse_host_names_and_big_data() {
        assert!(Fiddle::post_message("ready", Value::Null).is_err());
        assert!(Fiddle::post_message("open", Value::Null).is_err());
        assert!(Fiddle::post_message("preset", "x".repeat(5000)).is_err());
    }

    #[test]
    fn refuses_what_dotnet_refuses() {
        assert!(Fiddle::emit("", Value::Null).is_err());
        assert!(Fiddle::emit(&"n".repeat(65), Value::Null).is_err());
        assert!(Fiddle::emit("big", "x".repeat(5000)).is_err());
        assert!(Fiddle::emit("ok", serde_json::json!({ "plan": "premium" })).is_ok());
        assert!(Fiddle::open("ftp://x.org").is_err());
        assert!(Fiddle::open("javascript:alert(1)").is_err());
        assert!(Fiddle::load::<()>("http://x.org/a.json", |_, _, _| {}, |_, _, _| {}).is_err());
        assert!(Fiddle::load::<()>(&format!("https://x.org/{}", "a".repeat(2050)), |_, _, _| {}, |_, _, _| {}).is_err());
    }
}
