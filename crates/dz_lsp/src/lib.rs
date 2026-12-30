//! The Dazzle language server (spec §17.4): the compiler with a different front end.
//!
//! Built on `lsp-server` rather than the `tower-lsp` §17.4 first named. The compiler is
//! single-threaded by construction — `Ty` holds `Rc`s — so an [`Analysis`] cannot live in
//! the `Send + Sync` state tower-lsp hands its async handlers. A synchronous loop owns
//! everything instead, which also makes "the query sees every edit sent before it" true by
//! construction rather than by locking.
//!
//! A project is re-checked once the editor has been quiet for [`SETTLE`], or at once when a
//! query needs it, with unsaved buffers standing in for the files on disk. Analysis runs in
//! [`Mode::Editor`]: past a syntax error the tree is still resolved and typed, so queries
//! keep working, while the diagnostics stay those of the first phase that failed.

mod convert;
pub mod ide;
mod stdio;

use std::collections::{HashMap, HashSet, VecDeque};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::{Path, PathBuf};
use std::rc::{Rc, Weak};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::time::Duration;

use lsp_server::{Connection, ErrorCode, Message, Notification, Request, RequestId, Response};
use lsp_types::notification::{self as notif, Notification as _};
use lsp_types::request::{self as req, Request as _};
use lsp_types::{
    CallHierarchyIncomingCall, CallHierarchyIncomingCallsParams, CallHierarchyItem,
    CallHierarchyOutgoingCall, CallHierarchyOutgoingCallsParams, CallHierarchyPrepareParams,
    CallHierarchyServerCapability, CodeAction, CodeActionKind, CodeActionOrCommand,
    CodeActionParams, CodeActionProviderCapability, CodeActionResponse, CompletionItem,
    CompletionItemKind, CompletionOptions, CompletionParams, CompletionResponse,
    DiagnosticRelatedInformation, DiagnosticSeverity, DidChangeTextDocumentParams,
    DidCloseTextDocumentParams, DidOpenTextDocumentParams, DidSaveTextDocumentParams,
    DocumentFormattingParams, DocumentHighlight, DocumentHighlightParams, DocumentSymbol,
    DocumentSymbolParams, DocumentSymbolResponse, Documentation, GotoDefinitionParams,
    GotoDefinitionResponse, Hover, HoverContents, HoverParams, HoverProviderCapability,
    ImplementationProviderCapability, InlayHint, InlayHintKind, InlayHintLabel, InlayHintParams,
    InlayHintTooltip, Location, LogMessageParams, MarkupContent, MarkupKind, MessageType,
    NumberOrString, OneOf, ParameterInformation, ParameterLabel, Position, PrepareRenameResponse,
    PublishDiagnosticsParams, Range, ReferenceParams, RenameOptions, RenameParams, SaveOptions,
    SemanticToken, SemanticTokenModifier, SemanticTokenType, SemanticTokens,
    SemanticTokensFullOptions, SemanticTokensLegend, SemanticTokensOptions, SemanticTokensParams,
    SemanticTokensResult, SemanticTokensServerCapabilities, ServerCapabilities, SignatureHelp,
    SignatureHelpOptions, SignatureHelpParams, SignatureInformation, SymbolInformation, SymbolKind,
    TextDocumentPositionParams, TextDocumentSyncCapability, TextDocumentSyncKind,
    TextDocumentSyncOptions, TextDocumentSyncSaveOptions, TextEdit, Url, WorkspaceEdit,
    WorkspaceSymbolParams, WorkspaceSymbolResponse,
};
use serde::{de::DeserializeOwned, Serialize};
use serde_json::Value;

use dz_driver::{Analysis, Mode};
use dz_span::{FileId, SourceFile, SourceMap, Span};

pub use convert::path_key;

type BoxError = Box<dyn std::error::Error + Send + Sync>;

/// How long the editor must be quiet before a project is re-checked. Short enough to feel
/// immediate, long enough that a burst of keystrokes costs one analysis rather than one each.
const SETTLE: Duration = Duration::from_millis(150);

/// The protocol's "the request was valid but could not be carried out" (LSP 3.17).
const REQUEST_FAILED: i32 = -32803;

/// Dazzle's own request for the links in a `dazzle.toml`, which is not a document the server
/// is told about: the VS Code extension asks for them from a link provider of its own.
const MANIFEST_LINKS: &str = "dazzle/manifestLinks";

#[derive(serde::Deserialize)]
struct ManifestLinksParams {
    uri: Url,
}

#[derive(serde::Serialize)]
struct ManifestLink {
    range: Range,
    target: Url,
    tooltip: String,
}

/// Serve the protocol on stdin and stdout until the client says to stop.
pub fn run() -> Result<(), BoxError> {
    let (connection, writer) = stdio::connect();
    let params = connection.initialize(serde_json::to_value(capabilities())?)?;
    let shown = hints_shown(&params);
    let snippets = takes_snippets(&params);
    let folders = folders_opened(&params);
    Server { shown, snippets, folders, ..Server::new(connection) }.main_loop()?;
    writer.join().map_err(|_| "the thread that writes to the client panicked")??;
    Ok(())
}

/// Which inlay hints the editor asked for, in its `initializationOptions`: `{"inlayHints":
/// {"drops": false}}` turns the drop hints off. The VS Code extension sends its
/// `dazzle.inlayHints.drops` setting there, and starts the server again when it changes.
fn hints_shown(initialize: &Value) -> ide::HintsShown {
    let mut shown = ide::HintsShown::default();
    let options = initialize.get("initializationOptions").and_then(|o| o.get("inlayHints"));
    if let Some(drops) = options.and_then(|h| h.get("drops")).and_then(Value::as_bool) {
        shown.drops = drops;
    }
    shown
}

/// The projects the editor opened a folder at: the `dazzle.toml` in each.
fn folders_opened(initialize: &Value) -> Vec<PathBuf> {
    let named = initialize.get("workspaceFolders").and_then(Value::as_array);
    let mut uris: Vec<&Value> = named.into_iter().flatten().filter_map(|f| f.get("uri")).collect();
    if uris.is_empty() {
        uris.extend(initialize.get("rootUri"));
    }
    uris.into_iter()
        .filter_map(|u| Url::parse(u.as_str()?).ok()?.to_file_path().ok())
        .map(|dir| dir.join("dazzle.toml"))
        .filter(|m| m.is_file())
        .collect()
}

/// Whether the editor's completion takes snippets, with tab stops to fill in: the `///`
/// stub is one, and without them it is sent as plain text.
fn takes_snippets(initialize: &Value) -> bool {
    initialize
        .pointer("/capabilities/textDocument/completion/completionItem/snippetSupport")
        .and_then(Value::as_bool)
        .unwrap_or(false)
}

fn capabilities() -> ServerCapabilities {
    ServerCapabilities {
        text_document_sync: Some(TextDocumentSyncCapability::Options(TextDocumentSyncOptions {
            open_close: Some(true),
            // Whole buffers. Files are small, and analysis re-reads the project anyway.
            change: Some(TextDocumentSyncKind::FULL),
            save: Some(TextDocumentSyncSaveOptions::SaveOptions(SaveOptions {
                include_text: Some(false),
            })),
            ..Default::default()
        })),
        hover_provider: Some(HoverProviderCapability::Simple(true)),
        definition_provider: Some(OneOf::Left(true)),
        references_provider: Some(OneOf::Left(true)),
        document_highlight_provider: Some(OneOf::Left(true)),
        rename_provider: Some(OneOf::Right(RenameOptions {
            prepare_provider: Some(true),
            work_done_progress_options: Default::default(),
        })),
        document_symbol_provider: Some(OneOf::Left(true)),
        workspace_symbol_provider: Some(OneOf::Left(true)),
        document_formatting_provider: Some(OneOf::Left(true)),
        // Quick fixes (`ctrl+.`). What is offered comes from the diagnostics themselves,
        // so this needs no options beyond being on (spec §17.4).
        code_action_provider: Some(CodeActionProviderCapability::Simple(true)),
        inlay_hint_provider: Some(OneOf::Left(true)),
        implementation_provider: Some(ImplementationProviderCapability::Simple(true)),
        call_hierarchy_provider: Some(CallHierarchyServerCapability::Simple(true)),
        semantic_tokens_provider: Some(SemanticTokensServerCapabilities::SemanticTokensOptions(
            SemanticTokensOptions {
                work_done_progress_options: Default::default(),
                legend: SemanticTokensLegend {
                    token_types: ide::TokenClass::ALL.iter().map(|c| token_type(*c)).collect(),
                    token_modifiers: vec![
                        SemanticTokenModifier::DECLARATION,
                        SemanticTokenModifier::READONLY,
                    ],
                },
                range: None,
                full: Some(SemanticTokensFullOptions::Bool(true)),
            },
        )),
        signature_help_provider: Some(SignatureHelpOptions {
            trigger_characters: Some(vec!["(".to_owned(), ",".to_owned()]),
            retrigger_characters: None,
            work_done_progress_options: Default::default(),
        }),
        completion_provider: Some(CompletionOptions {
            // `/` for the doc comment stub, when it makes a `///` (D-0171).
            trigger_characters: Some(vec![".".to_owned(), ":".to_owned(), "/".to_owned()]),
            ..Default::default()
        }),
        ..Default::default()
    }
}

/// An open editor buffer.
struct Doc {
    uri: Url,
    path: PathBuf,
    text: String,
    /// The nearest `dazzle.toml` above the file, if any.
    manifest: Option<PathBuf>,
}

struct Project {
    manifest: PathBuf,
    /// Something it reads has changed since `current` was computed.
    dirty: bool,
    current: Option<Rc<Analysis>>,
    /// The latest analysis in which everything parsed. Completion falls back on it when the
    /// line being typed has broken the code around it.
    clean: Option<Rc<Analysis>>,
    /// What this project says of each document it says something of. Another project may say
    /// something of the same one, a library's, so what the editor is told is every project's
    /// ([`Server::publish_of`]). A document that had none and still has none is not told so
    /// again (T-0289).
    published: HashMap<Url, Vec<lsp_types::Diagnostic>>,
    /// The manifests of the modules in it, by [`path_key`]: a change to one of them is a change
    /// to it.
    modules: HashSet<String>,
}

impl Project {
    fn new(manifest: PathBuf) -> Project {
        Project {
            manifest,
            dirty: true,
            current: None,
            clean: None,
            published: HashMap::new(),
            modules: HashSet::new(),
        }
    }
}

struct Server {
    conn: Connection,
    /// The manifests of the folders the editor opened: each is a project the user has at hand,
    /// with a file of it open or not.
    folders: Vec<PathBuf>,
    /// Open buffers, by [`path_key`].
    docs: HashMap<String, Doc>,
    /// Projects, by the [`path_key`] of their manifest.
    projects: HashMap<String, Project>,
    /// Open buffers belonging to no project whose syntax check is stale.
    loose: HashSet<String>,
    /// What the body-kills hints walked, for the analysis it was walked in (T-0330, row 4):
    /// the editor asks again on every scroll, and the walk only changes with the program.
    /// The analysis is held weakly, so a newer one is never kept from replacing it.
    body_kills: Option<(Weak<Analysis>, dz_flow::ties::BodyKillsCache)>,
    /// Which inlay hints the editor wants.
    shown: ide::HintsShown,
    /// Whether the editor's completion takes snippets.
    snippets: bool,
}

