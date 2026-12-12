//! The components openui-native draws, with react-ui's prop order
//! (`packages/react-ui/src/genui-lib/*/schema.ts`). One table feeds the
//! openui-lang `Library` (positional arguments → props, `$binding` props), the
//! renderer's coverage check and the model prompt, so they cannot drift apart.

use std::sync::OnceLock;

use openui_lang::library::Library;
use serde_json::{json, Map, Value as Json};

#[derive(Clone, Copy, Debug)]
pub enum Ty {
    Str,
    Num,
    Bool,
    Any,
    Obj,
    /// An array, written in the prompt as `<item>[]`.
    List(&'static str),
    Enum(&'static [&'static str]),
    Action,
    /// A two-way `$binding<…>` prop.
    Bind(&'static str),
    /// One component (`CardHeader`, `Buttons`, …).
    Ref(&'static str),
}

#[derive(Clone, Copy, Debug)]
pub struct Param {
    pub name: &'static str,
    pub ty: Ty,
    pub required: bool,
}

#[derive(Clone, Copy, Debug)]
pub struct Component {
    pub name: &'static str,
    pub params: &'static [Param],
    pub description: &'static str,
}

const fn req(name: &'static str, ty: Ty) -> Param {
    Param { name, ty, required: true }
}
const fn opt(name: &'static str, ty: Ty) -> Param {
    Param { name, ty, required: false }
}

const CONTENT: &str = "(CardHeader | TextContent | MarkDownRenderer | Callout | TextCallout | CodeBlock | InlineHeader | Steps | Accordion | ListBlock | Buttons | Button | IconButton | Stack | Table | Tabs | Form | BarChart | LineChart | AreaChart | HorizontalBarChart | PieChart | RadialChart | SingleStackedBarChart | Image | ImageBlock | ImageGallery | ImageText | ImageTextLarge | Separator | Tag | TagBlock | Icon | Label | Text | BoldText | IconText | MetricIndicatorInline | MetricIndicatorWithStrikethrough | Canvas | Slider | Toggle)";
const SIZES: Ty = Ty::Enum(&["small", "default", "large", "small-heavy", "large-heavy"]);
/// Canvas primitives. Colours: a CSS colour or a token (accent, text, muted, surface, chart1..chart6).
const SHAPES: &str = "(Rect | Circle | Line | Path | TextAt | Arc)";
const RULES: Param = opt("rules", Ty::Obj);

pub const COMPONENTS: &[Component] = &[
    Component {
        name: "Card",
        // react-ui: CardSchema.merge(FlexPropsSchema), laid out like a Stack.
        params: &[
            req("children", Ty::List(CONTENT)),
            opt("variant", Ty::Enum(&["card", "sunk", "clear"])),
            opt("direction", Ty::Enum(&["row", "column"])),
            opt("gap", Ty::Enum(&["none", "xs", "s", "m", "l", "xl", "2xl"])),
            opt("align", Ty::Enum(&["start", "center", "end", "stretch", "baseline"])),
            opt("justify", Ty::Enum(&["start", "center", "end", "between", "around", "evenly"])),
            opt("wrap", Ty::Bool),
        ],
        description: "A surface that groups content",
    },
    Component {
        name: "CardHeader",
        params: &[opt("title", Ty::Str), opt("subtitle", Ty::Str)],
        description: "A title and subtitle",
    },
    Component {
        name: "TextContent",
        params: &[req("text", Ty::Str), opt("size", SIZES)],
        description: "A paragraph",
    },
    Component {
        name: "Callout",
        params: &[
            req("variant", Ty::Enum(&["info", "warning", "error", "success", "neutral"])),
            req("title", Ty::Str),
            req("description", Ty::Str),
            opt("visible", Ty::Bind("boolean")),
        ],
        description: "A highlighted message",
    },
    Component {
        name: "Steps",
        params: &[req("items", Ty::List("StepsItem"))],
        description: "Numbered steps",
    },
    Component {
        name: "StepsItem",
        params: &[req("title", Ty::Str), req("details", Ty::Str)],
        description: "One step",
    },
    Component {
        name: "Buttons",
        params: &[req("buttons", Ty::List("Button")), opt("direction", Ty::Enum(&["row", "column"]))],
        description: "A group of buttons",
    },
    Component {
        name: "Button",
        params: &[
            req("label", Ty::Str),
            opt("action", Ty::Action),
            opt("variant", Ty::Enum(&["primary", "secondary", "tertiary"])),
            opt("type", Ty::Enum(&["normal", "destructive"])),
            opt("size", Ty::Enum(&["extra-small", "small", "medium", "large"])),
        ],
        description: "A clickable button; without an action it sends its label to the assistant",
    },
    Component {
        name: "Stack",
        params: &[
            req("children", Ty::List("any")),
            opt("direction", Ty::Enum(&["row", "column"])),
            opt("gap", Ty::Enum(&["none", "xs", "s", "m", "l", "xl", "2xl"])),
            opt("align", Ty::Enum(&["start", "center", "end", "stretch", "baseline"])),
            opt("justify", Ty::Enum(&["start", "center", "end", "between", "around", "evenly"])),
            opt("wrap", Ty::Bool),
        ],
        description: "Lays out children in a column or a row",
    },
    Component {
        name: "Table",
        params: &[req("columns", Ty::List("Col"))],
        description: "A table built from columns",
    },
    Component {
        name: "Col",
        params: &[req("label", Ty::Str), opt("data", Ty::Any), opt("type", Ty::Enum(&["string", "number", "action"]))],
        description: "One table column: a header and its cell values",
    },
    Component {
        name: "Tabs",
        params: &[req("items", Ty::List("TabItem"))],
        description: "Tabbed panels",
    },
    Component {
        name: "TabItem",
        params: &[req("value", Ty::Str), req("trigger", Ty::Str), req("content", Ty::List(CONTENT))],
        description: "One tab: its trigger label and content",
    },
    Component {
        name: "Form",
        params: &[req("name", Ty::Str), opt("buttons", Ty::Ref("Buttons")), opt("fields", Ty::List("FormControl"))],
        description: "Fields whose values travel with the form's button actions",
    },
    Component {
        name: "FormControl",
        params: &[
            req("label", Ty::Str),
            req("input", Ty::Ref("Input | TextArea | Select | CheckBoxGroup | RadioGroup | SwitchGroup | Slider")),
            opt("hint", Ty::Str),
        ],
        description: "A labelled form field",
    },
    Component {
        name: "Input",
        params: &[
            req("name", Ty::Str),
            opt("placeholder", Ty::Str),
            opt("type", Ty::Enum(&["text", "email", "password", "number", "url"])),
            RULES,
            opt("value", Ty::Bind("string")),
        ],
        description: "A one-line text field",
    },
    Component {
        name: "TextArea",
        params: &[req("name", Ty::Str), opt("placeholder", Ty::Str), opt("rows", Ty::Num), RULES, opt("value", Ty::Bind("string"))],
        description: "A multi-line text field",
    },
    Component {
        name: "Select",
        params: &[
            req("name", Ty::Str),
            req("items", Ty::List("SelectItem")),
            opt("placeholder", Ty::Str),
            RULES,
            opt("value", Ty::Bind("string")),
            opt("size", Ty::Enum(&["small", "medium", "large"])),
        ],
        description: "A dropdown",
    },
    Component {
        name: "SelectItem",
        params: &[req("value", Ty::Str), req("label", Ty::Str)],
        description: "One dropdown option",
    },
    Component {
        name: "CheckBoxGroup",
        params: &[req("name", Ty::Str), req("items", Ty::List("CheckBoxItem")), RULES, opt("value", Ty::Bind("{[name]: boolean}"))],
        description: "Checkboxes",
    },
    Component {
        name: "CheckBoxItem",
        params: &[req("label", Ty::Str), req("description", Ty::Str), req("name", Ty::Str), opt("defaultChecked", Ty::Bool)],
        description: "One checkbox",
    },
    Component {
        name: "RadioGroup",
        params: &[
            req("name", Ty::Str),
            req("items", Ty::List("RadioItem")),
            opt("defaultValue", Ty::Str),
            RULES,
            opt("value", Ty::Bind("string")),
        ],
        description: "Pick one option",
    },
    Component {
        name: "RadioItem",
        params: &[req("label", Ty::Str), req("description", Ty::Str), req("value", Ty::Str)],
        description: "One radio option",
    },
    Component {
        name: "SwitchGroup",
        params: &[
            req("name", Ty::Str),
            req("items", Ty::List("SwitchItem")),
            opt("variant", Ty::Enum(&["clear", "card", "sunk"])),
            opt("value", Ty::Bind("{[name]: boolean}")),
        ],
        description: "On/off switches",
    },
    Component {
        name: "SwitchItem",
        params: &[opt("label", Ty::Str), opt("description", Ty::Str), req("name", Ty::Str), opt("defaultChecked", Ty::Bool)],
        description: "One switch",
    },
    Component {
        name: "Slider",
        params: &[
            req("name", Ty::Str),
            req("variant", Ty::Enum(&["continuous", "discrete"])),
            req("min", Ty::Num),
            req("max", Ty::Num),
            opt("step", Ty::Num),
            opt("defaultValue", Ty::List("number")),
            opt("label", Ty::Str),
            RULES,
            opt("value", Ty::Bind("number[]")),
        ],
        description: "A range slider",
    },
    Component {
        name: "Toggle",
        params: &[req("name", Ty::Str), req("label", Ty::Str), opt("value", Ty::Bind("boolean"))],
        description: "One on/off switch; bind it to a $var",
    },
    Component {
        name: "Canvas",
        params: &[
            req("shapes", Ty::List(SHAPES)),
            req("width", Ty::Num),
            req("height", Ty::Num),
        ],
        description: "A drawing scaled to fit; shape props may use $vars and $t (seconds since shown) to animate; math: @Sin(x), @Cos(x) in radians, e.g. y = 50 + 30 * @Sin(x / 20 - $t * 3)",
    },
    Component {
        name: "Rect",
        params: &[req("x", Ty::Num), req("y", Ty::Num), req("w", Ty::Num), req("h", Ty::Num), opt("fill", Ty::Str), opt("radius", Ty::Num)],
        description: "Canvas rectangle",
    },
    Component {
        name: "Circle",
        params: &[req("cx", Ty::Num), req("cy", Ty::Num), req("r", Ty::Num), opt("fill", Ty::Str)],
        description: "Canvas circle",
    },
    Component {
        name: "Line",
        params: &[req("x1", Ty::Num), req("y1", Ty::Num), req("x2", Ty::Num), req("y2", Ty::Num), opt("stroke", Ty::Str), opt("width", Ty::Num)],
        description: "Canvas line, round caps",
    },
    Component {
        name: "Path",
        params: &[req("d", Ty::Str), opt("fill", Ty::Str), opt("stroke", Ty::Str), opt("width", Ty::Num)],
        description: "Canvas SVG path data",
    },
    Component {
        name: "TextAt",
        params: &[req("x", Ty::Num), req("y", Ty::Num), req("text", Ty::Str), opt("size", Ty::Num), opt("fill", Ty::Str)],
        description: "Canvas text, centred on x, baseline at y",
    },
    Component {
        name: "Arc",
        params: &[
            req("cx", Ty::Num),
            req("cy", Ty::Num),
            req("r", Ty::Num),
            req("start", Ty::Num),
            req("end", Ty::Num),
            opt("stroke", Ty::Str),
            opt("width", Ty::Num),
        ],
        description: "Canvas arc; degrees clockwise from 12 o'clock",
    },
    Component {
        name: "BarChart",
        params: &[
            req("labels", Ty::List("string")),
            req("series", Ty::List("Series")),
            opt("variant", Ty::Enum(&["grouped", "stacked"])),
            opt("xLabel", Ty::Str),
            opt("yLabel", Ty::Str),
            opt("height", Ty::Num),
        ],
        description: "Vertical bars",
    },
    Component {
        name: "LineChart",
        params: &[
            req("labels", Ty::List("string")),
            req("series", Ty::List("Series")),
            opt("variant", Ty::Enum(&["linear", "natural", "step"])),
            opt("xLabel", Ty::Str),
            opt("yLabel", Ty::Str),
            opt("height", Ty::Num),
        ],
        description: "Lines over categories",
    },
    Component {
        name: "Series",
        params: &[req("category", Ty::Str), req("values", Ty::List("number"))],
        description: "One named data series",
    },
    Component {
        name: "PieChart",
        params: &[
            req("labels", Ty::List("string")),
            req("values", Ty::List("number")),
            opt("variant", Ty::Enum(&["pie", "donut"])),
            opt("appearance", Ty::Enum(&["circular", "semiCircular"])),
        ],
        description: "Parts of a whole",
    },
    Component {
        name: "Image",
        params: &[req("alt", Ty::Str), opt("src", Ty::Str)],
        description: "An image",
    },
    Component {
        name: "Separator",
        params: &[opt("orientation", Ty::Enum(&["horizontal", "vertical"])), opt("decorative", Ty::Bool)],
        description: "A divider line",
    },
    Component {
        name: "Tag",
        params: &[
            req("text", Ty::Str),
            opt("icon", Ty::Ref("Icon")),
            opt("size", Ty::Enum(&["sm", "md", "lg"])),
            opt("variant", Ty::Enum(&["neutral", "info", "success", "warning", "danger"])),
        ],
        description: "A small label",
    },
    Component {
        name: "TagBlock",
        params: &[req("tags", Ty::List("Tag")), opt("size", Ty::Enum(&["sm", "md", "lg"]))],
        description: "A wrapping row of tags",
    },
    Component {
        name: "Icon",
        // react-ui: (name, category?); `size` in px is ours, after them.
        params: &[req("name", Ty::Str), opt("category", Ty::Str), opt("size", Ty::Num)],
        description: "A Lucide icon by name",
    },
    Component {
        name: "MarkDownRenderer",
        params: &[req("textMarkdown", Ty::Str), opt("variant", Ty::Enum(&["clear", "card", "sunk"]))],
        description: "Markdown text: headings, lists, bold, code",
    },
    Component {
        name: "TextCallout",
        params: &[
            opt("variant", Ty::Enum(&["neutral", "info", "warning", "success", "danger"])),
            opt("title", Ty::Str),
            opt("description", Ty::Str),
        ],
        description: "A tinted text note",
    },
    Component {
        name: "CodeBlock",
        params: &[req("language", Ty::Str), req("codeString", Ty::Str)],
        description: "A block of code",
    },
    Component {
        name: "InlineHeader",
        params: &[req("heading", Ty::Str), opt("description", Ty::Str)],
        description: "A section heading with an optional description",
    },
    Component {
        name: "Label",
        params: &[req("text", Ty::Str)],
        description: "A short label",
    },
    Component {
        name: "Accordion",
        params: &[req("items", Ty::List("AccordionItem"))],
        description: "Collapsible sections",
    },
    Component {
        name: "AccordionItem",
        params: &[req("value", Ty::Str), req("trigger", Ty::Str), req("content", Ty::List(CONTENT))],
        description: "One collapsible section",
    },
    Component {
        name: "ListBlock",
        params: &[
            req("items", Ty::List("ListItem")),
            opt("variant", Ty::Enum(&["number", "image"])),
            opt("size", Ty::Enum(&["default", "small"])),
        ],
        description: "A list of items with number or image indicators",
    },
    Component {
        name: "ListItem",
        params: &[
            req("title", Ty::Str),
            opt("subtitle", Ty::Str),
            opt("image", Ty::Obj),
            opt("actionLabel", Ty::Str),
            opt("action", Ty::Action),
        ],
        description: "Item in a ListBlock; clickable when it has an action",
    },
    Component {
        name: "IconButton",
        params: &[
            req("name", Ty::Str),
            req("icon", Ty::Ref("Icon")),
            opt("action", Ty::Action),
            opt("variant", Ty::Enum(&["primary", "secondary", "tertiary"])),
            opt("size", Ty::Enum(&["extra-small", "small", "medium", "large"])),
            opt("shape", Ty::Enum(&["square", "circle"])),
        ],
        description: "A button showing only an icon",
    },
    Component {
        name: "Text",
        params: &[
            opt("variant", Ty::Enum(&["text", "number"])),
            req("value", Ty::Str),
            opt("subtext", Ty::Str),
            opt("subtextVariant", Ty::Enum(&["text", "number", "metric"])),
            opt("size", Ty::Enum(&["xs", "sm", "md", "lg"])),
        ],
        description: "A value with optional subtext",
    },
    Component {
        name: "BoldText",
        params: &[
            opt("variant", Ty::Enum(&["text", "number"])),
            req("value", Ty::Str),
            opt("subtext", Ty::Str),
            opt("subtextVariant", Ty::Enum(&["text", "number", "metric"])),
            opt("size", Ty::Enum(&["xs", "sm", "md", "lg"])),
        ],
        description: "A bold value with optional subtext",
    },
    Component {
        name: "IconText",
        params: &[
            req("icon", Ty::Ref("Icon")),
            opt("iconVariant", Ty::Enum(&["neutral", "info", "success", "warning", "danger", "inverted", "filled", "soft"])),
            opt("iconSize", Ty::Enum(&["xs", "s", "m", "l", "xl", "sm", "md", "lg"])),
            req("title", Ty::Str),
            opt("subtitle", Ty::Str),
            opt("bold", Ty::Bool),
            opt("layout", Ty::Enum(&["horizontal", "vertical"])),
        ],
        description: "An icon beside a title and subtitle",
    },
    Component {
        name: "MetricIndicatorInline",
        params: &[req("value", Ty::Str), opt("subtext", Ty::Str), opt("trend", Ty::Obj)],
        description: "A metric with an up/down trend: trend is {direction: \"up\" | \"down\", value: number}",
    },
    Component {
        name: "MetricIndicatorWithStrikethrough",
        params: &[req("value", Ty::Str), opt("subtext", Ty::Str), opt("previousValue", Ty::Str), opt("trend", Ty::Obj)],
        description: "A metric with its struck-through previous value and a trend",
    },
    Component {
        name: "AreaChart",
        params: &[
            req("labels", Ty::List("string")),
            req("series", Ty::List("Series")),
            opt("variant", Ty::Enum(&["linear", "natural", "step"])),
            opt("xLabel", Ty::Str),
            opt("yLabel", Ty::Str),
            opt("height", Ty::Num),
        ],
        description: "Filled areas over categories",
    },
    Component {
        name: "HorizontalBarChart",
        params: &[
            req("labels", Ty::List("string")),
            req("series", Ty::List("Series")),
            opt("variant", Ty::Enum(&["grouped", "stacked"])),
            opt("xLabel", Ty::Str),
            opt("yLabel", Ty::Str),
        ],
        description: "Horizontal bars",
    },
    Component {
        name: "RadialChart",
        params: &[req("labels", Ty::List("string")), req("values", Ty::List("number"))],
        description: "Values as rings",
    },
    Component {
        name: "SingleStackedBarChart",
        params: &[req("labels", Ty::List("string")), req("values", Ty::List("number"))],
        description: "One bar split into parts of a whole",
    },
    Component {
        name: "ImageBlock",
        params: &[req("src", Ty::Str), opt("alt", Ty::Str)],
        description: "A standalone image",
    },
    Component {
        name: "ImageGallery",
        params: &[req("images", Ty::List("{src: string, alt?: string, details?: string}"))],
        description: "A grid of images",
    },
    Component {
        name: "ImageText",
        params: &[
            req("src", Ty::Str),
            opt("alt", Ty::Str),
            req("title", Ty::Str),
            opt("subtitle", Ty::Str),
            opt("bold", Ty::Bool),
            opt("layout", Ty::Enum(&["horizontal", "vertical"])),
            opt("imageSize", Ty::Num),
        ],
        description: "A small image beside a title and subtitle",
    },
    Component {
        name: "ImageTextLarge",
        params: &[req("src", Ty::Str), opt("alt", Ty::Str), req("title", Ty::Str), opt("subtitle", Ty::Str), opt("bold", Ty::Bool)],
        description: "A large image above a title and subtitle",
    },
    Component {
        name: "Chips",
        params: &[
            req("name", Ty::Str),
            opt("type", Ty::Enum(&["single", "multiple"])),
            req("items", Ty::List("ChipItem")),
            RULES,
            opt("defaultValue", Ty::Any),
        ],
        description: "Selectable chips",
    },
    Component {
        name: "ChipItem",
        params: &[req("value", Ty::Str), req("label", Ty::Str), opt("icon", Ty::Ref("Icon")), opt("disabled", Ty::Bool)],
        description: "One chip",
    },
    Component {
        name: "OptionCards",
        params: &[
            req("name", Ty::Str),
            opt("type", Ty::Enum(&["single", "multiple"])),
            req("items", Ty::List("OptionCard")),
            RULES,
            opt("defaultValue", Ty::Any),
        ],
        description: "Selectable cards",
    },
    Component {
        name: "OptionCard",
        params: &[
            req("value", Ty::Str),
            req("title", Ty::Str),
            opt("subtitle", Ty::Str),
            opt("topContent", Ty::Ref("Icon | Image")),
            opt("disabled", Ty::Bool),
        ],
        description: "One selectable card",
    },
];

pub fn component(name: &str) -> Option<&'static Component> {
    COMPONENTS.iter().find(|c| c.name == name)
}

fn ty_prompt(ty: Ty) -> String {
    match ty {
        Ty::Str => "string".into(),
        Ty::Num => "number".into(),
        Ty::Bool => "boolean".into(),
        Ty::Any => "any".into(),
        Ty::Obj => "{}".into(),
        Ty::List(item) => format!("{item}[]"),
        Ty::Enum(vs) => vs.iter().map(|v| format!("\"{v}\"")).collect::<Vec<_>>().join(" | "),
        Ty::Action => "ActionExpression".into(),
        Ty::Bind(t) => format!("$binding<{t}>"),
        Ty::Ref(r) => r.into(),
    }
}

fn ty_schema(ty: Ty) -> Json {
    match ty {
        Ty::Str | Ty::Bind("string") => json!({"type": "string"}),
        Ty::Num => json!({"type": "number"}),
        Ty::Bool => json!({"type": "boolean"}),
        Ty::Obj => json!({"type": "object"}),
        Ty::List(_) => json!({"type": "array"}),
        Ty::Enum(vs) => json!({"type": "string", "enum": vs}),
        Ty::Action => json!({"$ref": "#/$defs/ActionExpression"}),
        Ty::Any | Ty::Bind(_) | Ty::Ref(_) => json!({}),
    }
}

impl Component {
    /// The OpenUI Lang prompt notation, e.g. `Tag(text: string, size?: "sm" | "md")`.
    pub fn signature(&self) -> String {
        let params: Vec<String> = self
            .params
            .iter()
            .map(|p| format!("{}{}: {}", p.name, if p.required { "" } else { "?" }, ty_prompt(p.ty)))
            .collect();
        format!("{}({})", self.name, params.join(", "))
    }

