//! The daemon's state machine: one [`State`], the [`Event`]s that move it and
//! the [`Effect`]s the host runs. [`reduce`] is pure, so every transition is
//! unit-tested without a display, a model or a socket.

use std::sync::Arc;
use std::time::{Duration, Instant};

use resvg::tiny_skia::Pixmap;

use crate::actions::{PcAction, Question, ValueKind};
pub use crate::edit::Edit;
use crate::edit::TextInput;
use crate::secret::{self, Secret};

/// A captured screen. Shared, because a conversation keeps its latest shot
/// while the view and the model request read it too.
pub type Shot = Arc<Pixmap>;

/// A conversation idle for longer than this starts over on the next trigger.
pub const FRESH_AFTER: Duration = Duration::from_secs(10 * 60);
/// The most PC actions one task may run.
pub const MAX_STEPS: u32 = 15;

/// One turn of the on-screen conversation.
#[derive(Clone, Debug)]
pub enum Turn {
    /// What the user asked, with the screen as it was when they asked and
    /// the text they had selected. Only the newest turn keeps its shot; it is
    /// the only one sent.
    User { text: String, shot: Option<Shot>, selection: Option<String> },
    /// The model's whole reply (a UI document).
    Assistant { text: String },
}

/// Turns the overlay writes for the model, not the user.
fn is_report(text: &str) -> bool {
    text.starts_with("Ran: ")
        || text.starts_with("Done: ")
        || text.starts_with("Here is my screen now")
        || text.starts_with('(')
}

impl Turn {
    fn said(text: impl Into<String>) -> Turn {
        Turn::User { text: text.into(), shot: None, selection: None }
    }
}

/// Keys the overlay reacts to. Everything else stays with the focused app.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Key {
    Char(char),
    /// Caret, selection, deletion and undo in the prompt.
    Edit(Edit),
    Enter,
    Escape,
    /// Ctrl+N: start a new chat.
    NewChat,
    Copy,
    Cut,
    /// Ctrl+V / Shift+Insert: the daemon reads the clipboard and inserts it.
    Paste,
}

/// How the overlay takes the keyboard while it is visible.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Keyboard {
    /// The prompt is being typed: every key goes to the overlay.
    Exclusive,
    /// Only Escape (and typing once the user clicks the card) reaches the
    /// overlay; the desktop keeps the keyboard.
    OnDemand,
    /// The smart ball is up: no key reaches the overlay, not even Escape,
    /// so the user keeps working. Clicking the orb brings the card back
    /// ([`OnDemand`](Keyboard::OnDemand) again).
    Passive,
}

/// What to do once the screen is captured.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AfterCapture {
    /// Show the prompt input and wait for a question.
    Prompt,
    /// Ask this right away; the screenshot goes along only if
    /// [`needs_screen`] says the question is about the screen.
    Ask(String),
    /// Ask this with the screenshot (after `look_at_screen` or a desktop action).
    Look(String),
}

/// A cheap guess whether a question is about what is on screen. Everything
/// else is asked text-only; the model can still call `look_at_screen`.
pub fn needs_screen(question: &str) -> bool {
    let q = format!(" {} ", question.to_lowercase().replace(|c: char| !c.is_alphanumeric() && c != '\'', " "));
    const PHRASES: &[&str] = &[
        " screen", " this window", " this error", " this page", " this dialog", " this app", " looking at",
        " see here", " on here", " selected", " click", " button", " where is", " where do i", " what s this",
        " what is this", " this icon", " this menu", " the menu", " my desktop", " this tab",
    ];
    PHRASES.iter().any(|p| q.contains(p))
}

/// How far the user has let a task go without asking again.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Consent {
    /// Every action shows the permission card.
    PerAction,
    /// "Allow for this task": until the task ends or the overlay closes.
    WholeTask,
}

/// A run of PC actions the model drives, one reply per step.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Task {
    /// Actions run so far.
    pub steps: u32,
    pub consent: Consent,
    /// The last action, for the progress line.
    pub doing: String,
    /// Secrets the user gave so far; the next one is `{{secret:secrets+1}}`.
    pub secrets: u32,
}

impl Task {
    fn new() -> Task {
        Task { steps: 0, consent: Consent::PerAction, doing: String::new(), secrets: 0 }
    }
}

/// What the user is typing on the input card.
#[derive(Clone, Debug)]
pub enum Entry {
    Typed(TextInput),
    /// A secret: never in a [`TextInput`] (its undo history would keep copies).
    Hidden(Secret),
}

impl Entry {
    fn for_kind(kind: ValueKind) -> Entry {
        match kind {
            ValueKind::Secret => Entry::Hidden(Secret::new()),
            _ => Entry::Typed(TextInput::default()),
        }
    }

    /// What the field shows: the text with its caret, or one `•` per character.
    pub fn display(&self) -> String {
        match self {
            Entry::Typed(t) => t.display(),
            Entry::Hidden(s) => "•".repeat(s.len()),
        }
    }
}

/// The user's answer on the permission card.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Permit {
    Once,
    WholeTask,
    /// Allow this kind of action for good (the daemon saves it).
    Always,
    Deny,
}

#[derive(Clone, Debug)]
pub enum State {
    /// Nothing on screen. The last conversation is kept with the time it
    /// ended, so a trigger soon after continues it.
    Idle { turns: Vec<Turn>, since: Option<Instant> },
    /// The overlay is hidden and the screen is being captured.
    Capturing { turns: Vec<Turn>, then: AfterCapture, task: Option<Task> },
    /// The user is typing a question into the overlay's prompt. `shot` is
    /// `None` for a follow-up: the screen is captured when it is sent, so
    /// the model sees what changed since the last answer.
    Interacting { turns: Vec<Turn>, shot: Option<Shot>, input: TextInput, selection: Option<String> },
    /// The request is sent; no token has arrived yet.
    Asking { turns: Vec<Turn>, task: Option<Task> },
    /// Tokens are arriving and the UI builds itself from `reply`.
    Streaming { turns: Vec<Turn>, reply: String, task: Option<Task> },
    /// The whole reply is on screen and can be pressed.
    Showing { turns: Vec<Turn> },
    /// The permission card for `action` is up.
    Permitting { turns: Vec<Turn>, action: PcAction, task: Task },
    /// The overlay is hidden and `action` runs on the desktop.
    Acting { turns: Vec<Turn>, action: PcAction, task: Task },
    /// A command or file write runs in the background; the overlay stays up.
    Running { turns: Vec<Turn>, action: PcAction, task: Task },
    /// The input card: the model asked the user for a value.
    Answering { turns: Vec<Turn>, question: Question, entry: Entry, task: Task },
    /// The overlay is fading out.
    Dismissing { turns: Vec<Turn> },
    /// Something failed; the message stays on screen until Escape.
    Error { message: String, turns: Vec<Turn> },
}

#[derive(Clone, Debug)]
pub enum Event {
    /// The hotkey or `weaver-overlay ask`, with or without a question.
    Trigger { question: Option<String>, now: Instant },
    /// The screen, and the selected text when it was asked for and found.
    Captured { shot: Shot, selection: Option<String> },
    CaptureFailed(String),
    Key(Key),
    /// A chunk of the model's reply.
    Token(String),
    /// The reply ended and parsed into a complete document; `action` is the
    /// task step it plans, if any.
    Done { action: Option<PcAction> },
    AskFailed(String),
    /// A button or `@ToAssistant` action in the reply was pressed.
    Pressed { message: String },
    /// A message button on a pinned widget: a new question about the pin.
    /// `context` (the pin's source) goes to the model but does not decide
    /// whether the screen is captured.
    PinPressed { message: String, context: String, now: Instant },
    /// A button asked for a PC action.
    Requested(PcAction),
    Permit(Permit),
    /// The action ran (and the desktop had a moment to react).
    Acted(Result<(), String>),
    /// A command or file write finished; its report for the model.
    Ran(String),
    /// "New chat" in the prompt.
    NewChat,
    FadedOut { now: Instant },
    /// Anything else went wrong (a backend call, a bad press): shown on
    /// screen from any state.
    Fail(String),
}