type Answer = Result<Value, (i32, String)>;

/// What the client has sent and is not answered yet. A request it takes back while it waits
/// here is never worked on: a completion asked for behind a cancelled one waited for that too
/// (T-0860).
struct Inbox {
    from: mpsc::Receiver<Message>,
    waiting: VecDeque<Message>,
    /// The requests taken back, still owed an answer.
    cancelled: Vec<RequestId>,
}

impl Inbox {
    /// The connection hands over one message at a time, each only when it is asked for, so a
    /// thread asks: what comes behind a message is then known before it is worked on.
    fn new(conn: &Connection) -> Inbox {
        let (to, from) = mpsc::channel();
        let receiver = conn.receiver.clone();
        std::thread::spawn(move || receiver.iter().try_for_each(|m| to.send(m)));
        Inbox { from, waiting: VecDeque::new(), cancelled: Vec::new() }
    }

    fn put(&mut self, m: Message) {
        match &m {
            Message::Notification(n) if n.method == notif::Cancel::METHOD => {
                let id = n.params.get("id").cloned();
                let Some(id) = id.and_then(|id| serde_json::from_value::<RequestId>(id).ok())
                else {
                    return;
                };
                let of = |m: &Message| matches!(m, Message::Request(r) if r.id == id);
                if let Some(at) = self.waiting.iter().position(of) {
                    self.waiting.remove(at);
                    self.cancelled.push(id);
                }
            }
            _ => self.waiting.push_back(m),
        }
    }

    /// The next message, waiting for one no longer than `wait`.
    fn next(&mut self, wait: Option<Duration>) -> Result<Message, RecvTimeoutError> {
        loop {
            while let Ok(m) = self.from.try_recv() {
                self.put(m);
            }
            if let Some(m) = self.waiting.pop_front() {
                return Ok(m);
            }
            let m = match wait {
                Some(wait) => self.from.recv_timeout(wait)?,
                None => self.from.recv().map_err(|_| RecvTimeoutError::Disconnected)?,
            };
            self.put(m);
        }
    }
}

impl Server {
    fn new(conn: Connection) -> Server {
        Server {
            conn,
            folders: Vec::new(),
            docs: HashMap::new(),
            projects: HashMap::new(),
            loose: HashSet::new(),
            body_kills: None,
            shown: ide::HintsShown::default(),
            snippets: false,
        }
    }

    fn main_loop(mut self) -> Result<(), BoxError> {
        let mut inbox = Inbox::new(&self.conn);
        loop {
            let pending = !self.loose.is_empty() || self.projects.values().any(|p| p.dirty);
            let msg = if pending {
                match inbox.next(Some(SETTLE)) {
                    Ok(m) => m,
                    Err(RecvTimeoutError::Timeout) => {
                        self.flush();
                        continue;
                    }
                    Err(RecvTimeoutError::Disconnected) => return Ok(()),
                }
            } else {
                match inbox.next(None) {
                    Ok(m) => m,
                    Err(_) => return Ok(()),
                }
            };
            for id in inbox.cancelled.drain(..) {
                let code = ErrorCode::RequestCanceled as i32;
                let answer = Response::new_err(id, code, "cancelled".to_owned());
                let _ = self.conn.sender.send(answer.into());
            }
            match msg {
                Message::Request(r) => {
                    // `Connection::handle_shutdown` waits for `exit` where the inbox has
                    // already taken it from.
                    if r.method == req::Shutdown::METHOD {
                        self.conn.sender.send(Response::new_ok(r.id, ()).into())?;
                        while let Ok(m) = inbox.next(Some(Duration::from_secs(30))) {
                            if matches!(m, Message::Notification(n) if n.method == notif::Exit::METHOD)
                            {
                                break;
                            }
                        }
                        return Ok(());
                    }
                    self.on_request(r);
                }
                Message::Notification(n) => self.on_notification(n),
                Message::Response(_) => {}
            }
        }
    }

    // --- documents ---------------------------------------------------------------------

    fn on_notification(&mut self, n: Notification) {
        match n.method.as_str() {
            notif::DidOpenTextDocument::METHOD => {
                if let Ok(p) = serde_json::from_value::<DidOpenTextDocumentParams>(n.params) {
                    self.open(p.text_document.uri, p.text_document.text);
                }
            }
            notif::DidChangeTextDocument::METHOD => {
                if let Ok(p) = serde_json::from_value::<DidChangeTextDocumentParams>(n.params) {
                    // Full sync: the last change is the whole buffer.
                    if let Some(change) = p.content_changes.into_iter().last() {
                        self.change(&p.text_document.uri, change.text);
                    }
                }
            }
            notif::DidSaveTextDocument::METHOD => {
                if let Ok(p) = serde_json::from_value::<DidSaveTextDocumentParams>(n.params) {
                    if let Some(key) = key_of(&p.text_document.uri) {
                        self.mark(&key);
                    }
                }
            }
            notif::DidCloseTextDocument::METHOD => {
                if let Ok(p) = serde_json::from_value::<DidCloseTextDocumentParams>(n.params) {
                    self.close(&p.text_document.uri);
                }
            }
            notif::DidChangeWatchedFiles::METHOD => self.files_changed(),
            _ => {}
        }
    }

    fn open(&mut self, uri: Url, text: String) {
        let Ok(path) = uri.to_file_path() else { return };
        let key = path_key(&path);
        let manifest = find_manifest(&path);
        let in_project = manifest.is_some();
        self.docs.insert(key.clone(), Doc { uri, path, text, manifest });
        self.mark(&key);
        if in_project {
            self.mark_folders();
        }
    }

    /// The folder that is open may be of an application, and the files open its library's: what
    /// an edit of them does to it is shown too, and a rename reaches it (T-1168).
    /// [`Server::release`] lets go of one they are no part of.
    fn mark_folders(&mut self) {
        for folder in self.folders.clone() {
            if !self.projects.contains_key(&path_key(&folder)) {
                self.mark_project(&folder);
            }
        }
    }

    fn change(&mut self, uri: &Url, text: String) {
        let Some(key) = key_of(uri) else { return };
        if let Some(doc) = self.docs.get_mut(&key) {
            doc.text = text;
        }
        self.mark(&key);
    }

    fn close(&mut self, uri: &Url) {
        let Some(key) = key_of(uri) else { return };
        let Some(doc) = self.docs.remove(&key) else { return };
        match doc.manifest {
            // The file on disk takes over from the buffer, which may say something else.
            Some(m) => self.mark_project(&m),
            None => {
                self.loose.remove(&key);
                self.publish(doc.uri, Vec::new());
            }
        }
    }

    /// A `.dz` file or a manifest was created, changed or deleted. Which project a buffer
    /// belongs to may have changed with it, and any project's file list may have.
    fn files_changed(&mut self) {
        let keys: Vec<String> = self.docs.keys().cloned().collect();
        for key in keys {
            if let Some(doc) = self.docs.get_mut(&key) {
                doc.manifest = find_manifest(&doc.path);
            }
            self.mark(&key);
        }
        if self.docs.values().any(|d| d.manifest.is_some()) {
            self.mark_folders();
        }
        for p in self.projects.values_mut() {
            p.dirty = true;
        }
    }

    fn mark(&mut self, key: &str) {
        let Some(doc) = self.docs.get(key) else { return };
        match doc.manifest.clone() {
            Some(m) => self.mark_project(&m),
            None => {
                self.loose.insert(key.to_owned());
            }
        }
    }

    /// The project at `manifest` is to be checked again, and so is every one that depends on
    /// it: an application's errors follow from its library's text (T-1168).
    fn mark_project(&mut self, manifest: &Path) {
        let key = path_key(manifest);
        for p in self.projects.values_mut() {
            p.dirty |= p.modules.contains(&key);
        }
        self.projects.entry(key).or_insert_with(|| Project::new(manifest.to_owned())).dirty = true;
    }

    // --- analysis ----------------------------------------------------------------------

    /// Let go of every project no open buffer belongs to: nothing asks about it any more, and
    /// its analysis is the whole program and `std` with it (T-0870). Its diagnostics go too,
    /// since nothing would correct them. Done once the editor is quiet and not as a buffer
    /// closes, so going from one file of a project to another keeps it. A buffer of `std`
    /// itself belongs to no project, and is answered from whichever is there.
    fn release(&mut self) {
        let shows_std =
            |d: &Doc| d.manifest.is_none() && embedded_for_key(&path_key(&d.path)).is_some();
        if self.docs.values().any(shows_std) {
            return;
        }
        let mut used: HashSet<String> =
            self.docs.values().filter_map(|d| d.manifest.as_deref().map(path_key)).collect();
        // Nor of a folder that is open and has nothing to do with them.
        let around: Vec<String> = (self.folders.iter().map(|f| path_key(f)))
            .filter(|f| {
                let project = self.projects.get(f);
                project.is_some_and(|p| {
                    p.current.is_none() && p.dirty || p.modules.iter().any(|m| used.contains(m))
                }) && !used.is_empty()
            })
            .collect();
        used.extend(around);
        let unused: Vec<String> =
            self.projects.keys().filter(|k| !used.contains(*k)).cloned().collect();
        for key in unused {
            let Some(project) = self.projects.remove(&key) else { continue };
            for uri in project.published.into_keys() {
                self.publish_of(uri);
            }
        }
    }

    /// Re-check everything stale and publish what changed.
    fn flush(&mut self) {
        self.release();
        let dirty: Vec<String> =
            self.projects.iter().filter(|(_, p)| p.dirty).map(|(k, _)| k.clone()).collect();
        for key in dirty {
            self.analyse(&key);
        }
        // Whether a folder has to do with the open files is known only now.
        self.release();
        for key in std::mem::take(&mut self.loose) {
            if let Some(doc) = self.docs.get(&key) {
                let (uri, diags) = (doc.uri.clone(), syntax_diagnostics(doc));
                self.publish(uri, diags);
            }
        }
    }

