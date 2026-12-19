//! `hekaton mcp`: the MCP stdio server (Python `shim.py`).
//!
//! Thin and non-elevated. It advertises ONE tool, `computer`, exactly as the Python shim does, forwards
//! each call to the daemon over HTTP (which keeps the elevated-daemon split on Windows), and turns the
//! answer back into MCP content. It starts the daemon on demand when nothing answers and retries once.
//! A reaper thread makes it leave when its host is gone or has replaced it.

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use hekaton_core::approval::{CARD_WAIT, Offer, card_message};
use hekaton_core::mcp::{
    self, Block, Reply, ShimDefaults, TOOL_NAME, build_payload, reply_and_approval, timeout_message,
};
use hekaton_core::simple::{self as simple_mode, Profile, Simple};
use rmcp::handler::server::ServerHandler;
use rmcp::model::{
    CallToolRequestParams, CallToolResponse, CallToolResult, ContentBlock, ElicitRequestParams,
    ElicitationAction, Implementation, ListToolsResult, MetaObject, PaginatedRequestParams,
    ServerCapabilities, ServerConfig, Tool,
};
use rmcp::service::{ElicitationMode, Peer, RequestContext, ServiceError};
use rmcp::{ErrorData as McpError, RoleServer, ServiceExt};
use serde_json::{Map, Value, json};

use crate::first_run::{self, FirstRun};
use crate::link::{DaemonLink, Failure};
use crate::registry::{ProcTable, Reaper, Registry, ShimRecord, normcase, spawner_pid};

/// When the shim last handled an MCP request (a long call counts as activity until it ends).
#[derive(Clone)]
pub struct Activity(Arc<Mutex<Instant>>);

impl Default for Activity {
    fn default() -> Self {
        Self::new()
    }
}

impl Activity {
    /// Starts at launch.
    pub fn new() -> Self {
        Self(Arc::new(Mutex::new(Instant::now())))
    }

    /// A request arrived or finished.
    pub fn touch(&self) {
        *self.0.lock().unwrap_or_else(|e| e.into_inner()) = Instant::now();
    }

    /// Time since the last request.
    pub fn idle(&self) -> Duration {
        self.0.lock().unwrap_or_else(|e| e.into_inner()).elapsed()
    }
}

/// Environment variable naming a file whose text replaces the `computer` tool's description in
/// `tools/list` (round 1b, item 16: try tool wording without a rebuild). The schema is unchanged. The
/// client that starts the shim already controls its environment, so this gives nobody new power; it
/// only changes the words the model reads.
pub const TOOL_TEXT_ENV: &str = "HEKATON_TOOL_TEXT_FILE";

/// The description override from [`TOOL_TEXT_ENV`], read once. `None` when the variable is unset or
/// empty, or the file cannot be read or is blank (then the built-in text is served and stderr says why).
fn tool_text_override() -> Option<&'static str> {
    static TEXT: std::sync::LazyLock<Option<String>> = std::sync::LazyLock::new(|| {
        let path = std::env::var_os(TOOL_TEXT_ENV).filter(|p| !p.is_empty())?;
        load_tool_text(std::path::Path::new(&path))
    });
    TEXT.as_deref()
}

/// Reads an override file and says on stderr what happened (stdout carries the MCP stream).
fn load_tool_text(path: &std::path::Path) -> Option<String> {
    match std::fs::read_to_string(path) {
        Ok(t) if !t.trim().is_empty() => {
            let t = t.trim_end().to_string();
            eprintln!(
                "hekaton mcp: tool description from {TOOL_TEXT_ENV}={} ({} chars)",
                path.display(),
                t.chars().count()
            );
            Some(t)
        }
        Ok(_) => {
            eprintln!(
                "hekaton mcp: {TOOL_TEXT_ENV}={} is empty; serving the built-in description",
                path.display()
            );
            None
        }
        Err(e) => {
            eprintln!(
                "hekaton mcp: cannot read {TOOL_TEXT_ENV}={} ({e}); serving the built-in description",
                path.display()
            );
            None
        }
    }
}

/// Environment variable with the owner's reply view (round 1e): `text` lists the page instead of
/// a picture after acting calls, `none` returns neither, `picture` (or unset) is the default. The
/// daemon reads the same key from its own environment or config; the shim also passes it on each
/// call, so a daemon started elsewhere follows the client's setting.
pub const VIEW_ENV: &str = "HEKATON_VIEW";

/// The view [`VIEW_ENV`] names, lowercased, when it is one of `text`, `none` or `picture`.
fn owner_view() -> Option<&'static str> {
    static VIEW: std::sync::LazyLock<Option<&'static str>> = std::sync::LazyLock::new(|| {
        let v = std::env::var(VIEW_ENV).ok()?;
        match v.trim().to_lowercase().as_str() {
            "text" => Some("text"),
            "none" => Some("none"),
            "picture" => Some("picture"),
            _ => None,
        }
    });
    *VIEW
}

/// `args` with the owner's view filled in when the call names none and asks for no picture
/// (`shot=true` keeps its picture), and the call is not a folder call (whose `view` is its display).
fn with_owner_view(mut args: Map<String, Value>, owner: Option<&str>) -> Map<String, Value> {
    let Some(view) = owner.filter(|v| *v != "picture") else {
        return args;
    };
    let shot_true = matches!(args.get("shot"), Some(Value::Bool(true)));
    let folder = args.get("action").and_then(Value::as_str) == Some("folder");
    if !args.contains_key("view") && !shot_true && !folder {
        args.insert("view".into(), Value::String(view.into()));
    }
    args
}

/// The one tool, as `list_tools` serves it.
pub fn tool_definition() -> Tool {
    static TEXT_VIEW: std::sync::LazyLock<String> =
        std::sync::LazyLock::new(hekaton_core::tool_schema::text_view_description);
    let built_in = if owner_view() == Some("text") {
        TEXT_VIEW.as_str()
    } else {
        hekaton_core::tool_schema::served_description()
    };
    Tool::new(
        TOOL_NAME,
        tool_text_override().unwrap_or(built_in),
        Arc::new(match hekaton_core::tool_schema::served_schema() {
            Value::Object(m) => m,
            _ => mcp::input_schema(),
        }),
    )
    .with_meta(MetaObject(hekaton_core::tool_schema::tool_meta()))
}

/// One trip to the daemon: the answer as MCP content, and the approval the daemon offered when a
/// step stopped for a yes from the owner.
pub struct Exchange {
    /// The answer, exactly as it has always been (a stopped step reads as its refusal).
    pub reply: Reply,
    /// A single-use token and the card sentence, only when the call said it could show a card.
    pub offer: Option<Offer>,
}

impl Exchange {
    fn plain(reply: Reply) -> Self {
        Self { reply, offer: None }
    }
}

/// The daemon, as far as the card loop cares: send one payload, get one [`Exchange`] back.
pub trait Daemon: Send + Sync + 'static {
    /// One request to `/computer` with its start-on-demand and retry, blocking until it is answered.
    fn exchange(&self, payload: &Value) -> Exchange;

    /// Record a card or its answer in the audit log. Only called on the approval path.
    fn note(&self, _action: &str, _args: &Value, _ok: bool) {}
}

impl Daemon for DaemonLink {
    fn exchange(&self, payload: &Value) -> Exchange {
        match self.post(TOOL_NAME, payload) {
            // a stopped step is a failed call, so the daemon answers 400: read the offer anyway
            Ok(reply) => {
                let (reply, offer) = reply_and_approval(TOOL_NAME, reply.status, &reply.body);
                Exchange {
                    reply,
                    offer: offer.as_ref().and_then(Offer::from_json),
                }
            }
            Err(Failure::Timeout) => Exchange::plain(Reply::error(timeout_message(TOOL_NAME))),
            Err(Failure::NoDaemon) => Exchange::plain(Reply::error(format!(
                "hekaton daemon unreachable and could not be started automatically. Start it with: {}.",
                self.start_hint()
            ))),
            Err(Failure::Io(why)) => {
                Exchange::plain(Reply::error(format!("hekaton {TOOL_NAME} failed: {why}")))
            }
        }
    }