    fn schema(&self) -> Json {
        let props: Map<String, Json> = self.params.iter().map(|p| (p.name.to_string(), ty_schema(p.ty))).collect();
        let required: Vec<&str> = self.params.iter().filter(|p| p.required).map(|p| p.name).collect();
        json!({"type": "object", "description": self.description, "properties": props, "required": required})
    }
}

/// A `library.json` for `components` with `root` as the root type; hosts add their own
/// components (the overlay's screen anchors) next to [`COMPONENTS`].
pub fn library_json(root: &str, components: &[Component]) -> Json {
    let mut defs = Map::new();
    let mut listed = Map::new();
    let mut signatures = Map::new();
    for c in components {
        defs.insert(c.name.into(), c.schema());
        listed.insert(c.name.into(), json!({"$ref": format!("#/$defs/{}", c.name)}));
        signatures.insert(c.name.into(), json!({"signature": c.signature(), "description": c.description}));
    }
    defs.insert(
        "ActionExpression".into(),
        json!({"anyOf": [
            {"type": "object", "properties": {"type": {"type": "string", "const": "open_url"}, "url": {"type": "string"}}, "required": ["type", "url"]},
            {"type": "object", "properties": {"type": {"type": "string", "const": "continue_conversation"}, "context": {"type": "string"}}, "required": ["type"]},
            {"type": "object", "properties": {"type": {"type": "string"}, "params": {"type": "object"}}, "required": ["type"]}
        ]}),
    );
    json!({
        "id": "openui-native",
        "version": "1",
        "root": root,
        "schema": {"properties": listed, "$defs": defs, "functions": {}, "actions": {}},
        "components": signatures,
    })
}

/// openui-native's own library, rooted at `Stack` like react-ui's.
pub fn library() -> &'static Library {
    static LIB: OnceLock<Library> = OnceLock::new();
    LIB.get_or_init(|| Library::from_json(&library_json("Stack", COMPONENTS)).expect("the component table is a valid library"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn signatures_mark_bindings() {
        assert_eq!(
            component("Input").unwrap().signature(),
            "Input(name: string, placeholder?: string, type?: \"text\" | \"email\" | \"password\" | \"number\" | \"url\", rules?: {}, value?: $binding<string>)"
        );
        assert!(library().component("Slider").is_some());
    }
}