#[derive(Clone, Debug)]
pub enum Effect {
    /// Take the overlay off screen (so a capture doesn't see it, and so an
    /// action reaches the user's window). Also releases the keyboard.
    HideOverlay,
    /// Capture the screen; with `selection`, also read the selected text.
    Capture { selection: bool },
    ShowOverlay(Keyboard),
    /// Send the conversation; its last turn is the new question.
    Ask { turns: Vec<Turn> },
    /// Drop the running request: its tokens must never reach the state.
    CancelAsk,
    FadeOut,
    /// Run the action on the desktop, wait for it to settle, then report `Acted`.
    Act(PcAction),
    /// Start a command or file write off the UI thread; it reports `Ran`.
    Run(PcAction),
    /// Kill the running command.
    KillRun,
    /// Put the text on the clipboard.
    Copy(String),
    /// Read the clipboard and insert it into the prompt.
    Paste,
    /// Hold a secret the user typed as `{{secret:n}}` until the task ends.
    KeepSecret { n: u32, secret: Secret },
}

impl State {
    pub fn idle() -> State {
        State::Idle { turns: Vec::new(), since: None }
    }

    /// The turns so far.
    pub fn turns(&self) -> &[Turn] {
        match self {
            State::Idle { turns, .. }
            | State::Capturing { turns, .. }
            | State::Interacting { turns, .. }
            | State::Asking { turns, .. }
            | State::Streaming { turns, .. }
            | State::Showing { turns }
            | State::Permitting { turns, .. }
            | State::Acting { turns, .. }
            | State::Running { turns, .. }
            | State::Answering { turns, .. }
            | State::Dismissing { turns }
            | State::Error { turns, .. } => turns,
        }
    }

    fn into_turns(self) -> Vec<Turn> {
        match self {
            State::Idle { turns, .. }
            | State::Capturing { turns, .. }
            | State::Interacting { turns, .. }
            | State::Asking { turns, .. }
            | State::Streaming { turns, .. }
            | State::Showing { turns }
            | State::Permitting { turns, .. }
            | State::Acting { turns, .. }
            | State::Running { turns, .. }
            | State::Answering { turns, .. }
            | State::Dismissing { turns }
            | State::Error { turns, .. } => turns,
        }
    }

    /// The reply being drawn: the streaming text, or the last answer.
    pub fn reply(&self) -> Option<&str> {
        match self {
            State::Streaming { reply, .. } => Some(reply),
            State::Showing { turns } | State::Interacting { turns, .. } => last_answer(turns),
            _ => None,
        }
    }

    /// Whether the overlay is mapped in this state. Every transition into a
    /// state where this is false emits `HideOverlay`, and every one out of it
    /// `ShowOverlay`.
    pub fn on_screen(&self) -> bool {
        !matches!(self, State::Idle { .. } | State::Capturing { .. } | State::Acting { .. })
    }

    /// The question currently being answered.
    pub fn question(&self) -> Option<&str> {
        self.turns().iter().rev().find_map(|t| match t {
            Turn::User { text, .. } => Some(text.as_str()),
            Turn::Assistant { .. } => None,
        })
    }

    /// What the user really asked: the newest user turn the overlay did not
    /// write itself (command reports, "Done: …", screen follow-ups). The
    /// card shows this, never raw tool output.
    pub fn asked(&self) -> Option<&str> {
        self.turns().iter().rev().find_map(|t| match t {
            Turn::User { text, .. } if !is_report(text) => Some(text.as_str()),
            _ => None,
        })
    }

    /// The question went with a screenshot (the model is looking at the screen).
    pub fn looking(&self) -> bool {
        self.turns().iter().rev().find_map(|t| match t {
            Turn::User { shot, .. } => Some(shot.is_some()),
            Turn::Assistant { .. } => None,
        }) == Some(true)
    }

    /// The running task, for the progress line.
    pub fn task(&self) -> Option<&Task> {
        match self {
            State::Capturing { task, .. } | State::Asking { task, .. } | State::Streaming { task, .. } => {
                task.as_ref()
            }
            State::Permitting { task, .. }
            | State::Acting { task, .. }
            | State::Running { task, .. }
            | State::Answering { task, .. } => Some(task),
            _ => None,
        }
    }
}

fn last_answer(turns: &[Turn]) -> Option<&str> {
    turns.iter().rev().find_map(|t| match t {
        Turn::Assistant { text } => Some(text.as_str()),
        Turn::User { .. } => None,
    })
}

/// The conversation a new trigger continues: the current one, unless it
/// ended more than [`FRESH_AFTER`] ago. A question still waiting for its
/// answer is dropped; the new one replaces it.
fn continued(state: State, now: Instant) -> Vec<Turn> {
    let stale = matches!(&state, State::Idle { since: Some(t), .. } if now.saturating_duration_since(*t) > FRESH_AFTER);
    if stale {
        return Vec::new();
    }
    let unanswered = matches!(state, State::Asking { .. } | State::Streaming { .. } | State::Error { .. });
    let mut turns = state.into_turns();
    if unanswered {
        drop_unanswered(&mut turns);
    }
    turns
}

fn drop_unanswered(turns: &mut Vec<Turn>) {
    if matches!(turns.last(), Some(Turn::User { .. })) {
        turns.pop();
    }
}

/// Capture and then prompt or ask, keeping `turns`.
fn restart(question: Option<String>, turns: Vec<Turn>, was_asking: bool) -> (State, Vec<Effect>) {
    let then = match question {
        Some(q) if !q.trim().is_empty() => AfterCapture::Ask(q),
        _ => AfterCapture::Prompt,
    };
    let mut effects = Vec::new();
    if was_asking {
        effects.push(Effect::CancelAsk);
    }
    effects.extend([Effect::HideOverlay, Effect::Capture { selection: true }]);
    (State::Capturing { turns, then, task: None }, effects)
}

fn ask(
    mut turns: Vec<Turn>,
    text: String,
    shot: Option<Shot>,
    selection: Option<String>,
    task: Option<Task>,
) -> (State, Vec<Effect>) {
    for turn in &mut turns {
        if let Turn::User { shot, .. } = turn {
            *shot = None;
        }
    }
    turns.push(Turn::User { text, shot, selection });
    let effects = vec![Effect::ShowOverlay(Keyboard::OnDemand), Effect::Ask { turns: turns.clone() }];
    (State::Asking { turns, task }, effects)
}

fn dismiss(mut turns: Vec<Turn>, was_asking: bool) -> (State, Vec<Effect>) {
    let mut effects = Vec::new();
    if was_asking {
        effects.push(Effect::CancelAsk);
        drop_unanswered(&mut turns);
    }
    effects.push(Effect::FadeOut);
    (State::Dismissing { turns }, effects)
}

/// Ask for permission, or act right away when the task already has it.
fn propose(turns: Vec<Turn>, action: PcAction, task: Task) -> (State, Vec<Effect>) {
    if let PcAction::Ask(question) = action {
        let entry = Entry::for_kind(question.kind);
        return (State::Answering { turns, question, entry, task }, vec![Effect::ShowOverlay(Keyboard::Exclusive)]);
    }
    match task.consent {
        _ if action == PcAction::LookAtScreen => act(turns, action, task),
        Consent::WholeTask => act(turns, action, task),
        Consent::PerAction => (State::Permitting { turns, action, task }, vec![Effect::ShowOverlay(Keyboard::Exclusive)]),
    }
}