    /// Re-check a whole project and publish what changed. Whole, because there is no
    /// incremental analysis yet; §17.2's per-module cache is owed by M9 (deferral register).
    fn analyse(&mut self, key: &str) {
        let Some(project) = self.projects.get(key) else { return };
        let manifest = project.manifest.clone();

        let docs = &self.docs;
        let overlay = |p: &Path| docs.get(&path_key(p)).map(|d| d.text.clone());
        // A compiler panic is a compiler bug, but it must not take the editor's server down
        // with it: the next edit may well avoid whatever triggered it. Editor mode checks
        // trees with errors in them, the least-travelled path through the checker, so when it
        // panics build mode still gets the diagnostics out.
        let run = |mode| {
            catch_unwind(AssertUnwindSafe(|| dz_driver::analyse_with(&manifest, &overlay, mode)))
        };
        let analysis = match run(Mode::Editor) {
            Ok(a) => Rc::new(a),
            Err(_) => {
                self.log(format!(
                    "the compiler panicked checking {} around an error; this is a compiler bug",
                    manifest.display()
                ));
                match run(Mode::Build) {
                    Ok(a) => Rc::new(a),
                    Err(_) => {
                        if let Some(p) = self.projects.get_mut(key) {
                            p.dirty = false;
                        }
                        return;
                    }
                }
            }
        };

        let mut by_uri: HashMap<Url, Vec<lsp_types::Diagnostic>> = HashMap::new();
        let fallback = self.uri_for(&manifest);
        let diags: Vec<_> = analysis.diags.iter().collect();
        for (at, d) in diags.iter().enumerate() {
            let mut converted = to_lsp(&analysis.map, d, &|p| self.uri_for(p), fallback.as_ref());
            if d.code == Some(dz_diag::codes::OLDER_MODULE) {
                // Shown where the error it comes before is: an editor lists by file, and a line
                // of another file's dazzle.toml is nowhere near it. Of the project's own module
                // it is not shown at all, since most of the errors here are half-typed text.
                let own = analysis.ws.as_ref().map(|ws| ws.module(ws.root).manifest);
                if d.primary_span().map(|(file, _)| file) == own {
                    continue;
                }
                let above = diags
                    .get(at + 1)
                    .and_then(|e| to_lsp(&analysis.map, e, &|p| self.uri_for(p), None));
                if let (Some((uri, note)), Some((place, error))) = (&mut converted, above) {
                    *uri = place;
                    note.range = error.range;
                }
            }
            if let Some((uri, diag)) = converted {
                by_uri.entry(uri).or_default().push(diag);
            }
        }
        // An open file next to the manifest that its `sources` do not list is not part of
        // the project, but it still deserves a syntax check.
        for doc in self.docs.values() {
            let ours = doc.manifest.as_deref().map(path_key).as_deref() == Some(key);
            if ours && file_in(&analysis, &path_key(&doc.path)).is_none() {
                by_uri.insert(doc.uri.clone(), syntax_diagnostics(doc));
            }
        }

        // Only what changed is sent: a file that had diagnostics and has none now is cleared,
        // and a file that had none and still has none — most of them, `std`'s editor copies
        // among them — is not told so again on every keystroke (T-0289).
        by_uri.retain(|_, diags| !diags.is_empty());
        let Some(project) = self.projects.get_mut(key) else { return };
        let mut told: Vec<Url> = by_uri.keys().cloned().collect();
        told.extend(project.published.keys().filter(|u| !by_uri.contains_key(*u)).cloned());
        project.published = by_uri;
        project.dirty = false;
        let modules = analysis.ws.iter().flat_map(|ws| ws.modules());
        project.modules = (modules.filter(|m| !m.embedded && m.foreign.is_none()))
            .map(|m| path_key(&m.manifest_path))
            .collect();
        if analysis.parsed_cleanly {
            project.clean = Some(analysis.clone());
        }
        project.current = Some(analysis);

        for uri in told {
            self.publish_of(uri);
        }
    }

    /// Tell the editor what every project says of `uri`, each thing once.
    fn publish_of(&self, uri: Url) {
        let mut all: Vec<lsp_types::Diagnostic> = Vec::new();
        for d in self.projects.values().filter_map(|p| p.published.get(&uri)).flatten() {
            if !all.contains(d) {
                all.push(d.clone());
            }
        }
        self.publish(uri, all);
    }

    /// The latest analysis of the document's project, however old, and the document's file
    /// in it; an analysis is made only where there is none yet, or the file is not in it.
    fn latest_analysis(&mut self, uri: &Url) -> Option<(Rc<Analysis>, FileId)> {
        let key = key_of(uri)?;
        if let Some(analysis) = self.project_of(&key).and_then(|p| p.current.clone()) {
            if let Some(file) = file_in(&analysis, &key) {
                return Some((analysis, file));
            }
        }
        self.analysis_for(uri)
    }

    fn project_of(&self, key: &str) -> Option<&Project> {
        let manifest = self.docs.get(key)?.manifest.as_ref()?;
        self.projects.get(&path_key(manifest))
    }

    /// The up-to-date analysis of the project a document belongs to, and the document's
    /// file in it. Analyses now rather than waiting for the editor to settle: a query must
    /// answer about the text as it is.
    fn analysis_for(&mut self, uri: &Url) -> Option<(Rc<Analysis>, FileId)> {
        let key = key_of(uri)?;
        // A copy of the prelude or of a standard module belongs to no project and may be part
        // of any, so any analysis that has the file answers for it — reached by going to a
        // definition, which analysed a project first.
        if embedded_for_key(&key).is_some() {
            return self.projects.values().find_map(|p| {
                let analysis = p.current.clone()?;
                let file = file_in(&analysis, &key)?;
                Some((analysis, file))
            });
        }
        let manifest = match self.docs.get(&key) {
            Some(d) => d.manifest.clone(),
            None => find_manifest(&uri.to_file_path().ok()?),
        }?;
        let pk = path_key(&manifest);
        if self.projects.get(&pk).is_none_or(|p| p.dirty) {
            self.mark_project(&manifest);
            self.analyse(&pk);
        }
        let analysis = self.projects.get(&pk)?.current.clone()?;
        let file = file_in(&analysis, &key)?;
        Some((analysis, file))
    }

    /// The up-to-date analyses of the other projects that one of `places` of `analysis`, a file
    /// and an offset in it, is a part of, with the first that is. A library's own project does not know who uses it: they
    /// do (T-1168).
    fn others_at(
        &mut self,
        analysis: &Analysis,
        places: &[(FileId, u32)],
    ) -> Vec<(Rc<Analysis>, FileId, u32)> {
        // One to a file; and `std`'s sources are in every project, and no project's.
        let mut files: Vec<(String, &str, u32)> = Vec::new();
        for (file, offset) in places {
            let source = analysis.map.get(*file);
            let key = path_key(source.path());
            let embedded = source.path().to_string_lossy().starts_with('<');
            if !embedded && !files.iter().any(|(k, _, _)| *k == key) {
                files.push((key, source.text(), *offset));
            }
        }
        if files.is_empty() {
            return Vec::new();
        }
        let own = analysis.ws.as_ref().map(|ws| path_key(&ws.module(ws.root).manifest_path));
        let mut manifests: Vec<PathBuf> =
            self.projects.values().map(|p| p.manifest.clone()).collect();
        manifests.sort();
        let mut out = Vec::new();
        for manifest in manifests {
            let at = path_key(&manifest);
            if own.as_ref() == Some(&at) {
                continue;
            }
            if self.projects.get(&at).is_none_or(|p| p.dirty) {
                self.mark_project(&manifest);
                self.analyse(&at);
            }
            let Some(other) = self.projects.get(&at).and_then(|p| p.current.clone()) else {
                continue;
            };
            let found = files.iter().find_map(|(key, text, offset)| {
                let file = file_in(&other, key)?;
                (other.map.get(file).text() == *text).then_some((file, *offset))
            });
            out.extend(found.map(|(file, offset)| (other, file, offset)));
        }
        out
    }

    /// [`Server::others_at`], for the name at `offset`: at it, or at its declaration or a use.
    fn others_with(
        &mut self,
        analysis: &Analysis,
        file: FileId,
        offset: u32,
    ) -> Vec<(Rc<Analysis>, FileId, u32)> {
        let mut places = vec![(file, offset)];
        let named = ide::references(analysis, file, offset, true);
        places.extend(named.into_iter().map(|(f, s)| (f, s.start)));
        self.others_at(analysis, &places)
    }

    /// The editor's text for a document, or the file on disk when it is not open.
    fn text_of(&self, uri: &Url) -> Option<(PathBuf, String)> {
        let path = uri.to_file_path().ok()?;
        match self.docs.get(&path_key(&path)) {
            Some(doc) => Some((path, doc.text.clone())),
            None => {
                let text = std::fs::read_to_string(&path).ok()?;
                Some((path, text))
            }
        }
    }

    /// The URI to report a file under: the editor's own spelling when it has the file open,
    /// so a diagnostic lands on the buffer rather than on a differently-cased twin.
    fn uri_for(&self, path: &Path) -> Option<Url> {
        // A pseudo-path (`<std>/text/string.dz`) names nothing on disk; it is
        // shown from a copy that does.
        if path.to_string_lossy().starts_with('<') {
            return Url::from_file_path(embedded_copy(&path.to_string_lossy().replace('\\', "/"))?)
                .ok();
        }
        if let Some(doc) = self.docs.get(&path_key(path)) {
            return Some(doc.uri.clone());
        }
        Url::from_file_path(path).ok()
    }

    fn locations(&self, a: &Analysis, spans: Vec<(FileId, Span)>) -> Vec<Location> {
        spans
            .into_iter()
            .filter_map(|(f, s)| {
                let source = a.map.get(f);
                Some(Location::new(self.uri_for(source.path())?, convert::range(source, s)))
            })
            .collect()
    }

    fn publish(&self, uri: Url, diagnostics: Vec<lsp_types::Diagnostic>) {
        let params = PublishDiagnosticsParams::new(uri, diagnostics, None);
        self.notify(notif::PublishDiagnostics::METHOD, params);
    }

    fn log(&self, message: String) {
        eprintln!("dz lsp: {message}");
        self.notify(
            notif::LogMessage::METHOD,
            LogMessageParams { typ: MessageType::ERROR, message },
        );
    }

    fn notify(&self, method: &str, params: impl Serialize) {
        let n = Notification::new(method.to_owned(), params);
        let _ = self.conn.sender.send(Message::Notification(n));
    }

    // --- queries -----------------------------------------------------------------------

    fn on_request(&mut self, r: Request) {
        let id = r.id.clone();
        let method = r.method.clone();
        let response = match catch_unwind(AssertUnwindSafe(|| self.dispatch(r))) {
            Ok(Some(Ok(value))) => Response::new_ok(id, value),
            Ok(Some(Err((code, message)))) => Response::new_err(id, code, message),
            Ok(None) => Response::new_err(
                id,
                ErrorCode::MethodNotFound as i32,
                format!("`{method}` is not supported"),
            ),
            Err(_) => Response::new_err(
                id,
                ErrorCode::InternalError as i32,
                format!(
                    "the language server panicked answering `{method}`; this is a compiler bug"
                ),
            ),
        };
        let _ = self.conn.sender.send(Message::Response(response));
    }

    fn dispatch(&mut self, r: Request) -> Option<Answer> {
        /// Decode the parameters, run the handler, encode its answer. A handler's `Err` is
        /// a message for the user — "cannot rename a keyword" — not a protocol failure.
        fn call<P: DeserializeOwned, R: Serialize>(
            params: Value,
            f: impl FnOnce(P) -> Result<R, String>,
        ) -> Answer {
            let p = serde_json::from_value(params)
                .map_err(|e| (ErrorCode::InvalidParams as i32, e.to_string()))?;
            let answer = f(p).map_err(|m| (REQUEST_FAILED, m))?;
            serde_json::to_value(answer)
                .map_err(|e| (ErrorCode::InternalError as i32, e.to_string()))
        }
        let params = r.params;
        Some(match r.method.as_str() {
            req::HoverRequest::METHOD => call(params, |p| Ok(self.hover(p))),
            req::GotoDefinition::METHOD => call(params, |p| Ok(self.definition(p))),
            req::References::METHOD => call(params, |p| Ok(self.references(p))),
            req::GotoImplementation::METHOD => call(params, |p| Ok(self.implementation(p))),
            req::CallHierarchyPrepare::METHOD => {
                call(params, |p| Ok(self.prepare_call_hierarchy(p)))
            }
            req::CallHierarchyIncomingCalls::METHOD => call(params, |p| Ok(self.incoming_calls(p))),
            req::CallHierarchyOutgoingCalls::METHOD => call(params, |p| Ok(self.outgoing_calls(p))),
            req::DocumentHighlightRequest::METHOD => call(params, |p| Ok(self.highlight(p))),
            req::PrepareRenameRequest::METHOD => call(params, |p| self.prepare_rename(p)),
            req::Rename::METHOD => call(params, |p| self.rename(p)),
            req::DocumentSymbolRequest::METHOD => call(params, |p| Ok(self.symbols(p))),
            req::WorkspaceSymbolRequest::METHOD => call(params, |p| Ok(self.workspace_symbols(p))),
            req::Formatting::METHOD => call(params, |p| Ok(self.format(p))),
            req::Completion::METHOD => call(params, |p| Ok(self.complete(p))),
            req::SignatureHelpRequest::METHOD => call(params, |p| Ok(self.signature_help(p))),
            req::InlayHintRequest::METHOD => call(params, |p| Ok(self.inlay_hints(p))),
            req::CodeActionRequest::METHOD => call(params, |p| Ok(self.code_actions(p))),
            req::SemanticTokensFullRequest::METHOD => call(params, |p| Ok(self.semantic_tokens(p))),
            MANIFEST_LINKS => call(params, |p| Ok(self.manifest_links(p))),
            _ => return None,
        })
    }

