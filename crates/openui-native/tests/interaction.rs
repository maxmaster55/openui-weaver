//! Pointer, keyboard and streaming behaviour of a live Surface.

use openui_lang::parser::{parse, StreamParser};
use openui_lang::value::Value;
use openui_native::{library, Focus, Hit, Key, NoTools, Surface};

fn surface(src: &str, animate: bool) -> Surface {
    Surface::new(library(), parse(src, library()), 480.0, Box::new(NoTools), animate).expect("Inter is installed")
}

fn centre(s: &Surface, pick: impl Fn(&Hit) -> bool) -> (f64, f64) {
    let (_, r) = s.hits().into_iter().find(|(h, _)| pick(h)).expect("hit region present");
    (r.x + r.width / 2.0, r.y + r.height / 2.0)
}

#[test]
fn button_without_action_continues_the_conversation_with_its_label() {
    let mut s = surface(r#"root = Stack([Button("Ship it")])"#, false);
    let (x, y) = centre(&s, |h| matches!(h, Hit::Button { .. }));
    let events = s.press(x, y);
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].kind, "continue_conversation");
    assert_eq!(events[0].message, "Ship it");
    assert!(s.press(-5.0, -5.0).is_empty(), "a press on nothing raises nothing");
}

#[test]
fn typing_writes_the_bound_state_and_form_buttons_carry_it() {
    let src = r#"$q = ""
root = Stack([Form("f", Buttons([Button("Go")]), [FormControl("Query", Input("query", "Search", "text", null, $q))]), TextContent("You typed: " + $q)])"#;
    let mut s = surface(src, false);
    let (x, y) = centre(&s, |h| matches!(h, Hit::Edit(_)));
    s.press(x, y);
    assert!(matches!(s.focus(), Focus::Editing { .. }));
    for c in "rust".chars() {
        s.key(Key::Char(c));
    }
    s.key(Key::Backspace);
    assert_eq!(s.runtime().get("$q"), Value::Str("rus".into()));
    let text = format!("{:?}", s.runtime().tree());
    assert!(text.contains("You typed: rus"), "derived text follows the store: {text}");
    s.key(Key::Enter);
    assert_eq!(s.focus(), &Focus::Idle);
    let (x, y) = centre(&s, |h| matches!(h, Hit::Button { .. }));
    let events = s.press(x, y);
    assert_eq!(events[0].form_name.as_deref(), Some("f"));
}