    fn note(&self, action: &str, args: &Value, ok: bool) {
        hekaton_core::audit::log_action(self.paths(), action, args, "", ok);
    }
}

/// One MCP call to the daemon and back: the payload the Python shim builds, the request with its
/// start-on-demand and one retry, and the answer as MCP content. Never asks for a card.
pub fn forward(link: &DaemonLink, defaults: &ShimDefaults, args: &Map<String, Value>) -> Reply {
    match build_payload(args, defaults) {
        Ok(payload) => link.exchange(&payload).reply,
        Err(e) => Reply::error(format!("Error executing tool {TOOL_NAME}: {e}")),
    }
}

// ------------------------------------------------------------------------------ approval cards

/// How the owner answered a card.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Decision {
    /// Accepted the form with "Allow".
    Allow,
    /// Chose "Deny", or declined or cancelled the form.
    Deny,
    /// Nobody answered in [`CARD_WAIT`].
    TimedOut,
    /// The client could not show it (an error, or it went away).
    Unavailable,
}

impl Decision {
    /// The word for the log.
    pub fn word(self) -> &'static str {
        match self {
            Decision::Allow => "allow",
            Decision::Deny => "deny",
            Decision::TimedOut => "timeout",
            Decision::Unavailable => "unavailable",
        }
    }
}

/// The card's form: one choice, Deny until the owner picks otherwise. MCP form mode allows only flat
/// primitive fields, so this is a single string with two allowed values.
pub fn card_schema() -> Value {
    json!({
        "type": "object",
        "title": "Hekaton needs your OK",
        "properties": {
            "decision": {
                "type": "string",
                "title": "Allow this one action?",
                "description": "Allow runs only this exact action, once.",
                "enum": ["Allow", "Deny"],
                "default": "Deny"
            }
        },
        "required": ["decision"]
    })
}

/// The `_meta` key of a card: `{kind, name, rect}` of what waits, `rect` as `[left, top, right, bottom]`.
pub const OFFER_META: &str = "hekaton/press";

/// The `_meta` key with which a client asks for the frame of the last picture, and gets it back on
/// that answer. Other clients never see it, so it cannot reach a model by accident.
pub const FRAME_META: &str = "hekaton/frame";

/// The `elicitation/create` params for a card.
pub fn card_params(offer: &Offer) -> Option<ElicitRequestParams> {
    serde_json::from_value(json!({
        "mode": "form",
        "message": card_message(&offer.summary),
        "requestedSchema": card_schema(),
        // for a client that draws its own question: which button, and where it is on the screen
        "_meta": {OFFER_META: {"kind": offer.kind, "name": offer.name,
            "rect": offer.rect.map(|r| [r.left, r.top, r.right, r.bottom])}},
    }))
    .ok()
}

/// The owner's answer from the elicitation result: only an accepted form that says "Allow" is a yes.
pub fn decision_from(action: &ElicitationAction, content: Option<&Value>) -> Decision {
    match action {
        ElicitationAction::Accept => {
            let said = content
                .and_then(|c| c.get("decision"))
                .and_then(Value::as_str);
            if said == Some("Allow") {
                Decision::Allow
            } else {
                Decision::Deny
            }
        }
        _ => Decision::Deny,
    }
}

/// Something that can put a card in front of the owner.
pub trait Asker: Send + Sync {
    /// Show `offer` and wait for the answer.
    fn ask(&self, offer: &Offer) -> impl std::future::Future<Output = Decision> + Send;
}

/// Asks through the MCP client that is calling: `elicitation/create`, form mode.
pub struct PeerAsker(pub Peer<RoleServer>);

impl PeerAsker {
    /// Has the client declared the elicitation capability (form mode)?
    pub fn supported(peer: &Peer<RoleServer>) -> bool {
        peer.supported_elicitation_modes()
            .contains(&ElicitationMode::Form)
    }
}

impl Asker for PeerAsker {
    async fn ask(&self, offer: &Offer) -> Decision {
        let Some(params) = card_params(offer) else {
            return Decision::Unavailable;
        };
        match self
            .0
            .create_elicitation_with_timeout(params, Some(CARD_WAIT))
            .await
        {
            Ok(result) => decision_from(&result.action, result.content.as_ref()),
            Err(ServiceError::Timeout { .. }) => Decision::TimedOut,
            Err(_) => Decision::Unavailable,
        }
    }
}

/// Cards one call may show. A batch with this many risky steps is not a batch to wave through.
const MAX_CARDS_PER_CALL: usize = 8;

/// What the model reads after the owner said no.
pub const DECLINED_NOTE: &str = "The owner declined this in the approval card, so it was not done. Do not retry it or look for another way to do it; if it still matters, ask them in chat.";

/// What the model reads when the card went unanswered.
pub const TIMED_OUT_NOTE: &str = "The approval card got no answer within 120 s, so this was not done. Do not retry it; ask the owner in chat if it matters.";

/// One call, with approvals. `payload` goes to the daemon marked `approvable`: "card" when `asker`
/// can show one, else "chat" (a refusal that the owner can lift says "Needs the owner's OK" with a code). When
/// the daemon offers a card, the owner is asked; on Allow the same payload goes again with the token and
/// the daemon carries on from that step. Every other outcome leaves the first answer, the plain
/// refusal, as the result (plus a line telling the model not to retry when the owner said no).
pub async fn run_call<A: Asker>(
    daemon: &Arc<dyn Daemon>,
    asker: Option<&A>,
    mut payload: Value,
) -> Reply {
    if let Some(map) = payload.as_object_mut() {
        let mode = if asker.is_some() { "card" } else { "chat" };
        map.insert("approvable".into(), Value::from(mode));
    }
    let mut shown = 0;
    loop {
        let sent = payload.clone();
        let d = Arc::clone(daemon);
        // the daemon call blocks for as long as the action takes; keep the MCP loop free
        let exchange = tokio::task::spawn_blocking(move || guarded_exchange(|| d.exchange(&sent)))
            .await
            .unwrap_or_else(|e| Exchange::plain(Reply::error(format!("hekaton shim failed: {e}"))));
        let (Some(asker), Some(offer)) = (asker, exchange.offer.as_ref()) else {
            return exchange.reply;
        };
        if shown >= MAX_CARDS_PER_CALL {
            return exchange.reply;
        }
        shown += 1;
        let about = json!({"kind": offer.kind, "step": offer.step, "card": offer.log_summary});
        daemon.note("approval_card", &about, true);
        let asked = Instant::now();
        let decision = asker.ask(offer).await;
        let answer = json!({
            "kind": offer.kind,
            "step": offer.step,
            "answer": decision.word(),
            "waited_ms": u64::try_from(asked.elapsed().as_millis()).unwrap_or(u64::MAX),
        });
        daemon.note("approval_answer", &answer, decision == Decision::Allow);
        match decision {
            Decision::Allow => {
                if let Some(map) = payload.as_object_mut() {
                    map.insert("approval_token".into(), Value::from(offer.token.clone()));
                }
            }
            Decision::Deny => return with_note(exchange.reply, DECLINED_NOTE),
            Decision::TimedOut => return with_note(exchange.reply, TIMED_OUT_NOTE),
            Decision::Unavailable => return exchange.reply,
        }
    }
}

fn guarded_exchange(call: impl FnOnce() -> Exchange) -> Exchange {
    match std::panic::catch_unwind(std::panic::AssertUnwindSafe(call)) {
        Ok(e) => e,
        Err(payload) => Exchange::plain(Reply::error(format!(
            "hekaton shim failed: internal error: {}",
            hekaton_core::daemon::panic_message(payload.as_ref())
        ))),
    }
}

fn with_note(mut reply: Reply, note: &str) -> Reply {
    reply.blocks.push(Block::Text(note.to_string()));
    reply
}

/// The payload for a call, or the error reply when an argument has the wrong type. A panic building
/// it is an error reply too.
fn guarded_payload(defaults: &ShimDefaults, args: &Map<String, Value>) -> Result<Value, Reply> {
    match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        build_payload(args, defaults)
    })) {
        Ok(Ok(payload)) => Ok(payload),
        Ok(Err(e)) => Err(Reply::error(format!(
            "Error executing tool {TOOL_NAME}: {e}"
        ))),
        Err(payload) => Err(Reply::error(format!(
            "hekaton shim failed: internal error: {}",
            hekaton_core::daemon::panic_message(payload.as_ref())
        ))),
    }
}