fn act(turns: Vec<Turn>, action: PcAction, mut task: Task) -> (State, Vec<Effect>) {
    task.steps += 1;
    task.doing = action.describe();
    if action == PcAction::LookAtScreen {
        let then = AfterCapture::Look("Here is my screen now. Continue.".into());
        return (State::Capturing { turns, then, task: Some(task) }, vec![Effect::HideOverlay, Effect::Capture { selection: false }]);
    }
    if !action.is_gui() {
        let effects = vec![Effect::ShowOverlay(Keyboard::OnDemand), Effect::Run(action.clone())];
        return (State::Running { turns, action, task }, effects);
    }
    let effects = vec![Effect::HideOverlay, Effect::Act(action.clone())];
    (State::Acting { turns, action, task }, effects)
}

/// The user said no: the model hears about it with the next question.
fn denied(mut turns: Vec<Turn>, action: &PcAction) -> (State, Vec<Effect>) {
    turns.push(Turn::said(format!(
        "(I denied permission for: {}. Do not try it again unless I ask.)",
        action.describe()
    )));
    (State::Showing { turns }, vec![Effect::ShowOverlay(Keyboard::Exclusive)])
}

/// The one transition function. Pairs not listed leave the state alone:
/// they are races (a token after Escape, a key while capturing) whose
/// right handling is to ignore them.
pub fn reduce(state: State, event: Event) -> (State, Vec<Effect>) {
    use State as S;
    let asking = matches!(state, S::Asking { .. } | S::Streaming { .. });
    match (state, event) {
        // The hotkey on a visible overlay closes it.
        (state, Event::Trigger { question: None, .. }) if state.on_screen() && !matches!(state, S::Dismissing { .. }) => {
            dismiss(state.into_turns(), asking)
        }
        (state, Event::Trigger { question, now }) => restart(question, continued(state, now), asking),
        // No hide-and-capture unless the message is about the screen: hiding
        // the overlay blinks every pin off and on.
        (state, Event::PinPressed { message, context, now }) => {
            let screen = needs_screen(&message);
            let text = format!("{message}\n\n{context}");
            let turns = continued(state, now);
            let (s, mut fx) = if screen {
                let fx = vec![Effect::HideOverlay, Effect::Capture { selection: false }];
                (State::Capturing { turns, then: AfterCapture::Ask(text), task: None }, fx)
            } else {
                ask(turns, text, None, None, None)
            };
            if asking {
                fx.insert(0, Effect::CancelAsk);
            }
            (s, fx)
        }
        (state, Event::Fail(message)) => {
            let mut effects = Vec::new();
            if asking {
                effects.push(Effect::CancelAsk);
            }
            effects.push(Effect::ShowOverlay(Keyboard::OnDemand));
            (S::Error { message, turns: state.into_turns() }, effects)
        }

        (S::Capturing { turns, then, task }, Event::Captured { shot, selection }) => match then {
            AfterCapture::Prompt => (
                S::Interacting { turns, shot: Some(shot), input: TextInput::default(), selection },
                vec![Effect::ShowOverlay(Keyboard::Exclusive)],
            ),
            AfterCapture::Ask(question) => {
                let shot = needs_screen(&question).then_some(shot);
                ask(turns, question, shot, selection, task)
            }
            AfterCapture::Look(text) => ask(turns, text, Some(shot), selection, task),
        },
        (S::Capturing { turns, .. }, Event::CaptureFailed(message)) => {
            (S::Error { message, turns }, vec![Effect::ShowOverlay(Keyboard::OnDemand)])
        }

        (S::Interacting { turns, shot, mut input, selection }, Event::Key(key)) => match key {
            Key::Char(c) => {
                input.apply(Edit::Insert(c.to_string()));
                (S::Interacting { turns, shot, input, selection }, vec![])
            }
            Key::Edit(e) => {
                input.apply(e);
                (S::Interacting { turns, shot, input, selection }, vec![])
            }
            Key::Copy => {
                let copied = input.selected().map(Effect::Copy).into_iter().collect();
                (S::Interacting { turns, shot, input, selection }, copied)
            }
            Key::Cut => {
                let cut = input.cut().map(Effect::Copy).into_iter().collect();
                (S::Interacting { turns, shot, input, selection }, cut)
            }
            Key::Paste => (S::Interacting { turns, shot, input, selection }, vec![Effect::Paste]),
            Key::NewChat => (S::Interacting { turns: Vec::new(), shot, input, selection }, vec![]),
            Key::Enter if input.text().trim().is_empty() => (S::Interacting { turns, shot, input, selection }, vec![]),
            Key::Enter => send(turns, shot, input.text(), selection),
            Key::Escape => dismiss(turns, false),
        },
        (S::Interacting { shot, input, selection, .. }, Event::NewChat) => {
            (S::Interacting { turns: Vec::new(), shot, input, selection }, vec![])
        }
        // An example chip: ask it as if typed.
        (S::Interacting { turns, shot, selection, .. }, Event::Pressed { message }) => send(turns, shot, message, selection),

        (S::Asking { turns, task }, Event::Token(t)) => (S::Streaming { turns, reply: t, task }, vec![]),
        (S::Streaming { turns, mut reply, task }, Event::Token(t)) => {
            reply.push_str(&t);
            (S::Streaming { turns, reply, task }, vec![])
        }
        (S::Streaming { mut turns, reply, task }, Event::Done { action }) => {
            turns.push(Turn::Assistant { text: reply });
            let task = task.unwrap_or_else(Task::new);
            match action {
                Some(action) if task.steps < MAX_STEPS => propose(turns, action, task),
                Some(_) => {
                    turns.push(Turn::said(format!("(Stopped: a task may take at most {MAX_STEPS} actions.)")));
                    (S::Showing { turns }, vec![Effect::ShowOverlay(Keyboard::Exclusive)])
                }
                None => (S::Showing { turns }, vec![Effect::ShowOverlay(Keyboard::Exclusive)]),
            }
        }
        (S::Asking { turns, .. }, Event::Done { .. }) => {
            (S::Error { message: "the model returned an empty reply".into(), turns }, vec![])
        }
        (S::Asking { turns, .. } | S::Streaming { turns, .. }, Event::AskFailed(message)) => {
            (S::Error { message, turns }, vec![])
        }
        (S::Asking { turns, .. } | S::Streaming { turns, .. }, Event::Key(Key::Escape)) => dismiss(turns, true),

        (S::Showing { turns }, Event::Pressed { message }) => send(turns, None, message, None),
        // A button pressed before the stream formally ended (a slow or stuck
        // tail): what's on screen is the reply, so stop waiting and go on.
        (S::Streaming { mut turns, reply, .. }, Event::Pressed { message }) => {
            turns.push(Turn::Assistant { text: reply });
            let (s, mut fx) = send(turns, None, message, None);
            fx.insert(0, Effect::CancelAsk);
            (s, fx)
        }
        // Retry on the error card: the failed question replaces itself.
        (S::Error { mut turns, .. }, Event::Pressed { message }) => {
            drop_unanswered(&mut turns);
            send(turns, None, message, None)
        }
        (S::Showing { turns }, Event::Requested(action)) => propose(turns, action, Task::new()),
        (S::Showing { turns }, Event::Key(Key::Char(c))) => (
            S::Interacting { turns, shot: None, input: TextInput::new(&c.to_string()), selection: None },
            vec![Effect::ShowOverlay(Keyboard::Exclusive)],
        ),
        (S::Showing { turns } | S::Error { turns, .. }, Event::Key(Key::Escape)) => dismiss(turns, false),

        (S::Permitting { turns, action, task }, Event::Permit(Permit::Once | Permit::Always) | Event::Key(Key::Enter)) => {
            act(turns, action, task)
        }
        (S::Permitting { turns, action, task }, Event::Permit(Permit::WholeTask)) => {
            act(turns, action, Task { consent: Consent::WholeTask, ..task })
        }
        (S::Permitting { turns, action, .. }, Event::Permit(Permit::Deny) | Event::Key(Key::Escape)) => {
            denied(turns, &action)
        }

        (S::Acting { turns, task, .. }, Event::Acted(Ok(()))) => {
            let next = format!(
                "Done: {}. Here is the new screen; continue with the next action, or reply without `next` if the task is finished.",
                task.doing
            );
            (
                S::Capturing { turns, then: AfterCapture::Look(next), task: Some(task) },
                vec![Effect::HideOverlay, Effect::Capture { selection: false }],
            )
        }
        (S::Running { turns, task, .. }, Event::Ran(report)) => {
            let text = format!("{report}\n\n(Continue with the next step, or reply without `next` if the task is finished.)");
            ask(turns, text, None, None, Some(task))
        }
        (S::Running { turns, action, .. }, Event::Key(Key::Escape)) => {
            let mut turns = turns;
            turns.push(Turn::said(format!("(I stopped it: {}.)", action.describe())));
            let (s, mut fx) = dismiss(turns, false);
            fx.insert(0, Effect::KillRun);
            (s, fx)
        }
        (S::Acting { turns, action, .. }, Event::Acted(Err(e))) => (
            S::Error { message: format!("{} failed: {e}", action.describe()), turns },
            vec![Effect::ShowOverlay(Keyboard::OnDemand)],
        ),

        (S::Answering { turns, question, entry, task }, Event::Key(key)) => answering(turns, question, entry, task, key),
        (S::Answering { turns, question, task, .. }, Event::Pressed { message }) if question.choices.contains(&message) => {
            answered(turns, &question, message, task)
        }

        (S::Dismissing { turns }, Event::FadedOut { now }) => (S::Idle { turns, since: Some(now) }, vec![Effect::HideOverlay]),

        (state, _) => (state, vec![]),
    }
}