    fn hover(&mut self, p: HoverParams) -> Option<Hover> {
        let at = p.text_document_position_params;
        let (analysis, file) = self.analysis_for(&at.text_document.uri)?;
        let source = analysis.map.get(file);
        let info = ide::info_at(&analysis, file, convert::offset(source, at.position))?;
        Some(Hover {
            contents: HoverContents::Markup(MarkupContent {
                kind: MarkupKind::Markdown,
                value: info.hover?,
            }),
            range: Some(convert::range(source, info.span)),
        })
    }

    fn definition(&mut self, p: GotoDefinitionParams) -> Option<GotoDefinitionResponse> {
        let at = p.text_document_position_params;
        let (analysis, file) = self.analysis_for(&at.text_document.uri)?;
        let source = analysis.map.get(file);
        let info = ide::info_at(&analysis, file, convert::offset(source, at.position))?;
        let location = self.locations(&analysis, vec![info.definition?]).pop()?;
        Some(GotoDefinitionResponse::Scalar(location))
    }

    fn references(&mut self, p: ReferenceParams) -> Option<Vec<Location>> {
        let at = p.text_document_position;
        let (analysis, file) = self.analysis_for(&at.text_document.uri)?;
        let offset = convert::offset(analysis.map.get(file), at.position);
        let declared = p.context.include_declaration;
        let spans = ide::references(&analysis, file, offset, declared);
        let mut found = self.locations(&analysis, spans);
        for (other, file, offset) in self.others_with(&analysis, file, offset) {
            let spans = ide::references(&other, file, offset, declared);
            for place in self.locations(&other, spans) {
                if !found.contains(&place) {
                    found.push(place);
                }
            }
        }
        Some(found)
    }

    /// A trait's `impl`s, a trait function's implementations, a struct's derived structs, a
    /// method's overrides (T-0289).
    fn implementation(&mut self, p: GotoDefinitionParams) -> Option<GotoDefinitionResponse> {
        let at = p.text_document_position_params;
        let (analysis, file) = self.analysis_for(&at.text_document.uri)?;
        let offset = convert::offset(analysis.map.get(file), at.position);
        let mut found = self.locations(&analysis, ide::implementations(&analysis, file, offset));
        for (other, file, offset) in self.others_with(&analysis, file, offset) {
            for place in self.locations(&other, ide::implementations(&other, file, offset)) {
                if !found.contains(&place) {
                    found.push(place);
                }
            }
        }
        Some(GotoDefinitionResponse::Array(found))
    }

    fn call_item(&self, a: &Analysis, item: &ide::CallItem) -> Option<CallHierarchyItem> {
        let source = a.map.get(item.file);
        Some(CallHierarchyItem {
            name: item.name.clone(),
            kind: match item.kind {
                ide::CallKind::Function => SymbolKind::FUNCTION,
                ide::CallKind::Method => SymbolKind::METHOD,
                ide::CallKind::Constructor => SymbolKind::CONSTRUCTOR,
            },
            tags: None,
            detail: None,
            uri: self.uri_for(source.path())?,
            range: convert::range(source, item.span),
            selection_range: convert::range(source, item.name_span),
            data: None,
        })
    }

    /// The function at the cursor, which the incoming and outgoing calls start from: they
    /// are asked with this item, and find the function again by its name's place.
    fn prepare_call_hierarchy(
        &mut self,
        p: CallHierarchyPrepareParams,
    ) -> Option<Vec<CallHierarchyItem>> {
        let at = p.text_document_position_params;
        let (analysis, file) = self.analysis_for(&at.text_document.uri)?;
        let offset = convert::offset(analysis.map.get(file), at.position);
        let item = ide::call_item_at(&analysis, file, offset)?;
        Some(vec![self.call_item(&analysis, &item)?])
    }

    /// Which analysis and offset a call hierarchy item names.
    fn item_at(&mut self, item: &CallHierarchyItem) -> Option<(Rc<Analysis>, FileId, u32)> {
        let (analysis, file) = self.analysis_for(&item.uri)?;
        let offset = convert::offset(analysis.map.get(file), item.selection_range.start);
        Some((analysis, file, offset))
    }

    fn incoming_calls(
        &mut self,
        p: CallHierarchyIncomingCallsParams,
    ) -> Option<Vec<CallHierarchyIncomingCall>> {
        let (analysis, file, offset) = self.item_at(&p.item)?;
        let mut asked = vec![(analysis.clone(), file, offset)];
        asked.extend(self.others_with(&analysis, file, offset));
        let mut found: Vec<CallHierarchyIncomingCall> = Vec::new();
        for (analysis, file, offset) in asked {
            for (from, spans) in ide::incoming_calls(&analysis, file, offset) {
                let source = analysis.map.get(from.file);
                let from_ranges = spans.iter().map(|s| convert::range(source, *s)).collect();
                let Some(from) = self.call_item(&analysis, &from) else { continue };
                if !found.iter().any(|c| c.from == from) {
                    found.push(CallHierarchyIncomingCall { from, from_ranges });
                }
            }
        }
        Some(found)
    }

    fn outgoing_calls(
        &mut self,
        p: CallHierarchyOutgoingCallsParams,
    ) -> Option<Vec<CallHierarchyOutgoingCall>> {
        let (analysis, file, offset) = self.item_at(&p.item)?;
        let source = analysis.map.get(file);
        let calls = ide::outgoing_calls(&analysis, file, offset);
        Some(
            calls
                .into_iter()
                .filter_map(|(to, spans)| {
                    // Ranges in the calling function's own file, as the protocol asks.
                    let from_ranges = spans.iter().map(|s| convert::range(source, *s)).collect();
                    Some(CallHierarchyOutgoingCall {
                        to: self.call_item(&analysis, &to)?,
                        from_ranges,
                    })
                })
                .collect(),
        )
    }

    fn highlight(&mut self, p: DocumentHighlightParams) -> Option<Vec<DocumentHighlight>> {
        let at = p.text_document_position_params;
        let (analysis, file) = self.analysis_for(&at.text_document.uri)?;
        let source = analysis.map.get(file);
        let spans = ide::references(&analysis, file, convert::offset(source, at.position), true);
        Some(
            spans
                .into_iter()
                .filter(|(f, _)| *f == file)
                .map(|(_, s)| DocumentHighlight { range: convert::range(source, s), kind: None })
                .collect(),
        )
    }

    fn prepare_rename(
        &mut self,
        p: TextDocumentPositionParams,
    ) -> Result<Option<PrepareRenameResponse>, String> {
        let Some((analysis, file)) = self.analysis_for(&p.text_document.uri) else {
            return Ok(None);
        };
        // Code that does not parse may hide uses of the name, and a rename that misses one
        // breaks the program in a way no diagnostic points back to.
        if !analysis.parsed_cleanly {
            return Err("fix the syntax errors first: a rename could miss uses of the name in code that does not parse".to_owned());
        }
        let source = analysis.map.get(file);
        let span = ide::prepare_rename(&analysis, file, convert::offset(source, p.position))?;
        Ok(Some(PrepareRenameResponse::Range(convert::range(source, span))))
    }

    fn rename(&mut self, p: RenameParams) -> Result<Option<WorkspaceEdit>, String> {
        let at = p.text_document_position;
        let Some((analysis, file)) = self.analysis_for(&at.text_document.uri) else {
            return Ok(None);
        };
        if !analysis.parsed_cleanly {
            return Err("fix the syntax errors first: a rename could miss uses of the name in code that does not parse".to_owned());
        }
        let offset = convert::offset(analysis.map.get(file), at.position);
        let mut asked = vec![(analysis.clone(), file, offset)];
        asked.extend(self.others_with(&analysis, file, offset));
        let mut changes: HashMap<Url, Vec<TextEdit>> = HashMap::new();
        // Each project that has the name is renamed in and checked: a library's own knows
        // nothing of the applications that use it.
        for (analysis, file, offset) in asked {
            if !analysis.parsed_cleanly {
                return Err(format!(
                    "fix the syntax errors in {} first: it uses this file, and a rename could \
                     miss uses of the name in code that does not parse",
                    project_name(&analysis)
                ));
            }
            let spans = ide::rename(&analysis, file, offset, &p.new_name)?;
            self.try_rename(&analysis, &spans, &p.new_name)?;
            for loc in self.locations(&analysis, spans) {
                let edits = changes.entry(loc.uri).or_default();
                if !edits.iter().any(|e| e.range == loc.range) {
                    edits.push(TextEdit::new(loc.range, p.new_name.clone()));
                }
            }
        }
        Ok(Some(WorkspaceEdit::new(changes)))
    }

    /// The rename, made on a copy of the program and checked (spec §17.4): it is refused where
    /// the program would not check, or would mean something else (T-0829).
    fn try_rename(
        &mut self,
        analysis: &Analysis,
        spans: &[(FileId, Span)],
        new: &str,
    ) -> Result<(), String> {
        let texts: HashMap<String, String> = ide::renamed_texts(analysis, spans, new)
            .into_iter()
            .map(|(f, text)| (path_key(analysis.map.get(f).path()), text))
            .collect();
        for (file, _) in spans {
            let path = analysis.map.get(*file).path();
            if ide::not_ours(path) {
                return Err(format!(
                    "it is used in {}, a fetched dependency, which is not yours to change",
                    path.display()
                ));
            }
        }
        let manifest = (analysis.ws.as_ref())
            .map(|ws| ws.module(ws.root).manifest_path.clone())
            .ok_or("the file belongs to no project")?;
        let docs = &self.docs;
        let overlay = |p: &Path| {
            let key = path_key(p);
            texts.get(&key).cloned().or_else(|| docs.get(&key).map(|d| d.text.clone()))
        };
        let after = catch_unwind(AssertUnwindSafe(|| {
            dz_driver::analyse_with(&manifest, &overlay, Mode::Editor)
        }))
        .map_err(|_| "the compiler panicked checking the rename; this is a compiler bug")?;
        let place = |a: &Analysis, file: FileId, span: Span| {
            let f = a.map.get(file);
            let name = f.path().file_name().unwrap_or_default().to_string_lossy().into_owned();
            format!("{name}:{}", f.location(span.start as usize).line)
        };
        match ide::rename_breaks(analysis, &after, spans, new) {
            None => Ok(()),
            Some(ide::Broken::Error(d)) => {
                let at = d.primary_span().map(|(f, s)| format!("{}: ", place(&after, f, s)));
                Err(format!(
                    "renaming to `{new}` would break the program: {}{}",
                    at.unwrap_or_default(),
                    d.message
                ))
            }
            Some(ide::Broken::Meaning(f, s)) => Err(format!(
                "renaming to `{new}` would change what {} means: another `{new}` is in scope there",
                place(analysis, f, s)
            )),
        }
    }