/// Run one tool call, turning a panic into an error reply so the MCP server keeps answering. Nothing
/// in `forward` is meant to panic; this is the net under it (and under `build_payload`).
pub fn guarded(call: impl FnOnce() -> Reply) -> Reply {
    match std::panic::catch_unwind(std::panic::AssertUnwindSafe(call)) {
        Ok(reply) => reply,
        Err(payload) => Reply::error(format!(
            "hekaton shim failed: internal error: {}",
            hekaton_core::daemon::panic_message(payload.as_ref())
        )),
    }
}

fn to_result(reply: Reply) -> CallToolResult {
    let blocks = reply
        .blocks
        .into_iter()
        .map(|b| match b {
            Block::Text(t) => ContentBlock::text(t),
            Block::Image { data, mime } => ContentBlock::image(data, mime),
        })
        .collect();
    if reply.is_error {
        CallToolResult::error(blocks)
    } else {
        CallToolResult::success(blocks)
    }
}

/// One simple-mode call: translate it, run it through the same guarded path as a `computer` call
/// ([`run_call`]: approval, `only_apps`, audit and the owner card all unchanged), and shape the reply.
/// An acting call is followed by a `read`, so its reply carries a fresh numbered list.
pub async fn run_simple<A: Asker>(
    daemon: &Arc<dyn Daemon>,
    asker: Option<&A>,
    simple: &Simple,
    defaults: &ShimDefaults,
    session_id: &str,
    name: &str,
    args: &Map<String, Value>,
) -> Reply {
    let call = match simple.prepare(name, args) {
        Ok(call) => call,
        Err(reply) => return reply,
    };
    let payload = |mut m: Map<String, Value>| {
        m.entry("session_id")
            .or_insert_with(|| Value::String(session_id.to_string()));
        guarded_payload(defaults, &m)
    };
    let main = match payload(call.args.clone()) {
        Ok(p) => p,
        Err(reply) => return reply,
    };
    let reply = run_call(daemon, asker, main).await;
    simple.remember(&call, &reply);
    // An ambiguous label: read the screen filtered by it, so the reply can list the matches with
    // the numbers `press` takes right now.
    let reply = match simple.ambiguous_label(&call, &reply) {
        Some(label) => {
            let list = match payload(Simple::candidates_call(&label)) {
                Ok(p) => run_call(daemon, asker, p).await,
                Err(r) => r,
            };
            simple
                .with_candidates(&call, &label, &list)
                .unwrap_or(reply)
        }
        None => reply,
    };
    match simple.finish(&call, reply) {
        Ok(done) => done,
        Err(outcome) => {
            let list = match payload(simple_mode::list_call()) {
                Ok(p) => run_call(daemon, asker, p).await,
                Err(reply) => reply,
            };
            simple.with_list(&call, &outcome, &list)
        }
    }
}

/// The simple tools as the MCP tool list.
pub fn simple_tools(profile: Profile) -> Vec<Tool> {
    profile
        .definitions()
        .into_iter()
        .filter_map(|d| {
            let schema = d.get("inputSchema")?.as_object()?.clone();
            Some(Tool::new(
                d.get("name")?.as_str()?.to_string(),
                d.get("description")?.as_str()?.to_string(),
                Arc::new(schema),
            ))
        })
        .collect()
}

/// The server handler.
pub struct Shim {
    simple: Option<Simple>,
    daemon: Arc<dyn Daemon>,
    defaults: ShimDefaults,
    activity: Activity,
    session_id: String,
    calls: Arc<tokio::sync::Semaphore>,
    /// First-run setup and "ask before each step"; `None` in tests and embeddings.
    first: Option<Arc<FirstRun>>,
}

impl Shim {
    /// A shim forwarding over `link`, adding `defaults` to every call.
    pub fn new(link: Arc<DaemonLink>, defaults: ShimDefaults, activity: Activity) -> Self {
        Self::over(link, defaults, activity)
    }

    /// A shim over any [`Daemon`].
    pub fn over(daemon: Arc<dyn Daemon>, defaults: ShimDefaults, activity: Activity) -> Self {
        let unique = hekaton_core::token::generate_token().unwrap_or_else(|_| {
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_nanos())
                .to_string()
        });
        Self {
            simple: None,
            daemon,
            defaults,
            activity,
            session_id: format!(
                "hands-{}-{}",
                std::process::id(),
                &unique[..unique.len().min(32)]
            ),
            calls: Arc::new(tokio::sync::Semaphore::new(4)),
            first: None,
        }
    }

    /// Ask the first-run questions on this computer's first call, and honour `confirm_each`.
    pub fn with_first_run(mut self, first: FirstRun) -> Self {
        self.first = Some(Arc::new(first));
        self
    }

    /// The setup form on the first call of a computer not set up yet: one sentence for the reply on
    /// how it ended, or the chat note for a client without forms. `None`: nothing to say.
    async fn first_run(&self, peer: &Peer<RoleServer>, chat: bool) -> Option<String> {
        let first = self.first.as_ref()?;
        if !first.take_turn() {
            return None;
        }
        if !PeerAsker::supported(peer) {
            if chat {
                first.sent_chat_note();
            }
            return chat.then(|| hekaton_core::setup::CHAT_NOTE.to_string());
        }
        let params = first_run::form_params()?;
        match peer
            .create_elicitation_with_timeout(params, Some(first_run::FORM_WAIT))
            .await
        {
            Ok(r) => Some(first.form_answered(&r.action, r.content.as_ref())),
            // no answer: ask again in the next session, and let this call go on
            Err(_) => None,
        }
    }

    /// `confirm_each`: put a call that acts to the person. `Some(reply)` when it must not run.
    async fn confirm(
        &self,
        peer: &Peer<RoleServer>,
        payload: &Value,
        said_yes: bool,
    ) -> Option<Reply> {
        let first = self.first.as_ref()?;
        if !first.confirm_each() || !first_run::acts(payload) {
            return None;
        }
        let summary = first_run::summary(payload);
        if !PeerAsker::supported(peer) {
            return self.ask_in_chat(first, summary, said_yes);
        }
        let offer = Offer {
            token: String::new(),
            summary: summary.clone(),
            log_summary: summary,
            kind: "each".into(),
            step: 1,
            name: String::new(),
            rect: None,
        };
        let about = json!({"kind": "each", "card": offer.log_summary});
        self.daemon.note("approval_card", &about, true);
        let decision = PeerAsker(peer.clone()).ask(&offer).await;
        self.daemon.note(
            "approval_answer",
            &json!({"kind": "each", "answer": decision.word()}),
            decision == Decision::Allow,
        );
        match decision {
            Decision::Allow => None,
            Decision::Deny => Some(Reply::error(DECLINED_NOTE)),
            Decision::TimedOut => Some(Reply::error(TIMED_OUT_NOTE)),
            // the client could not show it after all: the model asks in chat
            Decision::Unavailable => self.ask_in_chat(first, offer.summary, said_yes),
        }
    }

    /// No card in this app: the model asks in chat. Its `confirmed` repeat runs only when this very
    /// call was put to the person before, so a first try with `confirmed` still asks.
    fn ask_in_chat(&self, first: &FirstRun, summary: String, said_yes: bool) -> Option<Reply> {
        if said_yes && first.was_asked(&summary) {
            return None;
        }
        first.asked_in_chat(&summary);
        Some(Reply::error(first_run::chat_confirm(&summary)))
    }

    /// Serve `profile`'s tools (the full profile is the default and changes nothing).
    pub fn with_profile(mut self, profile: Profile) -> Self {
        self.simple = profile.is_simple().then(|| Simple::new(profile));
        self
    }

    fn session_args(&self, mut args: Map<String, Value>) -> Map<String, Value> {
        args.entry("session_id")
            .or_insert_with(|| Value::String(self.session_id.clone()));
        with_owner_view(args, owner_view())
    }
}