/// A key on the input card.
fn answering(mut turns: Vec<Turn>, question: Question, entry: Entry, mut task: Task, key: Key) -> (State, Vec<Effect>) {
    let (entry, effects) = match (entry, key) {
        (_, Key::Escape) => {
            turns.push(Turn::said(format!("(I did not answer \"{}\".)", question.label)));
            return dismiss(turns, false);
        }
        (Entry::Hidden(secret), Key::Enter) if !secret.is_empty() => {
            task.secrets += 1;
            let n = task.secrets;
            let text = format!(
                "(I entered \"{}\" privately; you will never see it. It is {}: put that handle exactly where the value \
                 goes, in run_command's cmd or as its `password` for a sudo command. Never ask me to type it in chat.)",
                question.label,
                secret::handle(n)
            );
            let (state, mut effects) = ask(turns, text, None, None, Some(task));
            effects.insert(0, Effect::KeepSecret { n, secret });
            return (state, effects);
        }
        (Entry::Typed(input), Key::Enter) if question.kind != ValueKind::Choice => {
            let value = input.text().trim().to_owned();
            let ok = match question.kind {
                ValueKind::Number => value.parse::<f64>().is_ok_and(f64::is_finite),
                _ => !value.is_empty(),
            };
            if ok {
                return answered(turns, &question, value, task);
            }
            (Entry::Typed(input), vec![])
        }
        (Entry::Hidden(mut s), Key::Char(c)) => {
            s.push(c.encode_utf8(&mut [0; 4]));
            (Entry::Hidden(s), vec![])
        }
        (Entry::Hidden(mut s), Key::Edit(Edit::Insert(text))) => {
            s.push(text.trim_end_matches(['\n', '\r']));
            (Entry::Hidden(s), vec![])
        }
        (Entry::Hidden(mut s), Key::Edit(Edit::Backspace { word })) => {
            if word {
                s.clear();
            } else {
                s.pop();
            }
            (Entry::Hidden(s), vec![])
        }
        (entry, Key::Paste) => (entry, vec![Effect::Paste]),
        (Entry::Typed(mut input), Key::Char(c)) => {
            input.apply(Edit::Insert(c.to_string()));
            (Entry::Typed(input), vec![])
        }
        (Entry::Typed(mut input), Key::Edit(e)) => {
            input.apply(e);
            (Entry::Typed(input), vec![])
        }
        (Entry::Typed(input), Key::Copy) => {
            let copied = input.selected().map(Effect::Copy).into_iter().collect();
            (Entry::Typed(input), copied)
        }
        (Entry::Typed(mut input), Key::Cut) => {
            let cut = input.cut().map(Effect::Copy).into_iter().collect();
            (Entry::Typed(input), cut)
        }
        // Copying a secret, caret moves in it, Enter on an empty field: nothing.
        (entry, _) => (entry, vec![]),
    };
    (State::Answering { turns, question, entry, task }, effects)
}

/// A plain answer goes to the model as the next turn of the task.
fn answered(turns: Vec<Turn>, question: &Question, value: String, task: Task) -> (State, Vec<Effect>) {
    ask(turns, format!("(I answered \"{}\": {value})", question.label), None, None, Some(task))
}

/// Ask what was typed: text-only unless it is about the screen; then with
/// the prompt's shot, or a fresh one for a follow-up.
fn send(turns: Vec<Turn>, shot: Option<Shot>, input: String, selection: Option<String>) -> (State, Vec<Effect>) {
    match shot {
        _ if !needs_screen(&input) => ask(turns, input, None, selection, None),
        Some(shot) => ask(turns, input, Some(shot), selection, None),
        None => (
            State::Capturing { turns, then: AfterCapture::Ask(input), task: None },
            vec![Effect::HideOverlay, Effect::Capture { selection: false }],
        ),
    }
}