#[test]
fn select_opens_and_chooses() {
    let mut s = surface(r#"root = Stack([Select("plan", [SelectItem("free", "Free"), SelectItem("pro", "Pro")])])"#, false);
    let closed = s.height();
    let (x, y) = centre(&s, |h| matches!(h, Hit::OpenSelect(_)));
    s.press(x, y);
    assert!(matches!(s.focus(), Focus::Choosing { .. }));
    assert!(s.height() > closed, "the option list takes space");
    let (x, y) = centre(&s, |h| matches!(h, Hit::Choose { value, .. } if value == "pro"));
    s.press(x, y);
    assert_eq!(s.focus(), &Focus::Idle);
    assert_eq!(s.runtime().get("plan").get("value"), Some(&Value::Str("pro".into())));
}

#[test]
fn toggles_flip_from_their_default_and_sliders_snap_to_step() {
    let src = r#"root = Stack([SwitchGroup("sync", [SwitchItem("Auto", "", "auto", true)]), Slider("vol", "discrete", 0, 10, 2, [4], "Volume")])"#;
    let mut s = surface(src, false);
    let (x, y) = centre(&s, |h| matches!(h, Hit::Toggle { .. }));
    s.press(x, y);
    assert_eq!(s.runtime().get("sync").get("value").and_then(|v| v.get("auto")), Some(&Value::Bool(false)));
    let (_, r) = s.hits().into_iter().find(|(h, _)| matches!(h, Hit::Slide { .. })).expect("slider");
    s.press(r.x + r.width - 1.0, r.y + r.height / 2.0);
    assert_eq!(s.runtime().get("vol").get("value"), Some(&Value::Arr(vec![Value::Num(10.0)])));
    s.press(r.x + r.width * 0.33, r.y + r.height / 2.0);
    assert_eq!(s.runtime().get("vol").get("value"), Some(&Value::Arr(vec![Value::Num(4.0)])));
}

#[test]
fn tabs_switch_content() {
    let mut s = surface(r#"root = Stack([Tabs([TabItem("a", "A", [TextContent("first")]), TabItem("b", "B", [TextContent("second"), TextContent("more")])])])"#, false);
    let before = s.height();
    let (x, y) = centre(&s, |h| matches!(h, Hit::Tab { value, .. } if value == "b"));
    s.press(x, y);
    assert!(s.height() > before, "tab b has two paragraphs");
}

#[test]
fn streamed_statements_reveal_and_numbers_count_up_without_overshoot() {
    let reply = "root = Stack([t, c])\nt = Table([Col(\"n\", [100], \"number\")])\nc = BarChart([\"a\"], [Series(\"s\", [50])])\n";
    let mut p = StreamParser::new(library());
    let mut s = Surface::new(library(), p.push(&reply[..20], false), 480.0, Box::new(NoTools), true).expect("Inter");
    s.update(p.push(&reply[20..], true));
    let dt = 1.0 / 60.0;
    let mut last = 0.0;
    let mut t = 0.0;
    let mut arrived = None;
    while s.advance(dt) {
        t += dt;
        let v = s.number("Table/0/0").expect("the table cell counts up");
        if v >= 99.0 && arrived.is_none() {
            arrived = Some(t);
        }
        assert!(v <= 100.0 + 1e-6, "critically damped: no overshoot ({v})");
        assert!(v + 1e-9 >= last, "monotonic count-up");
        last = v;
        assert!(t < 2.0, "springs settle");
    }
    let arrived = arrived.expect("reaches its target");
    assert!((0.5..=0.95).contains(&arrived), "count-up lands in 600-900 ms, took {arrived:.2}s");
    assert_eq!(s.number("Table/0/0"), Some(100.0));
}

#[test]
fn every_component_in_the_table_is_drawn_not_reported_unsupported() {
    for c in openui_native::library::COMPONENTS {
        let frag = match c.name {
            // Item types only appear inside their parents; their parents' goldens cover them.
            "StepsItem" | "TabItem" | "FormControl" | "SelectItem" | "CheckBoxItem" | "RadioItem" | "SwitchItem" | "Series" | "Col" | "AccordionItem" | "ListItem" | "ChipItem" | "OptionCard" => continue,
            // Canvas shapes appear inside a Canvas, in the canvas case.
            "Rect" | "Circle" | "Line" | "Path" | "TextAt" | "Arc" => continue,
            _ => c.name,
        };
        let src = std::fs::read_dir(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/cases"))
            .expect("cases")
            .map(|e| std::fs::read_to_string(e.expect("entry").path()).expect("case"))
            .any(|text| text.contains(&format!("{frag}(")));
        assert!(src, "no golden case draws {frag}");
    }
}

#[test]
fn a_reply_calling_an_unknown_tool_still_renders() {
    let mut s = surface("root = Stack([TextContent(\"Rows\")])\nrows = Query(\"list_rows\", {}, [])\n", false);
    assert!(s.raster().expect("renders").width() > 0);
}

fn clean(src: &str) {
    let result = parse(src, library());
    assert!(result.errors.is_empty(), "parse errors: {:?}", result.errors);
    assert!(result.unresolved.is_empty() && !result.incomplete, "unresolved: {:?}", result.unresolved);
}

/// The sign-up example from https://www.openui.com/docs/openui-lang/syntax,
/// verbatim: it parses clean, renders, and its buttons reach the assistant.
#[test]
fn docs_sign_up_example_parses_renders_and_submits() {
    let src = r#"root = Stack([title, form])
title = TextContent("Sign up", "large-heavy")
form = Form("signup", actions, [nameField, emailField])
nameField = FormControl("Name", Input("name", "Your name", "text", {required: true}))
emailField = FormControl("Email", Input("email", "you@example.com", "email", {required: true, email: true}))
actions = Buttons([submitBtn, cancelBtn], "row")
submitBtn = Button("Submit", @ToAssistant("Sign me up"), "primary")
cancelBtn = Button("Cancel", @ToAssistant("Cancel sign up"), "secondary")"#;
    clean(src);
    let mut s = surface(src, false);
    assert!(s.height() > 100.0);
    let pm = s.raster().expect("renders");
    assert!(pm.width() > 0 && pm.height() > 0);
    let edits = s.hits().into_iter().filter(|(h, _)| matches!(h, Hit::Edit(_))).count();
    assert_eq!(edits, 2, "both inputs are editable");
    let (x, y) = centre(&s, |h| matches!(h, Hit::Button { .. }));
    let events = s.press(x, y);
    assert_eq!(events[0].message, "Sign me up");
    assert_eq!(events[0].form_name.as_deref(), Some("signup"));
}

/// react-ui's Card takes Stack's flex props: a row Card puts children side by side.
#[test]
fn card_takes_stack_flex_props() {
    let row_src = r#"root = Card([TextContent("a"), TextContent("b"), TextContent("c")], "card", "row", "l", "center", "between", false)"#;
    clean(row_src);
    let col = surface(r#"root = Card([TextContent("a"), TextContent("b"), TextContent("c")])"#, false);
    let row = surface(row_src, false);
    assert!(row.height() < col.height(), "a row is shorter than a column: {} vs {}", row.height(), col.height());
}

#[test]
fn select_takes_a_size_after_value() {
    clean(r#"root = Stack([Select("plan", [SelectItem("free", "Free")], "Pick one", null, null, "large")])"#);
    clean(r#"root = Stack([Icon("house", "home", 20), TagBlock([Tag("a")], "lg"), Callout("info", "T", "D", true)])"#);
}

const DIAL: &str = r#"$r = 20
root = Stack([Slider("r", "continuous", 10, 60, 1, null, "Radius", null, $r), Toggle("ring", "Ring", $ring), Canvas([Circle(50, 50, $r, "accent"), TextAt(50, 95, "r=" + $r)], 100, 100)])"#;

fn circle_r(s: &Surface) -> String {
    let text = format!("{:?}", s.runtime().tree());
    let i = text.find("type_name: \"Circle\"").expect("a circle");
    let r = &text[i..];
    let r = &r[r.find("(\"r\", Num(").expect("r prop") + 10..];
    r[..r.find(')').expect("close")].to_string()
}

#[test]
fn canvas_props_evaluate_over_vars() {
    let result = parse(DIAL, library());
    assert!(result.errors.is_empty(), "{:?}", result.errors);
    let s = surface(DIAL, false);
    assert_eq!(circle_r(&s), "20.0");
    assert!(format!("{:?}", s.runtime().tree()).contains("r=20"));
    assert!(!s.animated(), "no $t: nothing ticks");
}

#[test]
fn dragging_a_slider_updates_its_var_and_the_canvas_live() {
    let mut s = surface(DIAL, false);
    let (_, track) = s.hits().into_iter().find(|(h, _)| matches!(h, Hit::Slide { .. })).expect("slider");
    s.press(track.x + 1.0, track.y + track.height / 2.0);
    assert_eq!(s.runtime().get("$r"), Value::Num(10.0), "a number $var stays a number");
    assert!(s.drag(track.x + track.width, 0.0), "dragging to the end changes it");
    assert_eq!(s.runtime().get("$r"), Value::Num(60.0));
    assert_eq!(circle_r(&s), "60.0");
    assert!(!s.drag(track.x + track.width + 50.0, 0.0), "clamped: no change, no redraw");
    s.release();
    assert!(!s.drag(track.x, 0.0), "released: moving does nothing");
    assert_eq!(s.state(), vec![("$r".to_string(), Value::Num(10.0)), ("$r".to_string(), Value::Num(60.0))]);
    let (x, y) = centre(&s, |h| matches!(h, Hit::Toggle { .. }));
    s.press(x, y);
    assert_eq!(s.runtime().get("$ring"), Value::Bool(true));
    s.press(x, y);
    assert_eq!(s.runtime().get("$ring"), Value::Bool(false));
}

#[test]
fn only_t_keeps_frames_coming() {
    let mut idle = surface(DIAL, true);
    idle.settle();
    assert!(!idle.advance(0.016), "static: no redraws");
    let spin = r#"root = Stack([Canvas([Arc(50, 50, 40, 0, $t * 90, "accent", 6)], 100, 100)])"#;
    let mut s = surface(spin, true);
    assert!(s.animated());
    s.settle();
    assert!(s.advance(0.5), "$t: every frame redraws");
    assert!(s.advance(0.5));
    assert_eq!(s.runtime().get("$t"), Value::Num(1.0));
    assert!(format!("{:?}", s.runtime().tree()).contains("Num(90.0)"));
}