    fn symbols(&mut self, p: DocumentSymbolParams) -> Option<DocumentSymbolResponse> {
        let (path, text) = self.text_of(&p.text_document.uri)?;
        let parsed = ide::parse(&path, &text);
        let source = parsed.map.get(parsed.file);
        let decls = ide::decls(source.text(), &parsed.ast);
        Some(DocumentSymbolResponse::Nested(
            decls.iter().map(|d| document_symbol(source, d)).collect(),
        ))
    }

    #[allow(deprecated)] // `SymbolInformation::deprecated` must be spelled out to build one.
    fn workspace_symbols(&mut self, p: WorkspaceSymbolParams) -> Option<WorkspaceSymbolResponse> {
        self.flush();
        let mut out = Vec::new();
        for project in self.projects.values() {
            let Some(analysis) = &project.current else { continue };
            for m in ide::workspace_symbols(analysis, &p.query) {
                let source = analysis.map.get(m.file);
                let Some(uri) = self.uri_for(source.path()) else { continue };
                out.push(SymbolInformation {
                    name: m.name,
                    kind: symbol_kind(m.kind),
                    tags: None,
                    deprecated: None,
                    location: Location::new(uri, convert::range(source, m.span)),
                    container_name: m.container,
                });
            }
        }
        Some(WorkspaceSymbolResponse::Flat(out))
    }

    fn format(&mut self, p: DocumentFormattingParams) -> Option<Vec<TextEdit>> {
        let (path, text) = self.text_of(&p.text_document.uri)?;
        let parsed = ide::parse(&path, &text);
        let formatted = ide::format(&parsed)?;
        if formatted == text {
            return Some(Vec::new());
        }
        let source = parsed.map.get(parsed.file);
        let end = convert::position(source, source.len() as u32);
        Some(vec![TextEdit::new(Range::new(Position::new(0, 0), end), formatted)])
    }

    fn complete(&mut self, p: CompletionParams) -> Option<CompletionResponse> {
        let at = p.text_document_position;
        let (path, text) = self.text_of(&at.text_document.uri)?;
        let key = path_key(&path);
        let mut map = SourceMap::new();
        let id = map.add(path.clone(), text.clone());
        let offset = convert::offset(map.get(id), at.position) as usize;

        // `///` above a function: its doc comment, and nothing else. A `/` anywhere else
        // asks for nothing, since a division is no place for names (D-0171).
        if let Some(stub) = ide::doc_stub(&text, offset) {
            let source = map.get(id);
            return Some(CompletionResponse::Array(vec![doc_stub_item(
                source,
                stub,
                self.snippets,
            )]));
        }
        if p.context.as_ref().and_then(|c| c.trigger_character.as_deref()) == Some("/") {
            return None;
        }

        // After a `.`, checked now rather than at the next pause: the receiver of the `.`
        // just typed exists only in this text. Anywhere else the latest analysis answers,
        // however many keystrokes old, and the pause re-checks the project as it always does.
        // Analysing first made every keystroke of a name cost a whole project's analysis,
        // which the editor asks for completions on.
        let current = if ide::completion_needs_current(&text, offset) {
            self.analysis_for(&at.text_document.uri)
        } else {
            self.latest_analysis(&at.text_document.uri)
        };
        let clean = self.project_of(&key).and_then(|p| p.clean.clone());
        let current = current.as_ref().map(|(a, f)| (a.as_ref(), *f));
        let fallback = clean.as_ref().and_then(|a| Some((a.as_ref(), file_in(a, &key)?)));
        let set = ide::completion(current, fallback, &text, offset);
        Some(CompletionResponse::List(lsp_types::CompletionList {
            is_incomplete: set.incomplete,
            items: set.items.into_iter().map(completion_item).collect(),
        }))
    }

    /// `dazzle/manifestLinks`: the links in a `dazzle.toml` — each recipe's header, and what
    /// each dependency names (spec §17.4). Answered from the analysis of the project the
    /// manifest roots, which is what knows where an include search finds a header.
    fn manifest_links(&mut self, p: ManifestLinksParams) -> Vec<ManifestLink> {
        let Ok(path) = p.uri.to_file_path() else { return Vec::new() };
        let key = path_key(&path);
        if self.projects.get(&key).is_none_or(|p| p.dirty || p.current.is_none()) {
            self.mark_project(&path);
            self.analyse(&key);
        }
        let Some(analysis) = self.projects.get(&key).and_then(|p| p.current.clone()) else {
            return Vec::new();
        };
        ide::manifest_links(&analysis, &path)
            .into_iter()
            .filter_map(|(file, span, target, tooltip)| {
                let source = analysis.map.get(file);
                Some(ManifestLink {
                    range: convert::range(source, span),
                    target: Url::from_file_path(target).ok()?,
                    tooltip,
                })
            })
            .collect()
    }

    fn signature_help(&mut self, p: SignatureHelpParams) -> Option<SignatureHelp> {
        let at = p.text_document_position_params;
        let (analysis, file) = self.analysis_for(&at.text_document.uri)?;
        let source = analysis.map.get(file);
        let sig = ide::signature_help(&analysis, file, convert::offset(source, at.position))?;
        // Parameter offsets are in UTF-16 units, like every other protocol position.
        let units = |b: usize| sig.label[..b].encode_utf16().count() as u32;
        let parameters: Vec<ParameterInformation> = sig
            .params
            .iter()
            .zip(&sig.param_docs)
            .map(|(&(s, e), doc)| ParameterInformation {
                label: ParameterLabel::LabelOffsets([units(s), units(e)]),
                // The parameter's `@param`, shown while its argument is typed (D-0171).
                documentation: (!doc.is_empty()).then(|| {
                    Documentation::MarkupContent(MarkupContent {
                        kind: MarkupKind::Markdown,
                        value: doc.clone(),
                    })
                }),
            })
            .collect();
        let active = (!parameters.is_empty()).then(|| sig.active.min(parameters.len() - 1) as u32);
        let documentation = (!sig.docs.is_empty()).then(|| {
            Documentation::MarkupContent(MarkupContent {
                kind: MarkupKind::Markdown,
                value: sig.docs.clone(),
            })
        });
        Some(SignatureHelp {
            signatures: vec![SignatureInformation {
                label: sig.label.clone(),
                documentation,
                parameters: Some(parameters),
                active_parameter: active,
            }],
            active_signature: Some(0),
            active_parameter: active,
        })
    }

    /// Quick fixes for whatever the cursor is on (spec §17.4).
    ///
    /// Every fix is a `quickfix` carrying a plain [`WorkspaceEdit`]: the compiler computed
    /// the replacement, so there is nothing to resolve lazily and no command to run.
    fn code_actions(&mut self, p: CodeActionParams) -> Option<CodeActionResponse> {
        let (analysis, file) = self.analysis_for(&p.text_document.uri)?;
        let source = analysis.map.get(file);
        let (start, end) =
            (convert::offset(source, p.range.start), convert::offset(source, p.range.end));
        let range = Span::new(start.min(end) as usize, start.max(end) as usize);

        let mut out: CodeActionResponse = Vec::new();
        for fix in ide::code_actions(&analysis, file, range) {
            let mut changes: HashMap<Url, Vec<TextEdit>> = HashMap::new();
            // An edit may land in another file than the one asked about, so each is
            // resolved through its own `FileId` rather than assumed to be this buffer.
            let mut ok = true;
            for e in &fix.edits {
                let Some(target) = analysis.map.try_get(e.file) else {
                    ok = false;
                    break;
                };
                let Ok(uri) = Url::from_file_path(target.path()) else {
                    ok = false;
                    break;
                };
                changes.entry(uri).or_default().push(TextEdit {
                    range: convert::range(target, e.span),
                    new_text: e.text.clone(),
                });
            }
            if !ok {
                continue;
            }
            out.push(CodeActionOrCommand::CodeAction(CodeAction {
                title: fix.title,
                kind: Some(CodeActionKind::QUICKFIX),
                edit: Some(WorkspaceEdit { changes: Some(changes), ..Default::default() }),
                ..Default::default()
            }));
        }
        Some(out)
    }

    fn inlay_hints(&mut self, p: InlayHintParams) -> Option<Vec<InlayHint>> {
        let (analysis, file) = self.analysis_for(&p.text_document.uri)?;
        let source = analysis.map.get(file);
        let (start, end) =
            (convert::offset(source, p.range.start), convert::offset(source, p.range.end));
        let range = Span::new(start.min(end) as usize, start.max(end) as usize);
        let fresh = match &self.body_kills {
            Some((walked, _)) => !Weak::ptr_eq(walked, &Rc::downgrade(&analysis)),
            None => true,
        };
        if fresh {
            self.body_kills = Some((Rc::downgrade(&analysis), Default::default()));
        }
        let cache = &mut self.body_kills.as_mut()?.1;
        Some(
            ide::inlay_hints_shown(&analysis, file, range, cache, self.shown)
                .into_iter()
                .map(|h| {
                    let position = convert::position(source, h.offset);
                    // `kills self  body kills …`, apart from the clause it follows.
                    let after_call =
                        matches!(h.kind, ide::HintKind::BodyKills | ide::HintKind::Drop);
                    let tip = h.tip.map(InlayHintTooltip::String);
                    let (kind, before, tooltip, text_edits) = match h.kind {
                        // `id: 1`, not `id:1`: the hint sits before the value it names.
                        ide::HintKind::Field => (Some(InlayHintKind::PARAMETER), true, None, None),
                        ide::HintKind::Type => (Some(InlayHintKind::TYPE), false, None, None),
                        // Before the body's `{`, and accepting it writes it, as the quick
                        // fix would.
                        ide::HintKind::Clause => (
                            None,
                            true,
                            Some(InlayHintTooltip::String(
                                "the clause this body needs (DZ0415)".to_owned(),
                            )),
                            Some(vec![TextEdit {
                                range: Range { start: position, end: position },
                                new_text: format!("{} ", h.label),
                            }]),
                        ),
                        // After the clause, and nothing to accept: narrowing one clause
                        // is only valid with those of the functions it calls, which is the
                        // fix `DZ0413` offers where a caller needs it.
                        ide::HintKind::BodyKills => (None, false, tip, None),
                        // After the `}`, apart from it.
                        ide::HintKind::Drop => (None, false, tip, None),
                    };
                    InlayHint {
                        position,
                        label: InlayHintLabel::String(h.label),
                        kind,
                        text_edits,
                        tooltip,
                        padding_left: after_call.then_some(true),
                        padding_right: before.then_some(true),
                        data: None,
                    }
                })
                .collect(),
        )
    }