/// The daemon's rule: a task's secrets live exactly as long as the task.
pub fn retire_secrets(state: &State, vault: &mut secret::Vault) {
    if state.task().is_none() {
        vault.forget();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shot() -> Shot {
        Arc::new(Pixmap::new(4, 4).unwrap())
    }

    fn captured() -> Event {
        Event::Captured { shot: shot(), selection: None }
    }

    fn done() -> Event {
        Event::Done { action: None }
    }

    fn run(mut state: State, events: Vec<Event>) -> (State, Vec<Effect>) {
        let mut all = Vec::new();
        for e in events {
            let (s, fx) = reduce(state, e);
            state = s;
            all.extend(fx);
        }
        (state, all)
    }

    fn trigger(q: Option<&str>) -> Event {
        Event::Trigger { question: q.map(str::to_owned), now: Instant::now() }
    }

    fn click() -> PcAction {
        PcAction::Click { x: 10, y: 20, button: crate::actions::MouseButton::Left, double: false }
    }

    fn asking(kind: ValueKind, choices: &[&str]) -> State {
        let question = Question { label: "Your password".into(), kind, choices: choices.iter().map(|c| c.to_string()).collect(), hint: None };
        let ask = PcAction::Ask(question);
        let (s, fx) = run(State::idle(), vec![trigger(Some("update my system")), captured(), Event::Token("x".into()), Event::Done { action: Some(ask) }]);
        assert!(matches!(s, State::Answering { .. }), "{s:?}");
        assert!(matches!(fx.last(), Some(Effect::ShowOverlay(Keyboard::Exclusive))));
        s
    }

    fn typed(text: &str) -> Vec<Event> {
        text.chars().map(|c| Event::Key(Key::Char(c))).collect()
    }

    #[test]
    fn ask_value_sends_plain_answers_and_validates_numbers() {
        let (s, _) = run(asking(ValueKind::Number, &[]), typed("abc"));
        let (s, fx) = run(s, vec![Event::Key(Key::Enter)]);
        assert!(matches!(s, State::Answering { .. }) && fx.is_empty(), "not a number: stays");
        let (s, _) = run(asking(ValueKind::Number, &[]), typed("42.5"));
        let (s, fx) = run(s, vec![Event::Key(Key::Enter)]);
        assert!(matches!(&s, State::Asking { task: Some(_), .. }));
        assert_eq!(s.question(), Some("(I answered \"Your password\": 42.5)"));
        assert!(matches!(fx.last(), Some(Effect::Ask { .. })));
        // Choices: a button press picks; anything else pressed is ignored.
        let s = asking(ValueKind::Choice, &["Fast", "Safe"]);
        let (s, _) = run(s, vec![Event::Pressed { message: "Other".into() }]);
        let (s, _) = run(s, vec![Event::Pressed { message: "Safe".into() }]);
        assert_eq!(s.question(), Some("(I answered \"Your password\": Safe)"));
        // Escape skips and says so.
        let (s, _) = run(asking(ValueKind::Text, &[]), vec![Event::Key(Key::Escape)]);
        assert!(matches!(s, State::Dismissing { .. }));
    }

    /// The model, the history and the logs only ever see the handle.
    #[test]
    fn a_secret_never_leaks_into_history_prompt_or_logs() {
        const PW: &str = "s3cr3t-Pa55";
        let mut log = String::new();
        let mut state = asking(ValueKind::Secret, &[]);
        let mut events = typed(PW);
        events.push(Event::Key(Key::Edit(Edit::Insert("!x".into()))));
        events.push(Event::Key(Key::Edit(Edit::Backspace { word: false })));
        events.push(Event::Key(Key::Copy));
        events.push(Event::Key(Key::Enter));
        let mut vault = crate::secret::Vault::default();
        for e in events {
            let (s, fx) = reduce(state, e);
            if let State::Answering { entry, .. } = &s {
                assert_eq!(entry.display().chars().count(), entry.display().matches('•').count());
            }
            log.push_str(&format!("{s:?}\n{fx:?}\n"));
            for f in fx {
                if let Effect::KeepSecret { n, secret } = f {
                    vault.keep(n, secret);
                }
            }
            state = s;
        }
        assert_eq!(vault.substitute("{{secret:1}}").unwrap().expose(), format!("{PW}!"));
        assert_eq!(state.task().map(|t| t.secrets), Some(1));
        // The model plans a sudo command with the handle; it runs; the report returns.
        let cmd = PcAction::Run { cmd: "sudo -k true".into(), cwd: None, why: None, password: Some("{{secret:1}}".into()) };
        let (s, fx) = run(state, vec![Event::Token("y".into()), Event::Done { action: Some(cmd.clone()) }]);
        log.push_str(&format!("{s:?}\n{fx:?}\n{:?}\n{}\n", cmd.detail(), cmd.describe()));
        let card = crate::view::Card::Permit { action: cmd.describe(), detail: cmd.detail(), always: cmd.always_label().into() };
        let card = card.source().unwrap();
        log.push_str(&format!("{vault:?}\n{:?}\n", vault.prepare("sudo -k true {{secret:1}}", Some("{{secret:1}}")).unwrap()));
        let echo = PcAction::Run { cmd: format!("echo {}", "{{secret:1}}"), cwd: Some("/tmp".into()), why: None, password: None };
        let report = crate::exec::run(&echo, &vault, &std::sync::atomic::AtomicBool::new(false));
        let (s, fx) = run(s, vec![Event::Permit(Permit::Once), Event::Ran(report)]);
        log.push_str(&format!("{s:?}\n{fx:?}\n"));
        let cfg = crate::model::ModelConfig { base_url: "x".into(), model: "m".into(), key_var: "K".into(), key: "k".into() };
        let body = crate::model::request_body(&cfg, s.turns(), 100, 100).unwrap().to_string();
        assert!(body.contains("{{secret:1}}") && body.contains("••••"), "{body}");
        for (what, text) in [("history", &body), ("logs", &log), ("permit card", &card)] {
            assert!(!text.contains(PW) && !text.contains("s3cr3t"), "the secret leaked into the {what}");
        }
        // The permission card shows it masked and says the password is used.
        let (label, code) = cmd.detail().unwrap();
        assert!(label.ends_with("uses your password") && code == "$ sudo -k true");
    }

    #[test]
    fn secrets_are_forgotten_when_the_task_ends() {
        let mut vault = crate::secret::Vault::default();
        let mut state = asking(ValueKind::Secret, &[]);
        let mut events = typed("pw");
        events.extend([Event::Key(Key::Enter), Event::Token("done".into())]);
        // As the daemon does: keep each secret, retire them after every step.
        for e in events {
            let (s, fx) = reduce(state, e);
            for f in fx {
                if let Effect::KeepSecret { n, secret } = f {
                    vault.keep(n, secret);
                }
            }
            retire_secrets(&s, &mut vault);
            state = s;
        }
        assert_eq!(vault.len(), 1, "kept while the task runs");
        let (s, _) = reduce(state, done());
        retire_secrets(&s, &mut vault);
        assert!(matches!(s, State::Showing { .. }) && s.task().is_none());
        assert!(vault.is_empty() && vault.substitute("{{secret:1}}").is_err());
    }

    #[test]
    fn a_button_pressed_mid_stream_still_answers() {
        let (s, _) = run(State::idle(), vec![trigger(Some("q")), captured(), Event::Token("x".into())]);
        assert!(matches!(s, State::Streaming { .. }));
        let (s, fx) = reduce(s, Event::Pressed { message: "next".into() });
        assert!(matches!(fx.first(), Some(Effect::CancelAsk)), "{fx:?}");
        assert!(fx.iter().any(|e| matches!(e, Effect::Ask { .. })), "{fx:?}");
        assert!(matches!(s, State::Asking { .. }), "{s:?}");
    }

    #[test]
    fn a_pin_button_asks_without_hiding_the_pins() {
        let pressed = |m: &str| Event::PinPressed { message: m.into(), context: "a card".into(), now: Instant::now() };
        let (s, fx) = reduce(State::idle(), pressed("hourly please"));
        assert!(!fx.iter().any(|e| matches!(e, Effect::HideOverlay | Effect::Capture { .. })), "{fx:?}");
        assert!(matches!(s, State::Asking { .. }), "{s:?}");
        let (_, fx) = reduce(State::idle(), pressed("what is on my screen"));
        assert!(fx.iter().any(|e| matches!(e, Effect::Capture { .. })), "{fx:?}");
    }

    /// A conversation with one answer on screen.
    fn answered() -> State {
        run(State::idle(), vec![trigger(Some("q")), captured(), Event::Token("x".into()), done()]).0
    }

    /// A reply that plans `action`, waiting on the permission card.
    fn permitting() -> State {
        let (s, fx) =
            run(State::idle(), vec![trigger(Some("save it")), captured(), Event::Token("x".into()), Event::Done { action: Some(click()) }]);
        assert!(matches!(fx.last(), Some(Effect::ShowOverlay(Keyboard::Exclusive))));
        assert!(matches!(s, State::Permitting { .. }));
        s
    }

    #[test]
    fn trigger_with_question_captures_then_asks() {
        let (s, fx) = reduce(State::idle(), trigger(Some("where is wifi?")));
        assert!(matches!(&s, State::Capturing { then: AfterCapture::Ask(q), .. } if q == "where is wifi?"));
        assert!(matches!(fx[..], [Effect::HideOverlay, Effect::Capture { selection: true }]));
        let (s, fx) = reduce(s, captured());
        assert!(matches!(&s, State::Asking { turns, .. } if turns.len() == 1));
        assert!(matches!(&fx[..], [Effect::ShowOverlay(Keyboard::OnDemand), Effect::Ask { turns }] if turns.len() == 1));
        assert_eq!(s.question(), Some("where is wifi?"));
    }

    #[test]
    fn selected_text_rides_with_the_question() {
        let (s, _) = run(
            State::idle(),
            vec![trigger(None), Event::Captured { shot: shot(), selection: Some("sel".into()) }, Event::Key(Key::Char('a')), Event::Key(Key::Enter)],
        );
        assert!(matches!(s.turns().last(), Some(Turn::User { selection: Some(t), .. }) if t == "sel"));
    }

    #[test]
    fn blank_question_opens_the_prompt() {
        let (s, _) = run(State::idle(), vec![trigger(Some("  ")), captured()]);
        assert!(matches!(s, State::Interacting { shot: Some(_), ref input, .. } if input.is_empty()));
    }

    #[test]
    fn typing_and_enter_asks_with_the_captured_shot() {
        let (s, fx) = run(
            State::idle(),
            vec![
                trigger(None),
                captured(),
                Event::Key(Key::Char('h')),
                Event::Key(Key::Char('x')),
                Event::Key(Key::Edit(Edit::Backspace { word: false })),
                Event::Key(Key::Char('i')),
                Event::Key(Key::Enter),
            ],
        );
        assert_eq!(s.question(), Some("hi"));
        assert!(matches!(s, State::Asking { .. }));
        assert!(fx.iter().any(|e| matches!(e, Effect::ShowOverlay(Keyboard::Exclusive))));
        assert_eq!(fx.iter().filter(|e| matches!(e, Effect::Capture { .. })).count(), 1);
    }

    #[test]
    fn example_chip_asks_right_away() {
        let (s, _) = run(State::idle(), vec![trigger(None), captured(), Event::Pressed { message: "Explain this".into() }]);
        assert!(matches!(s, State::Asking { .. }));
        assert_eq!(s.question(), Some("Explain this"));
    }

    #[test]
    fn enter_on_empty_prompt_does_nothing() {
        let (s, _) = run(State::idle(), vec![trigger(None), captured()]);
        let (s, fx) = reduce(s, Event::Key(Key::Enter));
        assert!(matches!(s, State::Interacting { .. }));
        assert!(fx.is_empty());
    }

    #[test]
    fn tokens_stream_then_show() {
        let (s, _) = run(
            State::idle(),
            vec![trigger(Some("q")), captured(), Event::Token("root = Text".into()), Event::Token("Content(\"a\")".into())],
        );
        assert_eq!(s.reply(), Some("root = TextContent(\"a\")"));
        let (s, fx) = reduce(s, done());
        assert!(matches!(&s, State::Showing { turns } if turns.len() == 2));
        assert!(matches!(fx[..], [Effect::ShowOverlay(Keyboard::Exclusive)]), "typing reaches the follow-up");
        assert_eq!(s.reply(), Some("root = TextContent(\"a\")"));
    }

    #[test]
    fn done_without_tokens_is_an_error() {
        let (s, _) = run(State::idle(), vec![trigger(Some("q")), captured(), done()]);
        assert!(matches!(s, State::Error { .. }));
    }

    #[test]
    fn press_continues_with_a_fresh_capture() {
        let (s, fx) = reduce(answered(), Event::Pressed { message: "I clicked it, what's on screen now?".into() });
        assert!(matches!(fx[..], [Effect::HideOverlay, Effect::Capture { selection: false }]));
        let (s, fx) = reduce(s, captured());
        // question, answer, follow-up
        assert!(matches!(&fx[1], Effect::Ask { turns } if turns.len() == 3));
        assert!(matches!(s.turns().last(), Some(Turn::User { shot: Some(_), .. })));
        // A press that isn't about the screen asks right away, text-only.
        let (s, fx) = reduce(answered(), Event::Pressed { message: "next step".into() });
        assert!(matches!(fx[..], [Effect::ShowOverlay(_), Effect::Ask { .. }]), "{fx:?}");
        assert!(matches!(s.turns().last(), Some(Turn::User { shot: None, .. })));
    }

    #[test]
    fn typing_while_showing_starts_a_follow_up_that_recaptures() {
        let (s, fx) = reduce(answered(), Event::Key(Key::Char('w')));
        assert!(matches!(&s, State::Interacting { shot: None, input, .. } if input.text() == "w"));
        assert!(matches!(fx[..], [Effect::ShowOverlay(Keyboard::Exclusive)]));
        assert_eq!(s.reply(), Some("x"), "the last answer stays on screen while typing");
        let (t, fx) = reduce(s.clone(), Event::Key(Key::Enter));
        assert!(matches!(t, State::Asking { .. }) && !fx.iter().any(|e| matches!(e, Effect::Capture { .. })));
        let s = "hat button do I click".chars().fold(s, |s, c| reduce(s, Event::Key(Key::Char(c))).0);
        let (s, fx) = reduce(s, Event::Key(Key::Enter));
        assert!(matches!(s, State::Capturing { then: AfterCapture::Ask(_), .. }));
        assert!(matches!(fx[..], [Effect::HideOverlay, Effect::Capture { .. }]));
    }

    #[test]
    fn escape_while_streaming_cancels_and_fades() {
        let (s, _) = run(State::idle(), vec![trigger(Some("q")), captured(), Event::Token("x".into())]);
        let (s, fx) = reduce(s, Event::Key(Key::Escape));
        assert!(matches!(s, State::Dismissing { .. }));
        assert!(matches!(fx[..], [Effect::CancelAsk, Effect::FadeOut]));
        let (s, fx) = reduce(s, Event::FadedOut { now: Instant::now() });
        assert!(matches!(s, State::Idle { .. }));
        assert!(matches!(fx[..], [Effect::HideOverlay]));
    }

    #[test]
    fn late_tokens_after_dismiss_are_ignored() {
        for state in [State::idle(), State::Dismissing { turns: vec![] }, State::Error { message: "x".into(), turns: vec![] }] {
            let (s, fx) = reduce(state.clone(), Event::Token("late".into()));
            assert_eq!(format!("{s:?}"), format!("{state:?}"));
            assert!(fx.is_empty());
        }
    }

    #[test]
    fn retrigger_while_streaming_cancels_and_replaces_the_question() {
        let (s, _) = run(State::idle(), vec![trigger(Some("q")), captured(), Event::Token("x".into())]);
        let (s, fx) = reduce(s, trigger(Some("other")));
        assert!(matches!(fx[..], [Effect::CancelAsk, Effect::HideOverlay, Effect::Capture { .. }]));
        assert!(s.turns().is_empty(), "the unanswered question is replaced");
    }

    #[test]
    fn hotkey_on_a_visible_overlay_closes_it() {
        let (s, fx) = reduce(answered(), trigger(None));
        assert!(matches!(s, State::Dismissing { ref turns } if turns.len() == 2));
        assert!(matches!(fx[..], [Effect::FadeOut]));
    }

    #[test]
    fn a_new_trigger_continues_a_recent_conversation() {
        let now = Instant::now();
        let (s, _) = run(answered(), vec![Event::Key(Key::Escape), Event::FadedOut { now }]);
        let (s, _) = run(s, vec![Event::Trigger { question: Some("and what's on my screen now?".into()), now: now + Duration::from_secs(60) }, captured()]);
        assert!(matches!(&s, State::Asking { turns, .. } if turns.len() == 3), "{s:?}");
        // Only the newest user turn carries a screenshot.
        let shots = s.turns().iter().filter(|t| matches!(t, Turn::User { shot: Some(_), .. })).count();
        assert_eq!(shots, 1);
    }

    #[test]
    fn an_old_conversation_or_new_chat_starts_fresh() {
        let now = Instant::now();
        let (s, _) = run(answered(), vec![Event::Key(Key::Escape), Event::FadedOut { now }]);
        let (late, _) = run(s.clone(), vec![Event::Trigger { question: Some("hi".into()), now: now + FRESH_AFTER + Duration::from_secs(1) }, captured()]);
        assert!(matches!(&late, State::Asking { turns, .. } if turns.len() == 1));
        let (prompt, _) = run(s, vec![Event::Trigger { question: None, now }, captured()]);
        assert_eq!(prompt.turns().len(), 2);
        let (fresh, _) = reduce(prompt.clone(), Event::Key(Key::NewChat));
        assert!(fresh.turns().is_empty());
        let (fresh, _) = reduce(prompt, Event::NewChat);
        assert!(fresh.turns().is_empty());
    }

    #[test]
    fn capture_failure_is_shown_until_escape() {
        let (s, fx) = run(State::idle(), vec![trigger(None), Event::CaptureFailed("no screencopy".into())]);
        assert!(matches!(&s, State::Error { message, .. } if message == "no screencopy"));
        assert!(fx.iter().any(|e| matches!(e, Effect::ShowOverlay(_))));
        let (s, _) = reduce(s, Event::Key(Key::Escape));
        assert!(matches!(s, State::Dismissing { .. }));
    }

    #[test]
    fn ask_failure_while_streaming_is_an_error() {
        let (s, _) = run(State::idle(), vec![trigger(Some("q")), captured(), Event::Token("x".into()), Event::AskFailed("503".into())]);
        assert!(matches!(&s, State::Error { message, .. } if message == "503"));
    }

    #[test]
    fn keys_while_capturing_or_asking_are_ignored() {
        let (s, _) = reduce(State::idle(), trigger(None));
        let (s, fx) = reduce(s, Event::Key(Key::Char('a')));
        assert!(matches!(s, State::Capturing { .. }) && fx.is_empty());
        let (s, _) = run(State::idle(), vec![trigger(Some("q")), captured()]);
        let (s, fx) = reduce(s, Event::Key(Key::Char('a')));
        assert!(matches!(s, State::Asking { .. }) && fx.is_empty());
    }

    #[test]
    fn fail_from_anywhere_shows_the_error() {
        let (s, _) = run(State::idle(), vec![trigger(Some("q")), captured(), Event::Token("x".into())]);
        let (s, fx) = reduce(s, Event::Fail("bad press".into()));
        assert!(matches!(&s, State::Error { message, .. } if message == "bad press"));
        assert!(matches!(fx[..], [Effect::CancelAsk, Effect::ShowOverlay(Keyboard::OnDemand)]));
    }

    #[test]
    fn allow_once_hides_then_acts_then_reports_back() {
        let (s, fx) = reduce(permitting(), Event::Permit(Permit::Once));
        assert!(matches!(fx[..], [Effect::HideOverlay, Effect::Act(_)]), "the overlay is gone before input is sent");
        assert!(matches!(&s, State::Acting { task, .. } if task.steps == 1));
        let (s, fx) = reduce(s, Event::Acted(Ok(())));
        assert!(matches!(fx[..], [Effect::HideOverlay, Effect::Capture { selection: false }]));
        let (s, _) = reduce(s, captured());
        assert!(s.question().unwrap().starts_with("Done: Click at (10, 20)."));
        assert!(!s.asked().unwrap_or("").starts_with("Done: "), "the card never shows the report");
        assert!(matches!(s.turns().last(), Some(Turn::User { shot: Some(_), .. })), "after a GUI action the screen goes along");
        assert_eq!(s.task().unwrap().steps, 1);
        // The next planned step asks again: "once" covered one action.
        let (s, _) = run(s, vec![Event::Token("y".into()), Event::Done { action: Some(click()) }]);
        assert!(matches!(s, State::Permitting { .. }));
    }

    #[test]
    fn enter_allows_once() {
        let (s, _) = reduce(permitting(), Event::Key(Key::Enter));
        assert!(matches!(s, State::Acting { .. }));
    }

    #[test]
    fn allow_for_task_skips_the_card_until_the_task_ends() {
        let (s, _) = reduce(permitting(), Event::Permit(Permit::WholeTask));
        let (s, _) = run(s, vec![Event::Acted(Ok(())), captured(), Event::Token("y".into())]);
        let (s, fx) = reduce(s, Event::Done { action: Some(click()) });
        assert!(matches!(s, State::Acting { ref task, .. } if task.steps == 2));
        assert!(matches!(fx[..], [Effect::HideOverlay, Effect::Act(_)]));
        // The task ends with a reply without an action; a button later asks again.
        let (s, _) = run(s, vec![Event::Acted(Ok(())), captured(), Event::Token("z".into()), done()]);
        assert!(matches!(s, State::Showing { .. }));
        let (s, _) = reduce(s, Event::Requested(click()));
        assert!(matches!(s, State::Permitting { .. }));
    }

    #[test]
    fn deny_or_escape_stops_and_tells_the_model() {
        for answer in [Event::Permit(Permit::Deny), Event::Key(Key::Escape)] {
            let (s, fx) = reduce(permitting(), answer);
            assert!(!fx.iter().any(|e| matches!(e, Effect::Act(_))));
            assert!(matches!(s, State::Showing { .. }));
            assert_eq!(s.reply(), Some("x"), "the answer stays on screen");
            let (_, fx) = run(s, vec![Event::Key(Key::Char('k')), Event::Key(Key::Enter), captured()]);
            let Some(Effect::Ask { turns }) = fx.last() else { panic!("{fx:?}") };
            assert!(turns.iter().any(|t| matches!(t, Turn::User { text, .. } if text.contains("denied"))));
        }
    }

    #[test]
    fn escape_while_a_task_thinks_aborts_it() {
        let (s, _) = reduce(permitting(), Event::Permit(Permit::WholeTask));
        let (s, _) = run(s, vec![Event::Acted(Ok(())), captured()]);
        assert!(s.task().is_some());
        let (s, fx) = reduce(s, Event::Key(Key::Escape));
        assert!(matches!(s, State::Dismissing { .. }));
        assert!(matches!(fx[..], [Effect::CancelAsk, Effect::FadeOut]));
        let (s, _) = reduce(s, Event::Acted(Ok(())));
        assert!(matches!(s, State::Dismissing { .. }), "a late report does nothing");
    }

    #[test]
    fn a_task_stops_at_the_cap() {
        let mut s = permitting();
        s = reduce(s, Event::Permit(Permit::WholeTask)).0;
        for _ in 1..MAX_STEPS {
            s = run(s, vec![Event::Acted(Ok(())), captured(), Event::Token("y".into()), Event::Done { action: Some(click()) }]).0;
            assert!(matches!(s, State::Acting { .. }));
        }
        assert_eq!(s.task().unwrap().steps, MAX_STEPS);
        let (s, fx) = run(s, vec![Event::Acted(Ok(())), captured(), Event::Token("y".into()), Event::Done { action: Some(click()) }]);
        assert!(matches!(s, State::Showing { .. }));
        assert!(!fx.iter().any(|e| matches!(e, Effect::Act(_))));
    }

    #[test]
    fn a_failed_action_is_shown() {
        let (s, _) = run(permitting(), vec![Event::Permit(Permit::Once), Event::Acted(Err("no XTest".into()))]);
        assert!(matches!(&s, State::Error { message, .. } if message.contains("no XTest")));
    }

    fn run_cmd() -> PcAction {
        PcAction::Run { cmd: "ls".into(), cwd: None, why: None, password: None }
    }

    /// A reply that plans `run_command`, waiting on the permission card.
    fn permitting_cmd() -> State {
        let (s, _) = run(
            State::idle(),
            vec![trigger(Some("make me an animation")), captured(), Event::Token("x".into()), Event::Done { action: Some(run_cmd()) }],
        );
        assert!(matches!(s, State::Permitting { .. }));
        s
    }

    #[test]
    fn the_screen_heuristic() {
        for q in ["What am I looking at?", "explain this error", "where do I click to save", "what's on my screen", "Explain the selected text", "press that button"] {
            assert!(needs_screen(q), "{q}");
        }
        for q in ["what is the weather", "make me a bouncing ball animation", "design a login UI", "convert 5 usd to egp"] {
            assert!(!needs_screen(q), "{q}");
        }
        assert!(!needs_screen("what is the weather in Cairo"));
    }

    #[test]
    fn questions_are_text_only_by_default() {
        let (s, fx) = run(State::idle(), vec![trigger(Some("make me an animation")), captured()]);
        let Some(Effect::Ask { turns }) = fx.last() else { panic!("{fx:?}") };
        assert!(matches!(turns.last(), Some(Turn::User { shot: None, .. })));
        assert!(matches!(s, State::Asking { .. }));
        let (_, fx) = run(State::idle(), vec![trigger(Some("what is this error?")), captured()]);
        let Some(Effect::Ask { turns }) = fx.last() else { panic!("{fx:?}") };
        assert!(matches!(turns.last(), Some(Turn::User { shot: Some(_), .. })));
    }

    #[test]
    fn look_at_screen_captures_and_asks_again_with_the_shot() {
        let (s, fx) = run(
            State::idle(),
            vec![trigger(Some("help")), captured(), Event::Token("x".into()), Event::Done { action: Some(PcAction::LookAtScreen) }],
        );
        assert!(matches!(s, State::Capturing { then: AfterCapture::Look(_), .. }), "no permission card: {s:?}");
        assert!(matches!(fx[fx.len() - 2..], [Effect::HideOverlay, Effect::Capture { selection: false }]));
        let (s, fx) = reduce(s, captured());
        let Some(Effect::Ask { turns }) = fx.last() else { panic!("{fx:?}") };
        assert!(matches!(turns.last(), Some(Turn::User { shot: Some(_), .. })));
        assert_eq!(s.task().unwrap().doing, "Looking at your screen…");
    }

    #[test]
    fn a_command_asks_permission_runs_and_reports_text_only() {
        let (s, fx) = reduce(permitting_cmd(), Event::Permit(Permit::Once));
        assert!(matches!(s, State::Running { .. }) && s.on_screen());
        assert!(matches!(fx[..], [Effect::ShowOverlay(Keyboard::OnDemand), Effect::Run(_)]), "{fx:?}");
        let (s, fx) = reduce(s, Event::Ran("Ran: ls\nexit 0\nindex.html".into()));
        assert!(matches!(s, State::Asking { .. }));
        assert!(!fx.iter().any(|e| matches!(e, Effect::Capture { .. } | Effect::HideOverlay)));
        let Some(Effect::Ask { turns }) = fx.last() else { panic!("{fx:?}") };
        assert!(matches!(turns.last(), Some(Turn::User { text, shot: None, .. }) if text.starts_with("Ran: ls\nexit 0\nindex.html")));
        assert!(!s.asked().unwrap_or("").starts_with("Ran: "), "the card shows the question, not the command output");
        // "Once" covered one command.
        let (s, _) = run(s, vec![Event::Token("y".into()), Event::Done { action: Some(run_cmd()) }]);
        assert!(matches!(s, State::Permitting { .. }));
    }

    #[test]
    fn a_command_can_be_denied_or_allowed_for_the_task() {
        let (s, fx) = reduce(permitting_cmd(), Event::Permit(Permit::Deny));
        assert!(matches!(s, State::Showing { .. }) && !fx.iter().any(|e| matches!(e, Effect::Run(_))));
        assert!(matches!(s.turns().last(), Some(Turn::User { text, .. }) if text.contains("denied")));
        let (s, _) = reduce(permitting_cmd(), Event::Permit(Permit::WholeTask));
        let (s, fx) = run(s, vec![Event::Ran("Ran: ls\nexit 0\n".into()), Event::Token("y".into()), Event::Done { action: Some(run_cmd()) }]);
        assert!(matches!(s, State::Running { ref task, .. } if task.steps == 2));
        assert!(matches!(fx.last(), Some(Effect::Run(_))));
    }

    #[test]
    fn escape_kills_a_running_command() {
        let (s, _) = reduce(permitting_cmd(), Event::Permit(Permit::Once));
        let (s, fx) = reduce(s, Event::Key(Key::Escape));
        assert!(matches!(s, State::Dismissing { .. }));
        assert!(matches!(fx[..], [Effect::KillRun, Effect::FadeOut]));
        let (s, fx) = reduce(s, Event::Ran("late".into()));
        assert!(matches!(s, State::Dismissing { .. }) && fx.is_empty());
    }

    #[test]
    fn commands_count_toward_the_step_cap() {
        let mut s = reduce(permitting_cmd(), Event::Permit(Permit::WholeTask)).0;
        for _ in 1..MAX_STEPS {
            s = run(s, vec![Event::Ran("r".into()), Event::Token("y".into()), Event::Done { action: Some(run_cmd()) }]).0;
            assert!(matches!(s, State::Running { .. }));
        }
        let (s, fx) = run(s, vec![Event::Ran("r".into()), Event::Token("y".into()), Event::Done { action: Some(run_cmd()) }]);
        assert!(matches!(s, State::Showing { .. }) && !fx.iter().any(|e| matches!(e, Effect::Run(_))));
    }

    /// Invariant: only states that draw something ask for the overlay, every
    /// capture and every action is preceded by hiding it.
    #[test]
    fn every_capture_and_action_follows_a_hide() {
        let scripts = vec![
            vec![trigger(Some("q")), captured(), Event::Token("x".into()), done(), Event::Pressed { message: "m".into() }],
            vec![
                trigger(None),
                captured(),
                Event::Key(Key::Char('a')),
                Event::Key(Key::Enter),
                Event::Token("x".into()),
                done(),
                Event::Key(Key::Char('b')),
                Event::Key(Key::Enter),
            ],
            vec![
                trigger(Some("q")),
                captured(),
                Event::Token("x".into()),
                Event::Done { action: Some(click()) },
                Event::Permit(Permit::WholeTask),
                Event::Acted(Ok(())),
                captured(),
                Event::Token("x".into()),
                Event::Done { action: Some(click()) },
                Event::Acted(Ok(())),
            ],
        ];
        for script in scripts {
            let mut s = State::idle();
            for e in script.clone() {
                let shown = s.on_screen();
                let (next, fx) = reduce(s, e);
                if shown && !next.on_screen() {
                    assert!(fx.iter().any(|f| matches!(f, Effect::HideOverlay)), "{fx:?}");
                }
                if !shown && next.on_screen() {
                    assert!(fx.iter().any(|f| matches!(f, Effect::ShowOverlay(_))), "{fx:?}");
                }
                s = next;
            }
            let (_, fx) = run(State::idle(), script);
            for (i, e) in fx.iter().enumerate() {
                if matches!(e, Effect::Capture { .. } | Effect::Act(_)) {
                    assert!(i > 0 && matches!(fx[i - 1], Effect::HideOverlay), "{fx:?}");
                }
            }
        }
    }

    #[test]
    fn prompt_copy_cut_and_paste_ask_the_daemon() {
        let s = State::Interacting { turns: vec![], shot: None, input: TextInput::new("hello"), selection: None };
        let (s, fx) = reduce(s, Event::Key(Key::Copy));
        assert!(fx.is_empty(), "nothing selected, nothing copied");
        let (s, _) = reduce(s, Event::Key(Key::Edit(Edit::SelectAll)));
        let (s, fx) = reduce(s, Event::Key(Key::Cut));
        assert!(matches!(&fx[..], [Effect::Copy(t)] if t == "hello"));
        assert!(matches!(&s, State::Interacting { input, .. } if input.is_empty()));
        let (s, fx) = reduce(s, Event::Key(Key::Paste));
        assert!(matches!(fx[..], [Effect::Paste]));
        let (s, _) = reduce(s, Event::Key(Key::Edit(Edit::Insert("مرحبا".into()))));
        assert!(matches!(&s, State::Interacting { input, .. } if input.text() == "مرحبا"));
    }
}