impl ServerHandler for Shim {
    fn get_info(&self) -> ServerConfig {
        // what a program between the model and this server may count on
        let mut own = serde_json::Map::new();
        own.insert(
            "hekaton".into(),
            json!({"askFirst": self.defaults.ask_first, "frame": true, "settleWait": true}),
        );
        ServerConfig::new(
            ServerCapabilities::builder()
                .enable_experimental_with(
                    serde_json::from_value(Value::Object(own)).unwrap_or_default(),
                )
                .enable_tools()
                .build(),
        )
        .with_server_info(Implementation::new(
            mcp::SERVER_NAME,
            env!("CARGO_PKG_VERSION"),
        ))
        .with_instructions(hekaton_core::tool_schema::SERVER_INSTRUCTIONS)
    }

    async fn list_tools(
        &self,
        _request: Option<PaginatedRequestParams>,
        _context: RequestContext<RoleServer>,
    ) -> Result<ListToolsResult, McpError> {
        self.activity.touch();
        Ok(ListToolsResult::with_all_items(match &self.simple {
            Some(simple) => simple_tools(simple.profile()),
            None => vec![tool_definition()],
        }))
    }

    async fn call_tool(
        &self,
        request: CallToolRequestParams,
        context: RequestContext<RoleServer>,
    ) -> Result<CallToolResponse, McpError> {
        self.activity.touch();
        let setup_said = if self.simple.is_some() || request.name == TOOL_NAME {
            let is_step = request
                .arguments
                .as_ref()
                .is_some_and(hekaton_core::setup::is_setup_step);
            if is_step {
                None
            } else {
                self.first_run(&context.peer, self.simple.is_none()).await
            }
        } else {
            None
        };
        let reply = if let Some(simple) = &self.simple {
            match self.calls.clone().try_acquire_owned() {
                Err(_) => Reply::error(
                    "Hands is busy: four calls are already running; request was not executed",
                ),
                Ok(_permit) => {
                    let args = request.arguments.unwrap_or_default();
                    let (daemon, defaults, id) = (&self.daemon, &self.defaults, &self.session_id);
                    if PeerAsker::supported(&context.peer) {
                        let asker = PeerAsker(context.peer.clone());
                        run_simple(
                            daemon,
                            Some(&asker),
                            simple,
                            defaults,
                            id,
                            &request.name,
                            &args,
                        )
                        .await
                    } else {
                        run_simple::<PeerAsker>(
                            daemon,
                            None,
                            simple,
                            defaults,
                            id,
                            &request.name,
                            &args,
                        )
                        .await
                    }
                }
            }
        } else if request.name != TOOL_NAME {
            Reply::error(format!("Unknown tool: {}", request.name))
        } else if let (Some(first), Some(args)) = (
            self.first.as_ref(),
            request
                .arguments
                .as_ref()
                .filter(|a| hekaton_core::setup::is_setup_step(a)),
        ) {
            first.setup_step(args)
        } else {
            let mut args = self.session_args(request.arguments.unwrap_or_default());
            let said_yes = first_run::take_confirmed(&mut args);
            match (
                self.calls.clone().try_acquire_owned(),
                guarded_payload(&self.defaults, &args),
            ) {
                (Err(_), _) => Reply::error(
                    "Hands is busy: four calls are already running; request was not executed",
                ),
                (Ok(_), Err(reply)) => reply,
                (Ok(_permit), Ok(payload)) => {
                    if let Some(stop) = self.confirm(&context.peer, &payload, said_yes).await {
                        return Ok(to_result(stop).into());
                    }
                    // A client that declared elicitation gets a card instead of a flat refusal for
                    // the steps the owner can approve; any other client gets a chat code.
                    if PeerAsker::supported(&context.peer) {
                        let asker = PeerAsker(context.peer.clone());
                        run_call(&self.daemon, Some(&asker), payload).await
                    } else {
                        run_call::<PeerAsker>(&self.daemon, None, payload).await
                    }
                }
            }
        };
        self.activity.touch();
        let reply = match setup_said {
            Some(note) => with_note(reply, &note),
            None => reply,
        };
        let frame = (context.meta.0.0.contains_key(FRAME_META))
            .then(|| reply.frame.clone())
            .flatten();
        let mut result = to_result(reply);
        if let Some(frame) = frame {
            let mut meta = Map::new();
            meta.insert(FRAME_META.into(), frame);
            result.meta = Some(MetaObject(meta));
        }
        Ok(result.into())
    }
}

/// Everything the reaper thread needs, resolved once at start-up.
pub struct ReaperSetup {
    /// The decision logic and the records.
    pub reaper: Reaper,
    /// Reads the live process table.
    pub table: Box<dyn Fn() -> Option<ProcTable> + Send>,
    /// Shared with the handler.
    pub activity: Activity,
}

/// How often the reaper looks. Each look reads the whole process table, which is most of what an idle
/// shim costs, and an AI app can keep a shim for days. The look is only a fallback: a shim whose host
/// ends sees its input close and leaves at once. So it looks every 2 minutes, not every 30 s as the
/// Python shim did (`time.sleep(30)`); a shim with no host, or superseded, leaves at most 2 minutes later.
pub const REAPER_PERIOD: Duration = Duration::from_secs(120);

/// Removes this shim's record when it exits normally (the reaper removes it when it exits abnormally).
pub struct Cleanup {
    registry: Registry,
    pid: u32,
}

impl Cleanup {
    /// Remove the record.
    pub fn run(&self) {
        self.registry.unregister(self.pid);
    }
}

/// Register this shim and start the reaper thread. Best effort: any failure only means this shim is
/// never the one chosen to leave.
pub fn start_reaper(setup: ReaperSetup) -> Cleanup {
    let ReaperSetup {
        reaper,
        table,
        activity,
    } = setup;
    let cleanup = Cleanup {
        registry: reaper.registry.clone(),
        pid: reaper.me,
    };
    if let Some(t) = table() {
        let created = t.created_of(reaper.me);
        let started = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0.0, |d| d.as_secs_f64());
        reaper.registry.register(&ShimRecord {
            pid: reaper.me,
            spawner: spawner_pid(&t, reaper.me, &reaper.own_image),
            created,
            started,
        });
    }
    let _ = std::thread::Builder::new()
        .name("hekaton-reaper".into())
        .spawn(move || {
            loop {
                std::thread::sleep(REAPER_PERIOD);
                let Some(t) = table() else {
                    continue; // never leave on a detection failure
                };
                if reaper.should_exit(&t, activity.idle()) {
                    reaper.registry.unregister(reaper.me);
                    std::process::exit(0);
                }
            }
        });
    cleanup
}

/// Build the reaper for this process over `backend`'s process table. `None` when there is no backend
/// to read it from (an OS hekaton cannot drive).
pub fn reaper_for(
    backend: Arc<dyn hekaton_core::backend::Backend>,
    cfg: &hekaton_core::config::Config,
    activity: Activity,
) -> Option<ReaperSetup> {
    let exe = std::env::current_exe().ok()?;
    let own_name = exe.file_name()?.to_string_lossy().to_lowercase();
    let own_image = normcase(&exe.to_string_lossy());
    let reaper = Reaper {
        registry: Registry::new(cfg.paths().shims_dir()),
        me: std::process::id(),
        own_name,
        own_image,
        idle_limit: Duration::from_secs(u64::try_from(cfg.shim_idle_s()).unwrap_or(0)),
    };
    Some(ReaperSetup {
        reaper,
        table: Box::new(move || backend.process_table().ok().map(ProcTable::new)),
        activity,
    })
}