    fn semantic_tokens(&mut self, p: SemanticTokensParams) -> Option<SemanticTokensResult> {
        let (analysis, file) = self.analysis_for(&p.text_document.uri)?;
        let source = analysis.map.get(file);
        // Each token is placed relative to the one before it, in UTF-16 units.
        let mut data = Vec::new();
        let (mut line, mut col) = (0, 0);
        for t in ide::semantic_tokens(&analysis, file) {
            let start = convert::position(source, t.span.start);
            let end = convert::position(source, t.span.end);
            if start.line != end.line {
                continue;
            }
            let delta_line = start.line - line;
            let delta_start = if delta_line == 0 { start.character - col } else { start.character };
            data.push(SemanticToken {
                delta_line,
                delta_start,
                length: end.character - start.character,
                // The legend is `TokenClass::ALL`, in declaration order.
                token_type: t.class as u32,
                token_modifiers_bitset: u32::from(t.declaration) | (u32::from(t.readonly) << 1),
            });
            (line, col) = (start.line, start.character);
        }
        Some(SemanticTokensResult::Tokens(SemanticTokens { result_id: None, data }))
    }
}

// --- conversions ---------------------------------------------------------------------------

fn token_type(c: ide::TokenClass) -> SemanticTokenType {
    use ide::TokenClass as C;
    match c {
        C::Type => SemanticTokenType::TYPE,
        C::Struct => SemanticTokenType::STRUCT,
        C::Enum => SemanticTokenType::ENUM,
        C::Interface => SemanticTokenType::INTERFACE,
        C::TypeParameter => SemanticTokenType::TYPE_PARAMETER,
        C::Parameter => SemanticTokenType::PARAMETER,
        C::Variable => SemanticTokenType::VARIABLE,
        C::Property => SemanticTokenType::PROPERTY,
        C::EnumMember => SemanticTokenType::ENUM_MEMBER,
        C::Function => SemanticTokenType::FUNCTION,
        C::Method => SemanticTokenType::METHOD,
        C::Macro => SemanticTokenType::MACRO,
        C::Namespace => SemanticTokenType::NAMESPACE,
    }
}

fn key_of(uri: &Url) -> Option<String> {
    uri.to_file_path().ok().map(|p| path_key(&p))
}

/// A project as an editor's message names it.
fn project_name(a: &Analysis) -> String {
    let name = a.ws.as_ref().map(|ws| ws.module(ws.root).name.clone());
    name.map_or_else(|| "a project".to_owned(), |n| format!("`{n}`"))
}

/// The nearest `dazzle.toml` in or above the file's directory.
fn find_manifest(path: &Path) -> Option<PathBuf> {
    path.ancestors().skip(1).map(|dir| dir.join("dazzle.toml")).find(|m| m.is_file())
}

fn file_in(analysis: &Analysis, key: &str) -> Option<FileId> {
    if let Some(pseudo) = embedded_for_key(key) {
        return ide::embedded_file(analysis, pseudo);
    }
    analysis.map.iter().find(|f| path_key(f.path()) == key).map(|f| f.id())
}

/// The pseudo-path of the embedded source whose editor copy has path key `key`, if any.
fn embedded_for_key(key: &str) -> Option<&'static str> {
    embedded_copies().iter().find(|(_, copy)| path_key(copy) == key).map(|(pseudo, _)| *pseudo)
}

/// The editor copy of the embedded source at `pseudo` (`<std>/math/vec3.dz`).
fn embedded_copy(pseudo: &str) -> Option<PathBuf> {
    embedded_copies().iter().find(|(p, _)| *p == pseudo).map(|(_, copy)| copy.clone())
}