/// Serve MCP on stdin and stdout until the client hangs up.
pub fn serve_stdio(shim: Shim) -> Result<(), String> {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|e| format!("cannot start the async runtime: {e}"))?;
    runtime.block_on(async {
        let running = shim
            .serve(rmcp::transport::stdio())
            .await
            .map_err(|e| format!("MCP start-up failed: {e}"))?;
        running
            .waiting()
            .await
            .map(|_| ())
            .map_err(|e| format!("MCP server stopped: {e}"))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use hekaton_core::paths::Paths;
    use serde_json::json;

    fn dead_link() -> DaemonLink {
        // a port nothing listens on, and no way to start anything
        let port = std::net::TcpListener::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap()
            .port();
        DaemonLink::new(
            "127.0.0.1",
            port,
            Paths::in_dir(std::env::temp_dir().join("hk-shim-none")),
            None,
            Duration::from_secs(1),
        )
    }

    fn defaults() -> ShimDefaults {
        ShimDefaults {
            coords: "pixels".into(),
            only_apps: Vec::new(),
            ask_first: false,
        }
    }

    #[test]
    fn shim_sessions_are_stable_isolated_and_allow_explicit_override() {
        let first = Shim::new(Arc::new(dead_link()), defaults(), Activity::new());
        let second = Shim::new(Arc::new(dead_link()), defaults(), Activity::new());
        let a = first.session_args(Map::new());
        assert_eq!(a, first.session_args(Map::new()));
        assert_ne!(
            a["session_id"],
            second.session_args(Map::new())["session_id"]
        );
        let explicit = json!({"session_id": "operator-session", "action": "screenshot"});
        assert_eq!(
            first.session_args(explicit.as_object().unwrap().clone()),
            explicit.as_object().unwrap().clone()
        );
    }

    #[test]
    fn a_tool_text_file_is_read_whole_and_a_missing_or_blank_one_is_ignored() {
        let dir = std::env::temp_dir().join(format!("hk-tooltext-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let f = dir.join("text.txt");
        std::fs::write(&f, "Use the desktop.\nSecond line.\n").unwrap();
        assert_eq!(
            load_tool_text(&f).as_deref(),
            Some("Use the desktop.\nSecond line.")
        );
        std::fs::write(&f, "  \n").unwrap();
        assert_eq!(load_tool_text(&f), None);
        assert_eq!(load_tool_text(&dir.join("missing.txt")), None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_tool_is_the_python_tool() {
        let t = tool_definition();
        assert_eq!(t.name, "computer");
        assert_eq!(
            t.description.as_deref(),
            Some(hekaton_core::tool_schema::served_description())
        );
        assert_eq!(
            Value::Object((*t.input_schema).clone()),
            hekaton_core::tool_schema::served_schema()
        );
    }

    #[test]
    fn serialised_the_tool_matches_the_python_list_tools_entry() {
        let ours = serde_json::to_value(tool_definition()).unwrap();
        // 2026-10-28: the definition left the Python one behind (Windows/macOS, sessions, budgets);
        // tests/parity/python_list_tools.json stays as history.
        assert_eq!(
            ours,
            hekaton_core::tool_schema::tool_definition(),
            "name, description, inputSchema and _meta, and nothing else"
        );
    }

    #[test]
    fn a_bad_argument_is_an_error_reply_not_a_panic() {
        let r = forward(
            &dead_link(),
            &defaults(),
            json!({"coordinate": "no"}).as_object().unwrap(),
        );
        assert!(r.is_error);
        let Block::Text(t) = &r.blocks[0] else {
            panic!("text")
        };
        assert!(
            t.starts_with("Error executing tool computer:") && t.contains("coordinate"),
            "{t}"
        );
    }

    #[test]
    fn no_daemon_and_no_way_to_start_one_is_a_clear_error() {
        let r = forward(
            &dead_link(),
            &defaults(),
            json!({"action": "screenshot"}).as_object().unwrap(),
        );
        assert!(r.is_error);
        let Block::Text(t) = &r.blocks[0] else {
            panic!("text")
        };
        assert!(
            t.contains("unreachable") && t.contains("Start it with:"),
            "{t}"
        );
    }

    #[test]
    fn activity_measures_idle_time_and_touch_resets_it() {
        let a = Activity::new();
        std::thread::sleep(Duration::from_millis(30));
        assert!(a.idle() >= Duration::from_millis(25));
        a.touch();
        assert!(a.idle() < Duration::from_millis(25));
    }

    #[test]
    fn replies_become_mcp_results_with_the_error_flag() {
        let ok = serde_json::to_value(to_result(Reply {
            blocks: vec![
                Block::Text("hi".into()),
                Block::Image {
                    data: "AAAA".into(),
                    mime: "image/png".into(),
                },
            ],
            is_error: false,
            frame: None,
        }))
        .unwrap();
        assert_eq!(ok["content"][0], json!({"type": "text", "text": "hi"}));
        assert_eq!(
            ok["content"][1],
            json!({"type": "image", "data": "AAAA", "mimeType": "image/png"})
        );
        assert_eq!(ok["isError"], false);
        let bad = serde_json::to_value(to_result(Reply::error("no"))).unwrap();
        assert_eq!(bad["isError"], true);
    }

    // ------------------------------------------------------------------ approval cards

    use std::collections::VecDeque;

    const REFUSAL: &str = "refused: \"Send\" looks irreversible (send/submit/pay/delete/etc.); pass allow_irreversible=true if the user really wants this";

    fn test_offer() -> Offer {
        Offer {
            token: "tok1".into(),
            summary: "Click \"Send\" in Mail".into(),
            log_summary: "Click \"Send\" in Mail".into(),
            kind: "irreversible_button".into(),
            step: 1,
            name: "Send".into(),
            rect: Some(hekaton_core::backend::Rect::new(1, 2, 3, 4)),
        }
    }

    /// A daemon that stops with a card offer until the payload carries the token.
    #[derive(Default)]
    struct FakeDaemon {
        payloads: Mutex<Vec<Value>>,
        notes: Mutex<Vec<(String, Value)>>,
    }

    impl Daemon for FakeDaemon {
        fn exchange(&self, payload: &Value) -> Exchange {
            self.payloads.lock().unwrap().push(payload.clone());
            if payload.get("approval_token").and_then(Value::as_str) == Some("tok1") {
                Exchange::plain(Reply {
                    blocks: vec![Block::Text("clicked Send".into())],
                    is_error: false,
                    frame: None,
                })
            } else {
                let offer = (payload.get("approvable").and_then(Value::as_str) == Some("card"))
                    .then(test_offer);
                Exchange {
                    reply: Reply {
                        blocks: vec![Block::Text(REFUSAL.into())],
                        is_error: true,
                        frame: None,
                    },
                    offer,
                }
            }
        }

        fn note(&self, action: &str, args: &Value, _ok: bool) {
            self.notes
                .lock()
                .unwrap()
                .push((action.to_string(), args.clone()));
        }
    }

    #[test]
    fn a_card_tells_the_client_which_button_waits_and_where() {
        let v = serde_json::to_value(card_params(&test_offer()).unwrap()).unwrap();
        assert_eq!(
            v["_meta"][OFFER_META],
            json!({"kind": "irreversible_button", "name": "Send", "rect": [1, 2, 3, 4]}),
            "{v}"
        );
    }

    struct FixedAsker(Mutex<VecDeque<Decision>>, Mutex<Vec<String>>);

    impl FixedAsker {
        fn saying(d: &[Decision]) -> Self {
            Self(Mutex::new(d.iter().copied().collect()), Mutex::default())
        }
    }

    impl Asker for FixedAsker {
        async fn ask(&self, offer: &Offer) -> Decision {
            self.1.lock().unwrap().push(offer.summary.clone());
            self.0.lock().unwrap().pop_front().unwrap_or(Decision::Deny)
        }
    }

    fn rt() -> tokio::runtime::Runtime {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap()
    }

    fn texts(r: &Reply) -> Vec<String> {
        r.blocks
            .iter()
            .filter_map(|b| match b {
                Block::Text(t) => Some(t.clone()),
                Block::Image { .. } => None,
            })
            .collect()
    }

    fn click_send() -> Value {
        json!({"action": "click_text", "text": "Send"})
    }

    #[test]
    fn allow_resends_with_the_token_and_logs_card_and_answer() {
        let fake = Arc::new(FakeDaemon::default());
        let daemon: Arc<dyn Daemon> = fake.clone();
        let asker = FixedAsker::saying(&[Decision::Allow]);
        let r = rt().block_on(run_call(&daemon, Some(&asker), click_send()));
        assert_eq!(texts(&r), ["clicked Send"]);
        let sent = fake.payloads.lock().unwrap().clone();
        assert_eq!(sent.len(), 2);
        assert_eq!(sent[0]["approvable"], "card");
        assert!(sent[0].get("approval_token").is_none());
        assert_eq!(sent[1]["approval_token"], "tok1");
        assert_eq!(sent[1]["text"], "Send");
        assert_eq!(
            asker.1.lock().unwrap().as_slice(),
            ["Click \"Send\" in Mail"]
        );
        let notes = fake.notes.lock().unwrap().clone();
        assert_eq!(notes[0].0, "approval_card");
        assert_eq!(notes[1].0, "approval_answer");
        assert_eq!(notes[1].1["answer"], "allow");
    }

    #[test]
    fn deny_and_timeout_keep_the_refusal_and_add_a_do_not_retry_note() {
        for (d, note) in [
            (Decision::Deny, DECLINED_NOTE),
            (Decision::TimedOut, TIMED_OUT_NOTE),
        ] {
            let fake = Arc::new(FakeDaemon::default());
            let daemon: Arc<dyn Daemon> = fake.clone();
            let asker = FixedAsker::saying(&[d]);
            let r = rt().block_on(run_call(&daemon, Some(&asker), click_send()));
            assert_eq!(texts(&r), [REFUSAL, note], "{d:?}");
            assert!(r.is_error);
            assert_eq!(fake.payloads.lock().unwrap().len(), 1, "no resend");
            assert_eq!(fake.notes.lock().unwrap()[1].1["answer"], d.word());
        }
    }

    #[test]
    fn an_unavailable_card_leaves_the_refusal_exactly_as_it_was() {
        let fake = Arc::new(FakeDaemon::default());
        let daemon: Arc<dyn Daemon> = fake.clone();
        let asker = FixedAsker::saying(&[Decision::Unavailable]);
        let r = rt().block_on(run_call(&daemon, Some(&asker), click_send()));
        assert_eq!(texts(&r), [REFUSAL]);
        assert_eq!(fake.payloads.lock().unwrap().len(), 1);
    }

    #[test]
    fn without_an_asker_the_call_asks_for_a_chat_code_and_shows_no_card() {
        let fake = Arc::new(FakeDaemon::default());
        let daemon: Arc<dyn Daemon> = fake.clone();
        let r = rt().block_on(run_call::<FixedAsker>(&daemon, None, click_send()));
        assert_eq!(texts(&r), [REFUSAL]);
        assert_eq!(fake.payloads.lock().unwrap()[0]["approvable"], "chat");
        assert!(fake.notes.lock().unwrap().is_empty());
    }

    #[test]
    fn a_batch_stops_asking_after_the_card_cap() {
        // a daemon that offers a card on every trip, token or not
        struct Always(Mutex<usize>);
        impl Daemon for Always {
            fn exchange(&self, _payload: &Value) -> Exchange {
                *self.0.lock().unwrap() += 1;
                Exchange {
                    reply: Reply::error(REFUSAL),
                    offer: Some(test_offer()),
                }
            }
        }
        let always = Arc::new(Always(Mutex::new(0)));
        let daemon: Arc<dyn Daemon> = always.clone();
        let asker = FixedAsker::saying(&[Decision::Allow; 20]);
        let r = rt().block_on(run_call(&daemon, Some(&asker), click_send()));
        assert_eq!(texts(&r), [REFUSAL]);
        assert_eq!(asker.1.lock().unwrap().len(), MAX_CARDS_PER_CALL);
        assert_eq!(*always.0.lock().unwrap(), MAX_CARDS_PER_CALL + 1);
    }

    #[test]
    fn only_an_accepted_allow_is_a_yes() {
        let allow = json!({"decision": "Allow"});
        let deny = json!({"decision": "Deny"});
        assert_eq!(
            decision_from(&ElicitationAction::Accept, Some(&allow)),
            Decision::Allow
        );
        assert_eq!(
            decision_from(&ElicitationAction::Accept, Some(&deny)),
            Decision::Deny
        );
        assert_eq!(
            decision_from(&ElicitationAction::Accept, None),
            Decision::Deny
        );
        assert_eq!(
            decision_from(&ElicitationAction::Decline, Some(&allow)),
            Decision::Deny
        );
        assert_eq!(
            decision_from(&ElicitationAction::Cancel, Some(&allow)),
            Decision::Deny
        );
    }

    #[test]
    fn the_card_is_a_form_with_an_allow_deny_choice_defaulting_to_deny() {
        let p = serde_json::to_value(card_params(&test_offer()).unwrap()).unwrap();
        assert_eq!(p["mode"], "form");
        assert_eq!(p["message"], "Hekaton wants to: Click \"Send\" in Mail");
        assert_eq!(
            p["requestedSchema"]["properties"]["decision"]["enum"],
            json!(["Allow", "Deny"])
        );
        assert_eq!(
            p["requestedSchema"]["properties"]["decision"]["default"],
            "Deny"
        );
    }

    // A real MCP client on the other end of a pipe: it declares (or not) the elicitation capability,
    // answers the card the way the test says, and reports what the tool call returned.
    struct Run {
        result: Value,
        payloads: Vec<Value>,
        cards: Vec<Value>,
    }

    fn drive(capabilities: Value, answer: Option<Value>) -> Run {
        drive_args(capabilities, answer, click_send())
    }

    fn drive_args(capabilities: Value, answer: Option<Value>, arguments: Value) -> Run {
        drive_full(capabilities, answer.into_iter().collect(), arguments, None)
    }

    /// One call through a real client pipe. `answers` answer the elicitations in order, the last
    /// one again for any after it; none: each elicitation gets an error.
    fn drive_full(
        capabilities: Value,
        answers: Vec<Value>,
        arguments: Value,
        first: Option<Arc<crate::first_run::FirstRun>>,
    ) -> Run {
        use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
        let fake = Arc::new(FakeDaemon::default());
        let daemon: Arc<dyn Daemon> = fake.clone();
        let mut shim = Shim::over(daemon, defaults(), Activity::new());
        if let Some(f) = first {
            shim.first = Some(f);
        }
        let (cli, srv) = tokio::io::duplex(1 << 16);
        let (srv_r, srv_w) = tokio::io::split(srv);
        let (cli_r, mut cli_w) = tokio::io::split(cli);
        let (result, cards) = rt().block_on(async move {
            let running = tokio::spawn(async move { shim.serve((srv_r, srv_w)).await });
            let mut lines = BufReader::new(cli_r).lines();
            let send = |v: Value| {
                let mut b = v.to_string().into_bytes();
                b.push(b'\n');
                b
            };
            let init = json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {
                "protocolVersion": "2025-06-18", "capabilities": capabilities,
                "clientInfo": {"name": "fake", "version": "0"}}});
            cli_w.write_all(&send(init)).await.unwrap();
            let _ = lines.next_line().await.unwrap().unwrap();
            cli_w
                .write_all(&send(
                    json!({"jsonrpc": "2.0", "method": "notifications/initialized"}),
                ))
                .await
                .unwrap();
            let call = json!({"jsonrpc": "2.0", "id": 2, "method": "tools/call", "params": {
                "name": "computer", "arguments": arguments}});
            cli_w.write_all(&send(call)).await.unwrap();
            let mut cards = Vec::new();
            let result = loop {
                let line = lines.next_line().await.unwrap().expect("server closed");
                let v: Value = serde_json::from_str(&line).unwrap();
                if v["method"] == "elicitation/create" {
                    let answer = answers.get(cards.len()).or(answers.last());
                    cards.push(v["params"].clone());
                    let reply = match answer {
                        Some(a) => json!({"jsonrpc": "2.0", "id": v["id"], "result": a}),
                        None => json!({"jsonrpc": "2.0", "id": v["id"],
                                       "error": {"code": -32601, "message": "no"}}),
                    };
                    cli_w.write_all(&send(reply)).await.unwrap();
                } else if v["id"] == 2 {
                    break v["result"].clone();
                }
            };
            drop(cli_w);
            running.abort();
            (result, cards)
        });
        let payloads = fake.payloads.lock().unwrap().clone();
        Run {
            result,
            payloads,
            cards,
        }
    }

    fn setup_config() -> (std::path::PathBuf, hekaton_core::paths::Paths) {
        let dir = std::env::temp_dir().join(format!(
            "hekaton-shim-setup-{}-{}",
            std::process::id(),
            hekaton_core::token::generate_token().unwrap_or_default()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let paths = hekaton_core::paths::Paths::in_dir(&dir);
        std::fs::write(paths.config(), "{}").unwrap();
        (dir, paths)
    }

    fn first_run(paths: &hekaton_core::paths::Paths) -> crate::first_run::FirstRun {
        crate::first_run::FirstRun::new(hekaton_core::config::Config::new(
            paths.clone(),
            hekaton_core::env::MapEnv::new(),
        ))
    }

    #[test]
    fn the_first_call_shows_the_setup_form_and_ask_each_puts_the_call_to_the_person() {
        let (dir, paths) = setup_config();
        let form =
            json!({"action": "accept", "content": {"work": hekaton_core::setup::WORK_CHOICES[1]}});
        let allow = json!({"action": "accept", "content": {"decision": "Allow"}});
        let run = drive_full(
            json!({"elicitation": {"form": {}}}),
            vec![form, allow],
            json!({"action": "click_text", "text": "Send"}),
            Some(Arc::new(first_run(&paths))),
        );
        assert_eq!(run.cards[0]["message"], hekaton_core::setup::FORM_MESSAGE);
        assert_eq!(run.cards[1]["message"], "Hekaton wants to: click \"Send\"");
        let texts = result_texts(&run.result).join("\n");
        assert!(texts.contains("clicked Send"), "{texts}");
        assert!(texts.contains("asks before each step"), "{texts}");
        // the next session is not asked again
        let run = drive_full(
            json!({}),
            vec![],
            json!({"action": "screenshot"}),
            Some(Arc::new(first_run(&paths))),
        );
        assert!(
            !result_texts(&run.result)
                .join("\n")
                .contains("first-time setup")
        );
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn without_forms_the_questions_go_through_chat_and_each_call_waits_for_a_yes() {
        let (dir, paths) = setup_config();
        // one MCP session: one server process, one FirstRun
        let session = Arc::new(first_run(&paths));
        let step = json!({"action": "setup", "work": "each", "prefer": "cost"});
        let run = drive_full(json!({}), vec![], step.clone(), Some(session.clone()));
        assert!(
            run.result["isError"] == json!(true),
            "a setup step before the questions went out is the model answering for the person"
        );
        let run = drive_full(
            json!({}),
            vec![],
            json!({"action": "screenshot"}),
            Some(session.clone()),
        );
        assert!(
            result_texts(&run.result)
                .join("\n")
                .contains("first-time setup")
        );
        let run = drive_full(json!({}), vec![], step, Some(session.clone()));
        assert!(
            run.payloads.is_empty(),
            "a setup step never reaches the daemon"
        );
        assert!(
            result_texts(&run.result)
                .join("\n")
                .contains("asks before each step")
        );
        let click = json!({"action": "click_text", "text": "Send"});
        let run = drive_full(json!({}), vec![], click.clone(), Some(session.clone()));
        assert!(
            run.payloads.is_empty(),
            "not sent before the person said yes"
        );
        assert!(
            result_texts(&run.result)
                .join("\n")
                .contains("May I click \"Send\"?")
        );
        let mut yes = click;
        yes["confirmed"] = json!(true);
        let run = drive_full(json!({}), vec![], yes.clone(), Some(session.clone()));
        assert_eq!(run.payloads.len(), 1);
        assert!(run.payloads[0].get("confirmed").is_none());
        // the yes is used up, and a call never put to the person is asked even with `confirmed`
        let run = drive_full(json!({}), vec![], yes, Some(session.clone()));
        assert!(run.payloads.is_empty(), "one yes is one call");
        let mut other = json!({"action": "click_text", "text": "Delete", "confirmed": true});
        let run = drive_full(json!({}), vec![], other.take(), Some(session));
        assert!(
            run.payloads.is_empty(),
            "confirmed on a first try still asks"
        );
        let _ = std::fs::remove_dir_all(dir);
    }

    fn result_texts(v: &Value) -> Vec<String> {
        v["content"]
            .as_array()
            .unwrap()
            .iter()
            .map(|b| b["text"].as_str().unwrap().to_string())
            .collect()
    }

    #[test]
    fn a_client_with_elicitation_gets_a_card_and_allow_carries_on() {
        let r = drive(
            json!({"elicitation": {"form": {}}}),
            Some(json!({"action": "accept", "content": {"decision": "Allow"}})),
        );
        assert_eq!(r.cards.len(), 1);
        assert_eq!(r.cards[0]["mode"], "form");
        assert_eq!(
            r.cards[0]["message"],
            "Hekaton wants to: Click \"Send\" in Mail"
        );
        assert_eq!(result_texts(&r.result), ["clicked Send"]);
        assert_eq!(r.payloads.len(), 2);
        assert_eq!(r.payloads[1]["approval_token"], "tok1");
    }

    #[test]
    fn a_declined_card_returns_the_refusal_and_the_do_not_retry_note() {
        for answer in [
            json!({"action": "decline"}),
            json!({"action": "cancel"}),
            json!({"action": "accept", "content": {"decision": "Deny"}}),
        ] {
            let r = drive(json!({"elicitation": {"form": {}}}), Some(answer));
            assert_eq!(r.cards.len(), 1);
            assert_eq!(result_texts(&r.result), [REFUSAL, DECLINED_NOTE]);
            assert_eq!(r.result["isError"], true);
            assert_eq!(r.payloads.len(), 1, "no resend");
        }
    }

    #[test]
    fn a_card_the_client_cannot_show_leaves_the_plain_refusal() {
        let r = drive(json!({"elicitation": {"form": {}}}), None);
        assert_eq!(r.cards.len(), 1);
        assert_eq!(result_texts(&r.result), [REFUSAL]);
        assert_eq!(r.payloads.len(), 1);
    }

    #[test]
    fn a_client_without_elicitation_gets_no_card_and_a_chat_code_call() {
        let r = drive(json!({}), None);
        assert!(r.cards.is_empty());
        assert_eq!(result_texts(&r.result), [REFUSAL]);
        assert_eq!(r.payloads[0]["approvable"], "chat");
        assert!(
            r.payloads[0]["session_id"]
                .as_str()
                .unwrap()
                .starts_with("hands-")
        );
    }

    #[test]
    fn the_approval_code_reaches_the_daemon_and_a_models_token_does_not() {
        let r = drive_args(
            json!({}),
            None,
            json!({"action": "click_text", "text": "Send", "approval_code": "K7QM",
                   "approval_token": "tok1", "approvable": "card"}),
        );
        assert_eq!(r.payloads[0]["approval_code"], "K7QM");
        assert!(r.payloads[0].get("approval_token").is_none());
        assert_eq!(r.payloads[0]["approvable"], "chat");
        // and inside a batch it still rides top level
        let r = drive_args(
            json!({}),
            None,
            json!({"actions": [{"action": "click_text", "text": "Send"}], "approval_code": "K7QM"}),
        );
        assert_eq!(r.payloads[0]["approval_code"], "K7QM");
    }

    // ------------------------------------------------------------------ simple mode

    /// A daemon that refuses a press of "Send" until it sees approval_code K7QM, does everything
    /// else, and answers a `read` with a three-item list.
    #[derive(Default)]
    struct SimpleDaemon {
        payloads: Mutex<Vec<Value>>,
    }

    impl Daemon for SimpleDaemon {
        fn exchange(&self, payload: &Value) -> Exchange {
            self.payloads.lock().unwrap().push(payload.clone());
            let action = payload["action"].as_str().unwrap_or("");
            let text = payload["text"].as_str().unwrap_or("");
            let said = match action {
                "read" if payload["filter"] == "Dup" => {
                    "window Notes (Notes)\n4 Button \"Dup\"\n9 Link \"Dup page\"".to_string()
                }
                "read" => {
                    "window Notes (Notes)\n1 Button \"Save\"\n2 Edit \"Body\"\n3 Button \"Send\""
                        .to_string()
                }
                "click_text" if text == "Dup" => {
                    return Exchange::plain(Reply::error(
                        "2 matches for 'Dup', ambiguous: 1: 'Dup'@[3, 4], 2: 'Dup page'@[5, 6]. Pass nth to pick one",
                    ));
                }
                "click_text" if text == "Send" && payload.get("approval_code").is_none() => {
                    return Exchange::plain(Reply::error(
                        "Needs the owner's OK. Show them this in chat: \"Hekaton wants to: Click Send\". Ask them to run \"hekaton approve K7QM\" then repeat the call with approval_code \"K7QM\".",
                    ));
                }
                "press" if text == "99" => {
                    return Exchange::plain(Reply::error(
                        "no element 99 in the last read of that window; read it first",
                    ));
                }
                "press" => format!("pressed {text} Button 'Save'\nscreen settled in 90 ms"),
                _ => format!("did {action}\nscreen settled in 90 ms"),
            };
            Exchange::plain(Reply {
                blocks: vec![
                    Block::Text(said),
                    Block::Image {
                        data: "AAAA".into(),
                        mime: "image/png".into(),
                    },
                ],
                is_error: false,
                frame: None,
            })
        }
    }

    fn run_simple_tool(
        daemon: &Arc<SimpleDaemon>,
        simple: &Simple,
        name: &str,
        args: Value,
    ) -> Reply {
        let d: Arc<dyn Daemon> = daemon.clone();
        rt().block_on(run_simple::<FixedAsker>(
            &d,
            None,
            simple,
            &defaults(),
            "hands-test",
            name,
            args.as_object().unwrap(),
        ))
    }

    fn actions_sent(daemon: &SimpleDaemon) -> Vec<String> {
        daemon
            .payloads
            .lock()
            .unwrap()
            .iter()
            .map(|p| p["action"].as_str().unwrap_or("").to_string())
            .collect()
    }

    #[test]
    fn an_acting_call_answers_with_one_line_and_a_fresh_list_and_no_picture() {
        let daemon = Arc::new(SimpleDaemon::default());
        let simple = Simple::new(Profile::Simple);
        let r = run_simple_tool(&daemon, &simple, "press", json!({"target": "2"}));
        assert!(!r.is_error);
        assert!(
            r.blocks.iter().all(|b| matches!(b, Block::Text(_))),
            "no image"
        );
        assert_eq!(
            texts(&r),
            [
                "pressed 2 Button 'Save'\nwindow Notes (Notes)\n1 Button \"Save\"\n2 Edit \"Body\"\n3 Button \"Send\""
            ]
        );
        assert_eq!(actions_sent(&daemon), ["press", "read"]);
        let sent = daemon.payloads.lock().unwrap().clone();
        assert_eq!(sent[0]["shot"], false);
        assert_eq!(
            sent[0]["approvable"], "chat",
            "same guarded path as computer"
        );
        assert_eq!(sent[1]["limit"], 40);
        assert!(
            sent[0]["session_id"]
                .as_str()
                .unwrap()
                .starts_with("hands-")
        );
    }

    #[test]
    fn look_is_the_list_alone() {
        let daemon = Arc::new(SimpleDaemon::default());
        let simple = Simple::new(Profile::Simple);
        let r = run_simple_tool(&daemon, &simple, "look", json!({"filter": "save"}));
        assert!(!r.is_error);
        assert!(texts(&r)[0].starts_with("window Notes (Notes)\n1 Button"));
        assert_eq!(actions_sent(&daemon), ["read"]);
        assert_eq!(daemon.payloads.lock().unwrap()[0]["filter"], "save");
    }

    #[test]
    fn a_failed_action_is_the_error_alone_with_a_next_line() {
        let daemon = Arc::new(SimpleDaemon::default());
        let simple = Simple::new(Profile::Simple);
        let r = run_simple_tool(&daemon, &simple, "press", json!({"target": 99}));
        assert!(r.is_error);
        let t = &texts(&r)[0];
        assert!(t.starts_with("no element 99"), "{t}");
        assert!(
            t.lines().last().unwrap().starts_with("Next: call look"),
            "{t}"
        );
        assert!(!t.contains("window Notes"), "no list after a failure");
        assert_eq!(actions_sent(&daemon), ["press"], "no read was sent");
    }

    #[test]
    fn an_ambiguous_label_comes_back_with_numbers_press_accepts_now() {
        let daemon = Arc::new(SimpleDaemon::default());
        let simple = Simple::new(Profile::Simple);
        let r = run_simple_tool(&daemon, &simple, "press", json!({"target": "Dup"}));
        assert!(r.is_error);
        let t = &texts(&r)[0];
        assert!(
            t.contains("4 Button \"Dup\"") && t.contains("9 Link \"Dup page\""),
            "{t}"
        );
        assert!(t.lines().last().unwrap().contains("press 4"), "{t}");
        assert!(!t.contains("nth"), "{t}");
        assert_eq!(actions_sent(&daemon), ["click_text", "read"]);
        let sent = daemon.payloads.lock().unwrap().clone();
        assert_eq!(sent[1]["filter"], "Dup");
    }

    #[test]
    fn approve_resends_the_refused_call_with_the_code_and_says_when_nothing_waits() {
        let daemon = Arc::new(SimpleDaemon::default());
        let simple = Simple::new(Profile::Simple);
        let none = run_simple_tool(&daemon, &simple, "approve", json!({"code": "K7QM"}));
        assert!(none.is_error);
        assert!(texts(&none)[0].contains("Nothing is waiting"));
        assert!(
            daemon.payloads.lock().unwrap().is_empty(),
            "nothing was sent"
        );

        let refused = run_simple_tool(&daemon, &simple, "press", json!({"target": "Send"}));
        assert!(refused.is_error);
        assert!(texts(&refused)[0].contains("Needs the owner's OK"));
        let ok = run_simple_tool(&daemon, &simple, "approve", json!({"code": "K7QM"}));
        assert!(!ok.is_error, "{ok:?}");
        let sent = daemon.payloads.lock().unwrap().clone();
        let again = &sent[1];
        assert_eq!(
            (again["action"].as_str(), again["text"].as_str()),
            (Some("click_text"), Some("Send"))
        );
        assert_eq!(again["approval_code"], "K7QM");
        assert!(texts(&ok)[0].contains("3 Button \"Send\""), "list follows");
        // used up
        let twice = run_simple_tool(&daemon, &simple, "approve", json!({"code": "K7QM"}));
        assert!(twice.is_error);
    }

    #[test]
    fn simple_profiles_list_their_tools_and_the_full_profile_is_unchanged() {
        let names = |p: Profile| -> Vec<String> {
            simple_tools(p)
                .into_iter()
                .map(|t| t.name.to_string())
                .collect()
        };
        assert_eq!(names(Profile::Simple).len(), 9);
        assert_eq!(names(Profile::SimpleVision).len(), 11);
        assert_eq!(names(Profile::Simple)[0], "look");
        assert!(simple_tools(Profile::Full).is_empty());
        let shim = Shim::new(Arc::new(dead_link()), defaults(), Activity::new());
        assert!(shim.simple.is_none());
        assert!(shim.with_profile(Profile::Full).simple.is_none());
    }
}

#[cfg(test)]
mod view_tests {
    use super::*;

    fn m(v: Value) -> Map<String, Value> {
        match v {
            Value::Object(m) => m,
            _ => unreachable!(),
        }
    }

    #[test]
    fn the_owner_view_fills_in_only_where_the_call_said_nothing() {
        let a = with_owner_view(m(json!({"action": "left_click"})), Some("text"));
        assert_eq!(a["view"], "text");
        let a = with_owner_view(
            m(json!({"action": "left_click", "shot": true})),
            Some("text"),
        );
        assert!(!a.contains_key("view"));
        let a = with_owner_view(
            m(json!({"action": "goto", "view": "picture"})),
            Some("text"),
        );
        assert_eq!(a["view"], "picture");
        let a = with_owner_view(
            m(json!({"action": "folder", "view": "details"})),
            Some("text"),
        );
        assert_eq!(a["view"], "details");
        let a = with_owner_view(m(json!({"action": "folder"})), Some("text"));
        assert!(!a.contains_key("view"));
        let a = with_owner_view(m(json!({"action": "left_click"})), Some("picture"));
        assert!(!a.contains_key("view"));
        let a = with_owner_view(m(json!({"action": "left_click"})), None);
        assert!(!a.contains_key("view"));
    }
}