/// The standard library written out where an editor can open them, so that
/// going to the definition of `String` or `Vec3` lands on something (spec §3.2, §14.4,
/// §17.4).
///
/// They are compiled into `dz`, so they have no files of their own. Each copy is exactly its
/// text — byte offsets and line numbers are the analysis's — under a directory named by a
/// hash of all of them, so two `dz` versions never share one, and marked read-only: editing
/// one would change nothing, and should not look as though it might.
///
/// In the user's own cache: under the shared temporary folder, whose path another user of the
/// machine knows too, a link planted there sent the copy over any file of this user's (T-0862).
fn embedded_copies() -> &'static [(&'static str, PathBuf)] {
    use std::hash::{Hash, Hasher};
    static COPIES: std::sync::OnceLock<Vec<(&'static str, PathBuf)>> = std::sync::OnceLock::new();
    COPIES.get_or_init(|| {
        let sources = dz_project::embedded_sources();
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        sources.hash(&mut hasher);
        let mut out = Vec::new();
        let Some(cache) = dz_project::user_cache_dir() else { return out };
        let dir = cache.join(format!("stdlib-{:016x}", hasher.finish()));
        for (pseudo, text) in sources {
            // `<std>/math/vec3.dz` → `std/math/vec3.dz`.
            let relative = pseudo.replace(['<', '>'], "");
            let path = dir.join(relative);
            if write_read_only(&path, text).is_some() {
                out.push((pseudo, path));
            }
        }
        remove_old_copies(&cache, &dir);
        out
    })
}

/// The copies other versions of `dz` left in `cache` over a month ago.
fn remove_old_copies(cache: &Path, current: &Path) {
    let month = Duration::from_secs(30 * 24 * 60 * 60);
    for entry in std::fs::read_dir(cache).into_iter().flatten().flatten() {
        let copies = entry.file_name().to_string_lossy().starts_with("stdlib-");
        let modified = entry.metadata().and_then(|m| m.modified()).ok();
        let old = modified.and_then(|m| m.elapsed().ok()).is_some_and(|age| age > month);
        if copies && old && entry.path() != current {
            let _ = std::fs::remove_dir_all(entry.path());
        }
    }
}

fn write_read_only(path: &Path, text: &str) -> Option<()> {
    if std::fs::read_to_string(path).ok().as_deref() == Some(text) {
        return Some(());
    }
    std::fs::create_dir_all(path.parent()?).ok()?;
    // Written apart and moved into place, so an editor started beside this one never reads half
    // a file, and whatever is at `path`, a link included, is replaced rather than written to.
    let new = path.with_extension(format!("new{}", std::process::id()));
    std::fs::write(&new, text).ok()?;
    let mut perms = std::fs::metadata(&new).ok()?.permissions();
    perms.set_readonly(true);
    let _ = std::fs::set_permissions(&new, perms);
    if std::fs::rename(&new, path).is_err() {
        // Windows does not replace a read-only file.
        let _ = remove_read_only(path);
        if std::fs::rename(&new, path).is_err() {
            let _ = remove_read_only(&new);
            // Another server put its own there first.
            return (std::fs::read_to_string(path).ok()? == text).then_some(());
        }
    }
    Some(())
}

fn remove_read_only(path: &Path) -> std::io::Result<()> {
    let meta = std::fs::symlink_metadata(path)?;
    if meta.is_file() {
        let mut perms = meta.permissions();
        #[allow(clippy::permissions_set_readonly_false)]
        perms.set_readonly(false);
        std::fs::set_permissions(path, perms)?;
    }
    std::fs::remove_file(path)
}

/// Lex and parse diagnostics for a buffer that no project reads.
fn syntax_diagnostics(doc: &Doc) -> Vec<lsp_types::Diagnostic> {
    let parsed = ide::parse(&doc.path, &doc.text);
    let uri = doc.uri.clone();
    parsed
        .diagnostics
        .iter()
        .filter_map(|d| to_lsp(&parsed.map, d, &|_| Some(uri.clone()), Some(&uri)))
        .map(|(_, d)| d)
        .collect()
}

/// A compiler diagnostic as the protocol's, with the URI it belongs to.
///
/// The primary label becomes the range; every label with something to say becomes related
/// information, which is where an editor shows "value moved here" next to "used here"
/// (spec §6.4). A diagnostic with no span at all lands on the manifest.
fn to_lsp(
    map: &SourceMap,
    d: &dz_diag::Diagnostic,
    uri_for: &dyn Fn(&Path) -> Option<Url>,
    fallback: Option<&Url>,
) -> Option<(Url, lsp_types::Diagnostic)> {
    let (uri, range) = match d.primary_span() {
        Some((file, span)) => {
            let f = map.try_get(file)?;
            (uri_for(f.path())?, convert::range(f, span))
        }
        None => (fallback?.clone(), Range::default()),
    };
    let related: Vec<DiagnosticRelatedInformation> = d
        .labels
        .iter()
        .filter(|l| !l.message.is_empty())
        .filter_map(|l| {
            let f = map.try_get(l.file)?;
            Some(DiagnosticRelatedInformation {
                location: Location::new(uri_for(f.path())?, convert::range(f, l.span)),
                message: l.message.clone(),
            })
        })
        .collect();
    let mut message = d.message.clone();
    for note in &d.notes {
        message.push('\n');
        message.push_str(note);
    }
    let severity = match d.severity {
        dz_diag::Severity::Error => DiagnosticSeverity::ERROR,
        dz_diag::Severity::Warning => DiagnosticSeverity::WARNING,
        dz_diag::Severity::Note => DiagnosticSeverity::INFORMATION,
        dz_diag::Severity::Help => DiagnosticSeverity::HINT,
    };
    Some((
        uri,
        lsp_types::Diagnostic {
            range,
            severity: Some(severity),
            code: d.code.map(|c| NumberOrString::String(c.to_owned())),
            source: Some("dazzle".to_owned()),
            message,
            related_information: if related.is_empty() { None } else { Some(related) },
            // An editor draws "unnecessary" code faded, which is how an unused binding
            // should look: present, but doing nothing.
            tags: (d.code == Some(dz_diag::codes::UNUSED_VARIABLE))
                .then(|| vec![lsp_types::DiagnosticTag::UNNECESSARY]),
            ..Default::default()
        },
    ))
}

fn symbol_kind(kind: ide::DeclKind) -> lsp_types::SymbolKind {
    use ide::DeclKind as K;
    use lsp_types::SymbolKind as S;
    match kind {
        K::Function => S::FUNCTION,
        K::Method => S::METHOD,
        K::Ctor => S::CONSTRUCTOR,
        K::Struct => S::STRUCT,
        K::Union | K::Enum => S::ENUM,
        K::Trait => S::INTERFACE,
        K::Impl => S::OBJECT,
        K::Const => S::CONSTANT,
        K::Macro => S::FUNCTION,
        K::Field => S::FIELD,
        K::Variant => S::ENUM_MEMBER,
        K::TypeAlias => S::TYPE_PARAMETER,
    }
}

#[allow(deprecated)] // `DocumentSymbol::deprecated` must be spelled out to build one.
fn document_symbol(file: &SourceFile, d: &ide::Decl) -> DocumentSymbol {
    let range = convert::range(file, d.span);
    let inside = d.span.start <= d.name_span.start && d.name_span.end <= d.span.end;
    DocumentSymbol {
        // The protocol rejects an empty name, which a half-typed declaration can have.
        name: if d.name.is_empty() { "_".to_owned() } else { d.name.clone() },
        detail: None,
        kind: symbol_kind(d.kind),
        tags: None,
        deprecated: None,
        range,
        selection_range: if inside { convert::range(file, d.name_span) } else { range },
        children: if d.children.is_empty() {
            None
        } else {
            Some(d.children.iter().map(|c| document_symbol(file, c)).collect())
        },
    }
}

/// The `///` stub as a completion: it replaces the `///` typed, and is the only item, so
/// Enter takes it.
fn doc_stub_item(
    source: &dz_span::SourceFile,
    stub: ide::DocStub,
    snippets: bool,
) -> CompletionItem {
    let range = convert::range(source, Span::new(stub.start, stub.end));
    let (new_text, format) = if snippets {
        (stub.snippet, lsp_types::InsertTextFormat::SNIPPET)
    } else {
        (ide::snippet_as_text(&stub.snippet), lsp_types::InsertTextFormat::PLAIN_TEXT)
    };
    CompletionItem {
        label: "/// @param …".to_owned(),
        kind: Some(CompletionItemKind::SNIPPET),
        detail: Some("a doc comment with a line for each parameter".to_owned()),
        filter_text: Some("///".to_owned()),
        preselect: Some(true),
        insert_text_format: Some(format),
        text_edit: Some(lsp_types::CompletionTextEdit::Edit(TextEdit::new(range, new_text))),
        ..Default::default()
    }
}

fn completion_item(c: ide::Completion) -> CompletionItem {
    use ide::CompletionKind as K;
    CompletionItem {
        kind: Some(match c.kind {
            K::Keyword => CompletionItemKind::KEYWORD,
            K::Type => CompletionItemKind::TYPE_PARAMETER,
            K::Struct => CompletionItemKind::STRUCT,
            K::Enum => CompletionItemKind::ENUM,
            K::Trait => CompletionItemKind::INTERFACE,
            K::Function => CompletionItemKind::FUNCTION,
            K::Method => CompletionItemKind::METHOD,
            K::Field => CompletionItemKind::FIELD,
            K::Variant => CompletionItemKind::ENUM_MEMBER,
            K::Constant => CompletionItemKind::CONSTANT,
            K::Variable => CompletionItemKind::VARIABLE,
            K::Module => CompletionItemKind::MODULE,
            K::Macro => CompletionItemKind::SNIPPET,
        }),
        detail: c.detail,
        // A name reached through a dependency key says which, and sorts after the names in
        // scope bare, which are what a bare name most likely means.
        label_details: c.source.as_ref().map(|s| lsp_types::CompletionItemLabelDetails {
            detail: None,
            description: Some(format!("{s}::")),
        }),
        sort_text: c.source.as_ref().map(|s| format!("~{}~{s}", c.label)),
        filter_text: c.insert.as_ref().map(|_| c.label.clone()),
        insert_text: c.insert,
        label: c.label,
        ..Default::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    /// The drop hints are on unless the editor's `initializationOptions` turn them off.
    #[test]
    fn the_editor_turns_drop_hints_off_at_start_up() {
        assert!(hints_shown(&serde_json::json!({})).drops);
        let off =
            serde_json::json!({ "initializationOptions": { "inlayHints": { "drops": false } } });
        assert!(!hints_shown(&off).drops);
        let on =
            serde_json::json!({ "initializationOptions": { "inlayHints": { "drops": true } } });
        assert!(hints_shown(&on).drops);
    }

    #[test]
    fn the_editor_says_whether_it_takes_snippets() {
        assert!(!takes_snippets(&serde_json::json!({})));
        let vscode = serde_json::json!({ "capabilities": { "textDocument": { "completion": {
            "completionItem": { "snippetSupport": true } } } } });
        assert!(takes_snippets(&vscode));
    }

    /// `///` typed above a function answers with its doc comment alone, replacing the
    /// slashes; a `/` in a division, which the editor also asks about now that `/` triggers
    /// completion, answers with nothing (D-0171).
    #[test]
    fn a_slash_asks_for_the_doc_stub_and_nothing_else() {
        let dir = std::env::temp_dir().join(format!("dz_lsp_stub_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("src")).unwrap();
        let toml = "[module]\nname = \"app\"\nsources = [\"src/**/*.dz\"]\n\n[dependencies]\nstd = { open = true }\n";
        std::fs::write(dir.join("dazzle.toml"), toml).unwrap();
        let main = dir.join("src").join("main.dz");
        let text = "///\nfn half(n: i32) -> i32 {\n    return n /\n}\n";
        std::fs::write(&main, text).unwrap();
        let uri = Url::from_file_path(&main).unwrap();

        let client = Client::start();
        client.notify(
            notif::DidOpenTextDocument::METHOD,
            serde_json::json!({ "textDocument": {
                "uri": uri, "languageId": "dazzle", "version": 1, "text": text } }),
        );
        let complete = |id: i32, line: u32, character: u32| -> Value {
            let params = serde_json::json!({
                "textDocument": { "uri": uri },
                "position": { "line": line, "character": character },
                "context": { "triggerKind": 2, "triggerCharacter": "/" },
            });
            let r = Request::new(id.into(), "textDocument/completion".to_owned(), params);
            client.conn.sender.send(Message::Request(r)).unwrap();
            loop {
                match client.conn.receiver.recv_timeout(Duration::from_secs(30)).unwrap() {
                    Message::Response(r) if r.id == id.into() => {
                        return r.result.unwrap_or(Value::Null);
                    }
                    _ => {}
                }
            }
        };

        let stub = complete(1, 0, 3);
        let edit = &stub[0]["textEdit"];
        // This client said nothing of snippets, so it gets the comment as plain text.
        assert_eq!(edit["newText"], "///\n/// @param n\n/// @return", "{stub}");
        assert_eq!(edit["range"]["start"], serde_json::json!({ "line": 0, "character": 0 }));
        assert_eq!(edit["range"]["end"], serde_json::json!({ "line": 0, "character": 3 }));

        assert_eq!(complete(2, 2, 14), Value::Null, "a division offers nothing");
        drop(client);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A project is let go of once its last buffer is closed, and so are its diagnostics.
    #[test]
    fn closing_the_last_buffer_releases_the_project() {
        let dir = std::env::temp_dir().join(format!("dz_lsp_close_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("src")).unwrap();
        let toml = "[module]\nname = \"app\"\nsources = [\"src/**/*.dz\"]\n";
        std::fs::write(dir.join("dazzle.toml"), toml).unwrap();
        let main = dir.join("src").join("main.dz");
        std::fs::write(&main, "on start() { let x: i32 = true }\n").unwrap();
        let uri = Url::from_file_path(&main).unwrap();
        let (conn, _client) = Connection::memory();
        let mut server = Server::new(conn);
        server.open(uri.clone(), std::fs::read_to_string(&main).unwrap());
        server.flush();
        assert_eq!(server.projects.len(), 1);
        assert!(server.projects.values().all(|p| p.published.contains_key(&uri)));
        server.close(&uri);
        server.flush();
        assert!(server.projects.is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Two applications and the library they share, each a project of its own, and one that
    /// has nothing to do with them.
    fn family(tag: &str) -> (PathBuf, impl Fn(&str) -> (Url, String)) {
        let dir = std::env::temp_dir().join(format!("dz_lsp_{tag}_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let put = |project: &str, deps: &str, file: &str, text: &str| {
            let at = dir.join(project);
            std::fs::create_dir_all(at.join("src")).unwrap();
            let toml = format!(
                "[module]\nname = \"{project}\"\nsources = [\"src/**/*.dz\"]\n\n\
                 [dependencies]\nstd = {{ open = true }}\n{deps}"
            );
            std::fs::write(at.join("dazzle.toml"), toml).unwrap();
            std::fs::write(at.join("src").join(file), text).unwrap();
        };
        let items = "items = { path = \"../items\", open = true }\n";
        put("items", "", "items.dz", ITEMS);
        for app in ["shop", "stall"] {
            put(app, items, "main.dz", "on start() {\n    println!(\"{}\", cheap().price)\n}\n");
        }
        put("other", "", "main.dz", "on start() {}\n");
        let at = dir.clone();
        let of = move |file: &str| {
            let path = at.join(file);
            (Url::from_file_path(&path).unwrap(), std::fs::read_to_string(&path).unwrap())
        };
        (dir, of)
    }

    const ITEMS: &str = "pub struct Item {\n    pub price: i32\n}\n\n\
        pub fn cheap() -> Item {\n    return Item{ price: 1 }\n}\n";

    /// The place of `word` in `text`, for a request.
    fn asked(uri: &Url, text: &str, word: &str) -> TextDocumentPositionParams {
        let at = text.find(word).unwrap();
        let line = text[..at].matches('\n').count() as u32;
        let column = at - text[..at].rfind('\n').map_or(0, |i| i + 1);
        TextDocumentPositionParams {
            text_document: lsp_types::TextDocumentIdentifier { uri: uri.clone() },
            position: Position::new(line, column as u32),
        }
    }

    fn codes_in(server: &Server, project: &Path, uri: &Url) -> Vec<String> {
        let project = &server.projects[&path_key(&project.join("dazzle.toml"))];
        let said = project.published.get(uri).into_iter().flatten();
        said.filter_map(|d| match d.code.as_ref()? {
            NumberOrString::String(s) => Some(s.clone()),
            NumberOrString::Number(n) => Some(n.to_string()),
        })
        .collect()
    }

    /// An application's errors follow from its library's text: an edit of the library shows
    /// them, and putting it right takes them away (T-1168).
    #[test]
    fn an_edit_of_a_library_checks_the_applications_open_beside_it() {
        let (dir, of) = family("dependents");
        let (conn, client) = Connection::memory();
        let mut server = Server::new(conn);
        let ((app, app_text), (lib, lib_text)) = (of("shop/src/main.dz"), of("items/src/items.dz"));
        server.open(app.clone(), app_text);
        server.open(lib.clone(), lib_text.clone());
        server.flush();
        let last_told = |uri: &Url| {
            let mut last = None;
            while let Ok(Message::Notification(n)) = client.receiver.try_recv() {
                if let Ok(p) = serde_json::from_value::<PublishDiagnosticsParams>(n.params) {
                    last = if p.uri == *uri { Some(p.diagnostics.len()) } else { last };
                }
            }
            last
        };
        assert_eq!(codes_in(&server, &dir.join("shop"), &app), [""; 0]);
        last_told(&app);
        server.change(&lib, lib_text.replace("price", "cost"));
        server.flush();
        assert_eq!(codes_in(&server, &dir.join("shop"), &app), ["DZ0505"]);
        assert_eq!(last_told(&app), Some(1));
        server.change(&lib, lib_text);
        server.flush();
        assert_eq!(codes_in(&server, &dir.join("shop"), &app), [""; 0]);
        assert_eq!(last_told(&app), Some(0));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A rename and "references" in a library's file reach every application that is open, one
    /// opened as a folder too, and one from an application reaches the others (T-1168).
    #[test]
    fn a_name_of_a_library_is_followed_into_every_open_application() {
        let (dir, of) = family("renamed");
        let (conn, _client) = Connection::memory();
        let folders = ["shop", "other"].map(|p| dir.join(p).join("dazzle.toml"));
        let mut server = Server { folders: folders.to_vec(), ..Server::new(conn) };
        let (lib, lib_text) = of("items/src/items.dz");
        let (stall, stall_text) = of("stall/src/main.dz");
        let shop = of("shop/src/main.dz").0;
        server.open(lib.clone(), lib_text.clone());
        server.open(stall.clone(), stall_text.clone());
        server.flush();
        // The folder that has nothing to do with them is let go of.
        assert_eq!(server.projects.len(), 3);

        let mut places = |uri: &Url, text: &str, word: &str| {
            let at = asked(uri, text, word);
            let params = ReferenceParams {
                text_document_position: at.clone(),
                work_done_progress_params: Default::default(),
                partial_result_params: Default::default(),
                context: lsp_types::ReferenceContext { include_declaration: true },
            };
            let found = server.references(params).unwrap();
            let edits = RenameParams {
                text_document_position: at,
                new_name: "renamed".to_owned(),
                work_done_progress_params: Default::default(),
            };
            let changes = server.rename(edits).unwrap().unwrap().changes.unwrap();
            let count = |uri: &Url| {
                let (found, edits) =
                    (found.iter().filter(|l| l.uri == *uri).count(), changes.get(uri));
                assert_eq!(found, edits.map_or(0, Vec::len), "{word} in {uri}");
                found
            };
            [count(&lib), count(&shop), count(&stall)]
        };
        assert_eq!(places(&lib, &lib_text, "price"), [2, 1, 1]);
        assert_eq!(places(&lib, &lib_text, "cheap"), [1, 1, 1]);
        assert_eq!(places(&stall, &stall_text, "price"), [2, 1, 1]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The server on one end of an in-memory connection, as an editor would see it.
    struct Client {
        conn: Connection,
        server: Option<std::thread::JoinHandle<()>>,
    }

    impl Client {
        fn start() -> Client {
            let (server, client) = Connection::memory();
            let handle = std::thread::spawn(move || {
                Server::new(server).main_loop().unwrap();
            });
            Client { conn: client, server: Some(handle) }
        }

        fn notify(&self, method: &str, params: Value) {
            let n = Notification::new(method.to_owned(), params);
            self.conn.sender.send(Message::Notification(n)).unwrap();
        }

        /// The next diagnostics published, or `None` if none come within `wait`.
        fn diagnostics(&self, wait: Duration) -> Option<PublishDiagnosticsParams> {
            loop {
                match self.conn.receiver.recv_timeout(wait).ok()? {
                    Message::Notification(n) if n.method == notif::PublishDiagnostics::METHOD => {
                        return serde_json::from_value(n.params).ok();
                    }
                    _ => {}
                }
            }
        }
    }

    impl Drop for Client {
        fn drop(&mut self) {
            let shutdown = Request::new(0.into(), "shutdown".to_owned(), Value::Null);
            let _ = self.conn.sender.send(Message::Request(shutdown));
            while let Ok(m) = self.conn.receiver.recv_timeout(Duration::from_secs(30)) {
                if matches!(m, Message::Response(_)) {
                    break;
                }
            }
            self.notify("exit", Value::Null);
            if let Some(h) = self.server.take() {
                let _ = h.join();
            }
        }
    }

    /// What is taken back before it is worked on is answered as cancelled and nothing else
    /// waits for it; what is not waiting any more is answered as usual (T-0860).
    #[test]
    fn a_cancelled_request_is_not_worked_on() {
        let (to, from) = mpsc::channel();
        let mut inbox = Inbox { from, waiting: VecDeque::new(), cancelled: Vec::new() };
        let ask = |id: i32| Message::Request(Request::new(id.into(), "m".to_owned(), Value::Null));
        let cancel = |id: i32| {
            let params = serde_json::json!({ "id": id });
            Message::Notification(Notification::new(notif::Cancel::METHOD.to_owned(), params))
        };
        for m in [ask(1), ask(2), cancel(1), cancel(9), ask(3), cancel(3)] {
            to.send(m).unwrap();
        }
        let next = inbox.next(Some(Duration::ZERO)).unwrap();
        assert!(matches!(next, Message::Request(r) if r.id == 2.into()));
        assert_eq!(inbox.cancelled, [1.into(), 3.into()]);
        to.send(cancel(2)).unwrap();
        let none = inbox.next(Some(Duration::ZERO));
        assert_eq!(none.unwrap_err(), RecvTimeoutError::Timeout);
        assert_eq!(inbox.cancelled.len(), 2);
    }

    /// A copy of `std`'s source replaces what is at its path, and never writes through it
    /// (T-0862).
    #[test]
    fn a_copy_of_std_replaces_what_is_there() {
        let dir = std::env::temp_dir().join(format!("dz_lsp_copy_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (copy, other) = (dir.join("std").join("a.dz"), dir.join("other"));
        write_read_only(&copy, "one").unwrap();
        write_read_only(&copy, "two").unwrap();
        assert_eq!(std::fs::read_to_string(&copy).unwrap(), "two");
        assert!(std::fs::metadata(&copy).unwrap().permissions().readonly());
        assert_eq!(std::fs::read_dir(dir.join("std")).unwrap().count(), 1);
        remove_read_only(&copy).unwrap();
        std::fs::write(&other, "mine").unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink(&other, &copy).unwrap();
        write_read_only(&copy, "three").unwrap();
        assert_eq!(std::fs::read_to_string(&copy).unwrap(), "three");
        assert_eq!(std::fs::read_to_string(&other).unwrap(), "mine");
        remove_read_only(&copy).unwrap();
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The server tries a rename before it answers with the edits (spec §17.4, T-0829): on the
    /// buffers as they are, saved or not.
    #[test]
    fn a_rename_that_breaks_the_program_is_refused() {
        let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/run/hello");
        let dir = std::env::temp_dir().join(format!("dz_lsp_rename_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("src")).unwrap();
        std::fs::copy(fixture.join("dazzle.toml"), dir.join("dazzle.toml")).unwrap();
        let main = dir.join("src").join("main.dz");
        std::fs::write(&main, "on start() {}\n").unwrap();
        let uri = Url::from_file_path(&main).unwrap();
        let text = "fn keep(xs: &mut List<i32>) kills xs@items {\n    let ys = 1\n    println!(\"{} {}\", xs.len(), ys)\n}\n\non start() {\n    let mut xs = List<i32>()\n    keep(&mut xs)\n}\n";
        let client = Client::start();
        client.notify(
            notif::DidOpenTextDocument::METHOD,
            serde_json::json!({
                "textDocument": { "uri": uri, "languageId": "dazzle", "version": 1, "text": text },
            }),
        );
        let ask = |id: i32, new: &str| -> Response {
            let params = serde_json::json!({
                "textDocument": { "uri": uri },
                "position": { "line": 0, "character": 8 },
                "newName": new,
            });
            let asked = Request::new(id.into(), "textDocument/rename".to_owned(), params);
            client.conn.sender.send(Message::Request(asked)).unwrap();
            loop {
                match client.conn.receiver.recv_timeout(Duration::from_secs(30)).unwrap() {
                    Message::Response(r) => return r,
                    _ => continue,
                }
            }
        };
        let taken = ask(1, "ys").error.expect("`ys` is taken").message;
        assert!(taken.contains("would break the program: main.dz:3"), "{taken}");
        let made = ask(2, "list").result.expect("a free name");
        let edits = made["changes"].as_object().unwrap().values().next().unwrap();
        assert_eq!(edits.as_array().unwrap().len(), 3, "{made}");
        drop(client);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Diagnostics go only to a file that has some, or has just lost them: not an empty list
    /// to every file of the project, `std`'s editor copies among them, on every keystroke
    /// (T-0289).
    #[test]
    fn only_changed_diagnostics_are_published() {
        let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/run/hello");
        let dir = std::env::temp_dir().join(format!("dz_lsp_publish_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("src")).unwrap();
        std::fs::copy(fixture.join("dazzle.toml"), dir.join("dazzle.toml")).unwrap();
        let main = dir.join("src").join("main.dz");
        let clean = std::fs::read_to_string(fixture.join("src").join("main.dz")).unwrap();
        std::fs::write(&main, &clean).unwrap();
        let uri = Url::from_file_path(&main).unwrap();
        let wait = Duration::from_secs(20);
        let quiet = Duration::from_millis(1500);

        let client = Client::start();
        let change = |version: i32, text: &str| {
            client.notify(
                notif::DidChangeTextDocument::METHOD,
                serde_json::json!({
                    "textDocument": { "uri": uri, "version": version },
                    "contentChanges": [{ "text": text }],
                }),
            );
        };
        client.notify(
            notif::DidOpenTextDocument::METHOD,
            serde_json::json!({
                "textDocument": { "uri": uri, "languageId": "dazzle", "version": 1, "text": clean },
            }),
        );
        // A clean project says nothing.
        assert!(client.diagnostics(quiet).is_none(), "a clean file was sent diagnostics");

        let broken = format!("{clean}\nfn broken() -> i32 {{\n    return \"x\"\n}}\n");
        change(2, &broken);
        let got = client.diagnostics(wait).expect("the error is published");
        assert_eq!(got.uri, uri);
        assert!(!got.diagnostics.is_empty());
        assert!(client.diagnostics(quiet).is_none(), "only the broken file is told");

        change(3, &clean);
        let got = client.diagnostics(wait).expect("the error is cleared");
        assert_eq!((got.uri, got.diagnostics.len()), (uri.clone(), 0));
        assert!(client.diagnostics(quiet).is_none(), "only the fixed file is told");

        // Still clean: nothing to say.
        change(4, &format!("{clean}\n"));
        assert!(client.diagnostics(quiet).is_none(), "an unchanged clean file was told again");
        drop(client);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// That a library was written for an older Dazzle is shown where its first error is, and not
    /// of the project's own module, which is being typed into (D-0196, T-0937).
    #[test]
    fn an_older_library_is_noted_where_its_error_is() {
        let dir = std::env::temp_dir().join(format!("dz_lsp_older_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let project = |name: &str, deps: &str, text: &str| {
            std::fs::create_dir_all(dir.join(name).join("src")).unwrap();
            let toml = format!(
                "[module]\nname = \"{name}\"\ndazzle = \"0.1\"\nsources = [\"src/**/*.dz\"]\n{deps}"
            );
            std::fs::write(dir.join(name).join("dazzle.toml"), toml).unwrap();
            let main = dir.join(name).join("src").join("main.dz");
            std::fs::write(&main, text).unwrap();
            Url::from_file_path(&main).unwrap()
        };
        let text = "on start() {\n    let _x: i32 = true\n    lib::f()\n}\n";
        let main = project("app", "[dependencies]\nlib = { path = \"../lib\" }\n", text);
        let lib = project("lib", "", "pub fn f() {\n    let _x: i32 = true\n}\n");
        let client = Client::start();
        client.notify(
            notif::DidOpenTextDocument::METHOD,
            serde_json::json!({
                "textDocument": { "uri": main, "languageId": "dazzle", "version": 1, "text": text },
            }),
        );
        let mut said = HashMap::new();
        for _ in 0..2 {
            let got = client.diagnostics(Duration::from_secs(20)).expect("both have errors");
            said.insert(got.uri, got.diagnostics);
        }
        assert_eq!(said[&main].len(), 1, "{:?}", said[&main]);
        let [note, error] = &said[&lib][..] else { panic!("{:?}", said[&lib]) };
        assert_eq!(note.severity, Some(DiagnosticSeverity::INFORMATION));
        assert!(note.message.starts_with("`lib` was written for Dazzle 0.1"), "{}", note.message);
        assert_eq!((error.severity, note.range), (Some(DiagnosticSeverity::ERROR), error.range));
        let line = &note.related_information.as_ref().unwrap()[0].location;
        assert!(line.uri.path().ends_with("lib/dazzle.toml"), "{line:?}");
        drop(client);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
